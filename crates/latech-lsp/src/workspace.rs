use super::*;
use latech_lsp_wire::RequestId;
use std::{
    collections::{BTreeMap, VecDeque},
    path::Component,
    sync::atomic::{AtomicBool, Ordering},
};

mod index;
use index::Index;

const MAX_ROOTS: usize = 32;
const MAX_TRACKED_ROOTS: usize = 256;
const MAX_PENDING: usize = 3;
const MAX_URI: usize = 8192;
const MAX_NAME: usize = 4096;
const MAX_DECLARATIONS: usize = 8192;

pub(super) fn tex_declarations<'a>(
    text: &'a str,
    syntax: &'a SyntaxTree,
) -> impl Iterator<Item = (u8, Span)> + 'a {
    syntax.symbols.iter().filter_map(move |symbol| {
        let kind = match symbol.kind {
            SymbolKind::MacroDefinition => match binding_category(text, syntax, symbol.span) {
                "Control sequence" => 12,
                "Math operator" => 25,
                _ => 13,
            },
            SymbolKind::EnvironmentDefinition => 5,
            SymbolKind::LabelDefinition => 20,
            SymbolKind::Section => 2,
            _ => return None,
        };
        Some((kind, symbol.span))
    })
}

pub(super) struct Declarations {
    spans: Vec<(u8, Span)>,
    incomplete: bool,
}

impl Declarations {
    fn tex(text: &str, syntax: &SyntaxTree, citations: &CitationSyntax) -> Self {
        let items = citations.bibitems.iter().map(|item| (20, item.key));
        Self::collect(tex_declarations(text, syntax).chain(items), false)
    }

    fn collect(spans: impl Iterator<Item = (u8, Span)>, mut incomplete: bool) -> Self {
        let mut spans: Vec<_> = spans.take(MAX_DECLARATIONS + 1).collect();
        if spans.len() > MAX_DECLARATIONS {
            spans.pop();
            incomplete = true;
        }
        Self { spans, incomplete }
    }
}

fn identity(path: &Path) -> String {
    let mut normalized = PathBuf::new();
    for component in path.components() {
        if component == Component::ParentDir {
            normalized.pop();
        } else {
            normalized.push(component);
        }
    }
    let key = normalized.to_string_lossy();
    #[cfg(windows)]
    return key.chars().map(windows_path_char).collect();
    #[cfg(not(windows))]
    key.into_owned()
}

#[cfg(windows)]
fn windows_path_char(ch: char) -> char {
    // String lowercasing expands dotted I and chooses sigma by surrounding text.
    let mut lower = ch.to_lowercase();
    let folded = lower.next().unwrap();
    if lower.next().is_none() && folded.to_uppercase().eq([ch]) {
        folded
    } else {
        ch
    }
}

#[derive(Default)]
struct FolderSet {
    known: BTreeMap<String, Option<PathBuf>>,
    overflow: bool,
}

impl FolderSet {
    fn update(&mut self, uri: Option<&str>, add: bool) {
        let Some(uri) = uri.filter(|uri| uri.len() <= MAX_URI) else {
            self.overflow |= add;
            return;
        };
        let path = file_uri_path(uri)
            .ok()
            .filter(|path| !path.components().any(|c| c == Component::ParentDir));
        #[cfg(windows)]
        let path = path.filter(|path| matches!(
            path.components().next(),
            Some(Component::Prefix(prefix)) if matches!(prefix.kind(), std::path::Prefix::Disk(_))
        ));
        let key = path.as_deref().map_or_else(|| uri.to_owned(), identity);
        if !add {
            self.known.remove(&key);
        } else if self.known.len() < MAX_TRACKED_ROOTS || self.known.contains_key(&key) {
            self.known.insert(key, path);
        } else {
            self.overflow = true;
        }
    }

    fn apply(&mut self, folders: &[Value], add: bool) {
        for folder in folders {
            self.update(folder.get("uri").and_then(Value::as_str), add);
        }
    }

    fn snapshot(&self) -> Folders {
        let roots: BTreeMap<_, _> = self
            .known
            .iter()
            .filter_map(|(key, path)| Some((key.clone(), path.as_ref()?.clone())))
            .take(MAX_ROOTS)
            .collect();
        Folders {
            incomplete: self.overflow || roots.len() < self.known.len(),
            roots,
        }
    }
}

struct Folders {
    roots: BTreeMap<String, PathBuf>,
    incomplete: bool,
}

enum Source {
    OpenTex(Arc<Declarations>),
    DiskTex,
    Bibliography,
}

struct Overlay {
    uri: String,
    text: Arc<str>,
    source: Source,
}

struct Search {
    id: RequestId,
    query: String,
    folders: Folders,
    overlays: BTreeMap<String, Overlay>,
    cancelled: AtomicBool,
}

impl Search {
    fn cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }
}

enum Pending {
    Search(Arc<Search>),
    Publishing(RequestId),
}

impl Pending {
    fn id(&self) -> &RequestId {
        match self {
            Self::Search(search) => &search.id,
            Self::Publishing(id) => id,
        }
    }
}

type Queue = Arc<Mutex<VecDeque<Pending>>>;

fn run_search(
    index: &mut Index,
    search: &Arc<Search>,
    queue: &Queue,
    output: &Output,
) -> std::io::Result<()> {
    let (symbols, warning) = index.search(search);
    if search.cancelled() {
        return Ok(());
    }
    let log = warning.map(|message| {
        Message::Notification(Notification::new(
            "window/logMessage".into(),
            json!({"type": 2, "message": message}),
        ))
    });
    let response = Message::Response(Response::new_ok(search.id.clone(), symbols));
    for message in log.into_iter().chain([response]) {
        let is_warning = matches!(message, Message::Notification(_));
        if !output.publish_if(message, |outbound, frame| {
            let mut queue = queue.lock().expect("pending searches");
            let head = queue.front_mut()?;
            let current = match head {
                Pending::Search(active) => Arc::ptr_eq(active, search),
                Pending::Publishing(id) => !is_warning && *id == search.id,
            };
            if !current {
                return None;
            }
            let admission = outbound.try_send(frame);
            if admission.is_ok() {
                if is_warning {
                    *head = Pending::Publishing(search.id.clone());
                } else {
                    queue.pop_front();
                }
            }
            Some(admission)
        })? {
            break;
        }
    }
    Ok(())
}

pub(super) struct Worker {
    folders: FolderSet,
    wake: mpsc::SyncSender<()>,
    pending: Queue,
    thread: thread::JoinHandle<()>,
    finished: mpsc::Receiver<()>,
}

impl Worker {
    pub(super) fn new(output: Output) -> Self {
        let (wake, receiver) = mpsc::sync_channel(1);
        let (done, finished) = mpsc::channel();
        let pending = Queue::default();
        let active = Arc::clone(&pending);
        let thread = thread::spawn(move || {
            let mut index = Index::default();
            loop {
                let search = {
                    let queue = active.lock().expect("pending searches");
                    match queue.front() {
                        Some(Pending::Search(search)) => Some(Arc::clone(search)),
                        Some(Pending::Publishing(_)) => unreachable!(),
                        None => None,
                    }
                };
                if let Some(search) = search {
                    if run_search(&mut index, &search, &active, &output).is_err() {
                        break;
                    }
                } else if receiver.recv().is_err() {
                    break;
                }
            }
            let _ = done.send(());
        });
        Self {
            folders: FolderSet::default(),
            wake,
            pending,
            thread,
            finished,
        }
    }

    pub(super) fn initialize(&mut self, params: &Value) {
        if let Some(folders) = params.get("workspaceFolders").and_then(Value::as_array) {
            self.folders.apply(folders, true);
        } else if let Some(root) = params.get("rootUri").filter(|root| !root.is_null()) {
            self.folders.update(root.as_str(), true);
        }
    }

    pub(super) fn change_folders(&mut self, params: &Value) {
        let Some(event) = params.get("event") else {
            return;
        };
        for (field, add) in [("removed", false), ("added", true)] {
            if let Some(folders) = event.get(field).and_then(Value::as_array) {
                self.folders.apply(folders, add);
            }
        }
    }

    pub(super) fn submit(
        &self,
        documents: &HashMap<String, Document>,
        request: Request,
    ) -> Result<(), Response> {
        let fail = |code: ErrorCode, message: &str| {
            Response::new_err(request.id.clone(), code as i32, message.into())
        };
        let query = request
            .params
            .get("query")
            .and_then(Value::as_str)
            .filter(|query| query.len() <= MAX_NAME)
            .ok_or_else(|| {
                fail(
                    ErrorCode::InvalidParams,
                    "Expected a query up to 4096 bytes",
                )
            })?;
        {
            let active = self.pending.lock().expect("pending searches");
            if active.iter().any(|entry| entry.id() == &request.id) {
                return Err(fail(ErrorCode::InvalidRequest, "Search ID already in use"));
            }
            if active.len() >= MAX_PENDING {
                return Err(fail(
                    ErrorCode::RequestFailed,
                    "Workspace symbol queue is full",
                ));
            }
        }
        let mut folders = self.folders.snapshot();
        let mut overlays = BTreeMap::new();
        let mut open: Vec<_> = documents.iter().collect();
        open.sort_unstable_by_key(|(uri, _)| *uri);
        for (uri, document) in open {
            if uri.len() > MAX_URI {
                folders.incomplete = true;
                continue;
            }
            let key = file_uri_path(uri).map_or_else(|_| uri.clone(), |path| identity(&path));
            let source = if document.is_bibliography() {
                Source::Bibliography
            } else {
                Source::OpenTex(Arc::clone(document.workspace_declarations.get_or_init(
                    || {
                        Arc::new(Declarations::tex(
                            &document.text,
                            &document.syntax,
                            document.citations(),
                        ))
                    },
                )))
            };
            overlays.entry(key).or_insert_with(|| Overlay {
                uri: uri.clone(),
                text: Arc::clone(&document.text),
                source,
            });
        }
        let search = Arc::new(Search {
            id: request.id.clone(),
            query: query.to_lowercase(),
            folders,
            overlays,
            cancelled: AtomicBool::new(false),
        });
        let mut queue = self.pending.lock().expect("pending searches");
        queue.push_back(Pending::Search(search));
        if let Err(mpsc::TrySendError::Disconnected(())) = self.wake.try_send(()) {
            queue.pop_back();
            return Err(fail(
                ErrorCode::RequestFailed,
                "Workspace symbol worker unavailable",
            ));
        }
        Ok(())
    }

    pub(super) fn cancel(&self, params: &Value) -> Option<Response> {
        let id = params.get("id").and_then(RequestId::from_value)?;
        self.cancel_matching(|candidate| candidate == &id).pop()
    }

    pub(super) fn cancel_all(&self) -> Vec<Response> {
        self.cancel_matching(|_| true)
    }

    fn cancel_matching(&self, matches: impl Fn(&RequestId) -> bool) -> Vec<Response> {
        let mut replies = Vec::new();
        let mut queue = self.pending.lock().expect("pending searches");
        queue.retain(|entry| {
            if let Pending::Search(search) = entry
                && matches(&search.id)
            {
                search.cancelled.store(true, Ordering::Relaxed);
                replies.push(Response::new_err(
                    search.id.clone(),
                    ErrorCode::RequestCanceled as i32,
                    "Workspace symbol search cancelled".into(),
                ));
                return false;
            }
            true
        });
        replies
    }

    pub(super) fn stop(self) {
        drop(self.cancel_all());
        drop(self.wake);
        let publishing = !self.pending.lock().expect("pending searches").is_empty();
        // A filesystem call can stall even after cancellation. Do not hold exit open for it.
        if publishing
            || self
                .finished
                .recv_timeout(Duration::from_millis(250))
                .is_ok()
        {
            let _ = self.thread.join();
        }
    }
}
