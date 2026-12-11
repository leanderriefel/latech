use super::*;
use latech_lsp_wire::RequestId;
use std::{
    collections::BTreeMap,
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
    cancelled: Arc<AtomicBool>,
}

type Pending = Arc<Mutex<HashMap<RequestId, Arc<AtomicBool>>>>;

pub(super) struct Worker {
    folders: FolderSet,
    sender: mpsc::SyncSender<Search>,
    pending: Pending,
    thread: thread::JoinHandle<()>,
    finished: mpsc::Receiver<()>,
}

impl Worker {
    pub(super) fn new(output: Output) -> Self {
        let (sender, receiver) = mpsc::sync_channel::<Search>(MAX_PENDING);
        let (done, finished) = mpsc::channel();
        let pending = Pending::default();
        let active = Arc::clone(&pending);
        let thread = thread::spawn(move || {
            let mut index = Index::default();
            while let Ok(search) = receiver.recv() {
                let (symbols, warning) = index.search(&search);
                active.lock().expect("pending searches").remove(&search.id);
                let response = if search.cancelled.load(Ordering::Relaxed) {
                    Response::new_err(
                        search.id,
                        ErrorCode::RequestCanceled as i32,
                        "Workspace symbol search cancelled".into(),
                    )
                } else {
                    if let Some(message) = warning {
                        let _ = output.send(Message::Notification(Notification::new(
                            "window/logMessage".into(),
                            json!({"type": 2, "message": message}),
                        )));
                    }
                    Response::new_ok(search.id, symbols)
                };
                if output.respond(response).is_err() {
                    break;
                }
            }
            let _ = done.send(());
        });
        Self {
            folders: FolderSet::default(),
            sender,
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
        let cancelled = Arc::new(AtomicBool::new(false));
        {
            let mut active = self.pending.lock().expect("pending searches");
            if active.contains_key(&request.id) {
                return Err(fail(ErrorCode::InvalidRequest, "Search ID already in use"));
            }
            if active.len() >= MAX_PENDING {
                return Err(fail(
                    ErrorCode::RequestFailed,
                    "Workspace symbol queue is full",
                ));
            }
            active.insert(request.id.clone(), Arc::clone(&cancelled));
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
        if self
            .sender
            .try_send(Search {
                id: request.id.clone(),
                query: query.to_lowercase(),
                folders,
                overlays,
                cancelled,
            })
            .is_err()
        {
            self.pending
                .lock()
                .expect("pending searches")
                .remove(&request.id);
            return Err(fail(
                ErrorCode::RequestFailed,
                "Workspace symbol worker unavailable",
            ));
        }
        Ok(())
    }

    pub(super) fn cancel(&self, params: &Value) {
        if let Some(id) = params.get("id").and_then(RequestId::from_value)
            && let Some(flag) = self.pending.lock().expect("pending searches").get(&id)
        {
            flag.store(true, Ordering::Relaxed);
        }
    }

    pub(super) fn cancel_all(&self) {
        for flag in self.pending.lock().expect("pending searches").values() {
            flag.store(true, Ordering::Relaxed);
        }
    }

    pub(super) fn stop(self) {
        self.cancel_all();
        drop(self.sender);
        // A filesystem call can stall even after cancellation. Do not hold exit open for it.
        if self
            .finished
            .recv_timeout(Duration::from_millis(250))
            .is_ok()
        {
            let _ = self.thread.join();
        }
    }
}
