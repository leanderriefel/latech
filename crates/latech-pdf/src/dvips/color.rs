//! dvips's driver color stack is a stack of programs, not graphics states.
//! Prescan records each page's entry stack and final background; the programs
//! themselves execute only during page output, through the supplied color.pro.
use latech_core::Origin;
use std::rc::Rc;

const MAX_BYTES: usize = 16 * 1024 * 1024;
const MAX_DEPTH: usize = 128;

pub(super) struct Program {
    literal: Vec<u8>,
    pub code: Vec<u8>,
    pub origin: Option<Origin>,
}

impl Program {
    fn new(literal: &[u8], origin: Option<Origin>) -> Result<Self, String> {
        let literal = leading(literal);
        if literal.len() > 65_536 {
            return Err("dvips color program exceeds 64 KiB".into());
        }
        if literal
            .iter()
            .any(|b| matches!(b, 0 | b'\r' | b'\n' | b'%'))
        {
            return Err("dvips color programs containing NUL, line breaks or comments require unsupported driver stream/stack semantics".into());
        }
        let code = if let Some(code) = literal.strip_prefix(b"\"") {
            code.to_vec()
        } else {
            let split = literal
                .iter()
                .position(|b| *b <= b' ')
                .unwrap_or(literal.len());
            let arguments = leading(&literal[split..]);
            if arguments.is_empty() {
                literal.to_vec()
            } else {
                // colorcmdout checks the complete command length, including
                // arguments, before building its bounded TeXcolor name.
                if literal.len() + b"TeXcolor".len() + 2 >= 100 {
                    return Err(
                        "dvips TeXcolor special name exceeds its 100-byte driver buffer".into(),
                    );
                }
                let mut code = arguments.to_vec();
                code.extend_from_slice(b" TeXcolor");
                code.extend_from_slice(&literal[..split]);
                code
            }
        };
        Ok(Self {
            literal: literal.to_vec(),
            code,
            origin,
        })
    }
}

enum Action<'a> {
    Push(&'a [u8]),
    Pop,
    Reset(&'a [u8]),
    Background(&'a [u8]),
}

fn leading(mut bytes: &[u8]) -> &[u8] {
    while bytes.first().is_some_and(|b| *b <= b' ') {
        bytes = &bytes[1..];
    }
    bytes
}

fn parse(payload: &[u8]) -> Option<Action<'_>> {
    // predospecial and dospecial both strip trailing control/space bytes
    // before color.c sees the command, including before Black/White tests.
    let mut payload = leading(payload);
    while payload.last().is_some_and(|b| *b <= b' ') {
        payload = &payload[..payload.len() - 1];
    }
    if let Some(tail) = payload.strip_prefix(b"background") {
        return Some(Action::Background(leading(tail)));
    }
    let tail = leading(payload.strip_prefix(b"color")?);
    Some(if let Some(tail) = tail.strip_prefix(b"push") {
        Action::Push(leading(tail))
    } else if tail.starts_with(b"pop") {
        Action::Pop
    } else {
        Action::Reset(tail)
    })
}

struct Page {
    index: usize,
    entry: Vec<Rc<Program>>,
    exit: Vec<Rc<Program>>,
    background: Option<Rc<Program>>,
}

pub(super) struct PageColors {
    pub background: Option<Rc<Program>>,
    pub foreground: Option<Rc<Program>>,
}

pub(super) struct Colors {
    default: Rc<Program>,
    prescan: Vec<Rc<Program>>,
    runtime: Vec<Rc<Program>>,
    background: Option<Rc<Program>>,
    pages: Vec<Page>,
    bytes: usize,
    pub origin: Option<Origin>,
}

impl Colors {
    pub fn new() -> Self {
        let default = Rc::new(Program::new(b"Black", None).unwrap());
        Self {
            prescan: vec![default.clone()],
            runtime: vec![default.clone()],
            default,
            background: None,
            pages: Vec::new(),
            bytes: 0,
            origin: None,
        }
    }

    fn charge(&mut self, bytes: usize) -> Result<(), String> {
        self.bytes = self
            .bytes
            .checked_add(bytes)
            .ok_or("dvips color allocation overflow")?;
        if self.bytes > MAX_BYTES {
            return Err("dvips color plans exceed 16 MiB cumulative allocation budget".into());
        }
        Ok(())
    }

    fn program(&mut self, bytes: &[u8], origin: Origin) -> Result<Rc<Program>, String> {
        let program = Program::new(bytes, Some(origin))?;
        self.charge(program.literal.len() + program.code.len() + std::mem::size_of::<Program>())?;
        Ok(Rc::new(program))
    }

    pub fn visit(&mut self, index: usize) -> Result<(), String> {
        if let Some(page) = self.pages.last() {
            if page.index == index {
                return Ok(());
            }
            if page.index > index {
                return Err("dvips color prescan pages are out of order".into());
            }
            self.finish_page()?;
        }
        self.charge(
            std::mem::size_of::<Page>() + self.prescan.len() * std::mem::size_of::<Rc<Program>>(),
        )?;
        self.pages.push(Page {
            index,
            entry: self.prescan.clone(),
            exit: Vec::new(),
            background: self.background.clone(),
        });
        Ok(())
    }

    fn finish_page(&mut self) -> Result<(), String> {
        self.charge(self.prescan.len() * std::mem::size_of::<Rc<Program>>())?;
        if let Some(page) = self.pages.last_mut() {
            page.exit = self.prescan.clone();
        }
        Ok(())
    }

    pub fn finish(&mut self) -> Result<(), String> {
        self.finish_page()
    }

    pub fn preflight(&mut self, payload: &[u8], origin: Origin) -> Result<bool, String> {
        let Some(action) = parse(payload) else {
            return Ok(false);
        };
        self.origin.get_or_insert(origin);
        match action {
            Action::Background(bytes) => {
                if bytes.len() > 120 {
                    return Err("dvips background exceeds 120 bytes".into());
                }
                // An empty declaration leaves the existing background intact.
                if !bytes.is_empty() {
                    let program = self.program(bytes, origin)?;
                    self.background = Some(program.clone());
                    self.pages.last_mut().unwrap().background = Some(program);
                }
            }
            Action::Pop => {
                if self.prescan.len() > 1 {
                    self.prescan.pop();
                }
            }
            Action::Push(bytes) => {
                if self.prescan.len() == MAX_DEPTH {
                    return Err("dvips color stack exceeds 128 entries".into());
                }
                let program = self.program(bytes, origin)?;
                self.charge(std::mem::size_of::<Rc<Program>>())?;
                self.prescan.push(program);
            }
            Action::Reset(bytes) => {
                let program = self.program(bytes, origin)?;
                self.prescan.clear();
                self.prescan.push(program);
            }
        }
        Ok(true)
    }

    pub fn begin_page(&mut self, index: usize) -> Result<PageColors, String> {
        let (stack, background) = match self.pages.binary_search_by_key(&index, |p| p.index) {
            Ok(i) => (&self.pages[i].entry, self.pages[i].background.clone()),
            Err(0) => {
                self.runtime.clear();
                self.runtime.push(self.default.clone());
                return Ok(PageColors {
                    background: None,
                    foreground: None,
                });
            }
            Err(i) => (
                &self.pages[i - 1].exit,
                self.pages[i - 1].background.clone(),
            ),
        };
        let stack = stack.clone();
        self.charge(stack.len() * std::mem::size_of::<Rc<Program>>())?;
        self.runtime = stack;
        let top = self
            .runtime
            .last()
            .filter(|p| p.literal != b"Black")
            .cloned();
        let background = background.filter(|p| p.literal != b"White");
        Ok(PageColors {
            background,
            foreground: top,
        })
    }

    pub fn render(
        &mut self,
        payload: &[u8],
        origin: Origin,
    ) -> Result<Option<Option<Rc<Program>>>, String> {
        let Some(action) = parse(payload) else {
            return Ok(None);
        };
        let program = match action {
            Action::Background(_) => None,
            Action::Pop => {
                if self.runtime.len() > 1 {
                    self.runtime.pop();
                    self.runtime.last().cloned()
                } else {
                    None
                }
            }
            Action::Push(bytes) => {
                if self.runtime.len() == MAX_DEPTH {
                    return Err("dvips color stack exceeds 128 entries".into());
                }
                let program = self.program(bytes, origin)?;
                self.charge(std::mem::size_of::<Rc<Program>>())?;
                self.runtime.push(program.clone());
                Some(program)
            }
            Action::Reset(bytes) => {
                let program = self.program(bytes, origin)?;
                self.runtime.clear();
                self.runtime.push(program.clone());
                Some(program)
            }
        };
        Ok(Some(program))
    }
}
