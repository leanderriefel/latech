//! Raw delayed TeX tokens, independent of definition/assignment internals.
//!
//! `afterassignment` is one global, overwritable token. `aftergroup` belongs
//! to its current scope and is replayed in registration order after restoration.
//! Reference: TeX WEB's prefixed_command, after_token, and save_for_after:
//! https://github.com/TeX-Live/texlive-source/blob/trunk/texk/web2c/tex.web

use super::{InputFrame, Key, Meaning, Primitive, TexEngine, TexToken, TexTokenKind};
use crate::{CompileError, Origin, TraceNote};

const MAX_AFTER_GROUP_TOKENS: usize = 262_144;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Command {
    Afterassignment,
    Aftergroup,
}

#[derive(Default)]
pub(super) struct State {
    after_assignment: Option<TexToken>,
    after_group_tokens: usize,
    pub(super) box_assignment: bool,
    pub(super) accent_assignment: bool,
}

impl Primitive {
    fn is_assignment(self) -> bool {
        match self {
            Primitive::Parameter(_) | Primitive::Hyphenation(_) => true,
            Primitive::Runtime(command) => command.assignment(),
            Primitive::Page(command) => command.assignment(),
            Primitive::Character(command) => command.assignment(),
            Primitive::Stream(command) => matches!(
                command,
                super::streams::Command::Read
                    | super::streams::Command::Readline
                    | super::streams::Command::Newlinechar
            ),
            Primitive::Font(command) => command.assignment(),
            Primitive::Box(command) => command.assignment(),
            Primitive::Expansion(command) => command.internal_integer(),
            Primitive::Dimension(command) => command.assignment(),
            Primitive::Extra(command) => command.assignment(),
            Primitive::Def
            | Primitive::Gdef
            | Primitive::Edef
            | Primitive::Xdef
            | Primitive::Let
            | Primitive::Catcode
            | Primitive::Count
            | Primitive::Advance
            | Primitive::Multiply
            | Primitive::Divide => true,
            _ => false,
        }
    }
}

impl TexEngine<'_> {
    pub(super) fn starts_assignment(&self, kind: TexTokenKind) -> bool {
        match self.primitive_meaning(kind) {
            Some(Primitive::Global | Primitive::Long | Primitive::Outer | Primitive::Protected) => {
                true
            }
            Some(primitive) => primitive.is_assignment(),
            None => {
                self.count_meaning(kind).is_some()
                    || self.tok_meaning(kind).is_some()
                    || self.measurement_meaning(kind).is_some()
                    || self.font_meaning(kind).is_some()
            }
        }
    }

    /// Native compound helpers do not yet expose their real source-level
    /// intermediate assignments. Refuse an observable timing mismatch.
    pub(crate) fn check_native_callback_boundary(
        &self,
        origin: Origin,
        helper: &str,
    ) -> Result<(), CompileError> {
        let Some(token) = self.callbacks.after_assignment else {
            return Ok(());
        };
        let mut error = self.source_map.error(
            origin,
            format!("\\afterassignment timing through native helper {helper} is not implemented"),
        );
        error.notes.push(TraceNote {
            span: token.origin.span,
            message: "pending afterassignment token captured here".into(),
        });
        Err(error)
    }

    pub(super) fn check_native_primitive_callback(
        &self,
        primitive: Primitive,
        origin: Origin,
    ) -> Result<(), CompileError> {
        if self.callbacks.after_assignment.is_none() {
            return Ok(());
        }
        let compound = match primitive {
            Primitive::Newcommand
            | Primitive::Renewcommand
            | Primitive::Providecommand
            | Primitive::Newenvironment
            | Primitive::Renewenvironment
            | Primitive::Newcount
            | Primitive::Makeatletter
            | Primitive::Makeatother
            | Primitive::Latex(_) => true,
            Primitive::Extra(command) => matches!(
                command,
                super::primitives::Command::Newif
                    | super::primitives::Command::Newtoks
                    | super::primitives::Command::Newcounter
                    | super::primitives::Command::Setcounter
                    | super::primitives::Command::Addtocounter
                    | super::primitives::Command::Stepcounter
            ),
            Primitive::Dimension(command) => matches!(
                command,
                super::dimensions::Command::Newdimen
                    | super::dimensions::Command::Newskip
                    | super::dimensions::Command::Newmuskip
                    | super::dimensions::Command::Newlength
                    | super::dimensions::Command::Setlength
                    | super::dimensions::Command::Addtolength
            ),
            Primitive::Box(super::boxes::Command::Newbox) => true,
            _ => false,
        };
        if compound {
            let name = self
                .primitive_labels
                .iter()
                .find_map(|(command, id)| (*command == primitive).then(|| self.name(*id)))
                .unwrap_or("compound operation");
            self.check_native_callback_boundary(origin, name)?;
        }
        Ok(())
    }

    pub(super) fn check_native_frontend_callback(
        &self,
        token: TexToken,
    ) -> Result<(), CompileError> {
        if self.callbacks.after_assignment.is_none() {
            return Ok(());
        }
        let TexTokenKind::Control(id) = token.kind else {
            return Ok(());
        };
        let name = self.name(id);
        // Pure glyph/math/spacing commands, par, and internal output markers
        // do not complete an assignment. Compound native rendering helpers
        // cannot reproduce LaTeX's intermediate definition/font assignments.
        if matches!(
            name,
            "title"
                | "author"
                | "date"
                | "maketitle"
                | "section"
                | "subsection"
                | "subsubsection"
                | "paragraph"
                | "textbf"
                | "textit"
                | "emph"
                | "textrm"
                | "textnormal"
                | "textsf"
                | "texttt"
                | "bfseries"
                | "itshape"
                | "normalfont"
                | "normalsize"
                | "tiny"
                | "scriptsize"
                | "footnotesize"
                | "small"
                | "large"
                | "Large"
                | "LARGE"
                | "huge"
                | "Huge"
                | "centering"
                | "begin"
                | "end"
                | "label"
                | "ref"
                | "eqref"
                | "pageref"
                | "tableofcontents"
                | "bibliography"
                | "cite"
                | "includegraphics"
                | "smallskip"
                | "medskip"
                | "bigskip"
                | "newpage"
                | "clearpage"
                | "newline"
                | "linebreak"
                | "\\"
                | "item"
                | "ldots"
                | "dots"
                | "textbackslash"
                | "textasciitilde"
                | "textasciicircum"
                | "$"
                | "_"
                | "{"
                | "}"
        ) {
            self.check_native_callback_boundary(token.origin, name)?;
        }
        Ok(())
    }

    pub(super) fn register_callback_primitives(&mut self) {
        for (name, command) in [
            ("afterassignment", Command::Afterassignment),
            ("aftergroup", Command::Aftergroup),
        ] {
            let id = self.intern(name);
            self.bindings.insert(
                Key::Control(id),
                Meaning::Primitive(Primitive::Callback(command)),
            );
        }
    }

    pub(super) fn execute_callback(
        &mut self,
        command: Command,
        origin: Origin,
    ) -> Result<(), CompileError> {
        // get_token preserves identity/category; it neither expands nor skips
        // space, and a consumed dont_expand marker is not retained in cur_tok.
        let token = self.next_raw()?.ok_or_else(|| {
            self.source_map
                .error(origin, "missing delayed callback token")
        })?;
        match command {
            Command::Afterassignment => self.callbacks.after_assignment = Some(token),
            Command::Aftergroup => {
                if self.groups.is_empty() {
                    return Ok(());
                }
                if self.callbacks.after_group_tokens >= MAX_AFTER_GROUP_TOKENS {
                    return Err(self.source_map.error(
                        origin,
                        "pending aftergroup token limit exceeded (262144 tokens)",
                    ));
                }
                let group = self.groups.last_mut().expect("group presence checked");
                group.after.try_reserve(1).map_err(|_| {
                    self.source_map
                        .error(origin, "could not allocate aftergroup token")
                })?;
                group.after.push(token);
                self.callbacks.after_group_tokens += 1;
            }
        }
        Ok(())
    }

    pub(super) fn complete_assignment(&mut self) -> Result<(), CompileError> {
        if let Some(token) = self.callbacks.after_assignment.take() {
            self.back_replay(vec![token], false, token.origin)?;
        }
        Ok(())
    }

    /// A native font marker represents the completed selection before any
    /// callback can select another font or emit text. Preserve its FIFO side
    /// channel ordering while prepending the actual TeX callback to input.
    pub(super) fn complete_font_assignment(&mut self) -> Result<(), CompileError> {
        let Some(token) = self.callbacks.after_assignment else {
            return Ok(());
        };
        let marker = self.frames.last().is_some_and(|frame| match frame {
            InputFrame::Replay { tokens, index: 0, frozen: false } if tokens.len() == 1 => {
                matches!(tokens[0].kind, TexTokenKind::Control(id) if self.name(id) == "latech@fontoutput")
            }
            _ => false,
        });
        if !marker {
            return self.complete_assignment();
        }
        if self.frames.len() >= super::MAX_EXPANSION_DEPTH {
            return Err(self
                .source_map
                .error(token.origin, "macro expansion depth exceeded"));
        }
        let marker = self.frames.pop().expect("font marker frame checked");
        let result = self.complete_assignment();
        self.frames.push(marker);
        result
    }

    pub(super) fn complete_primitive_assignment(
        &mut self,
        primitive: Primitive,
    ) -> Result<(), CompileError> {
        // A constructed box completes at its opening, before its body.
        if primitive.is_assignment() && primitive != Primitive::Box(super::boxes::Command::Setbox) {
            self.complete_assignment()?;
        }
        Ok(())
    }

    pub(super) fn replay_after_group(
        &mut self,
        mut tokens: Vec<TexToken>,
        origin: Origin,
    ) -> Result<(), CompileError> {
        if tokens.is_empty() {
            return Ok(());
        }
        self.callbacks.after_group_tokens -= tokens.len();
        self.prepare_replay(origin)?;
        for token in tokens.iter_mut().rev() {
            *token = self.alignment_back_token(*token);
        }
        // Unsave backs up the whole list. TeX's back_input first drops
        // exhausted input, including the token that closed the group.
        self.diagnostic_backup = None;
        self.diagnostic_frame = None;
        self.frames.push(InputFrame::BackedList {
            tokens: tokens.into(),
            index: 0,
        });
        Ok(())
    }

    pub(super) fn callbacks_refer_to_trace(&self, trace: u32) -> bool {
        let refers = |token: TexToken| token.origin.expansion == Some(trace);
        self.callbacks.after_assignment.is_some_and(refers)
            || self
                .groups
                .iter()
                .any(|group| group.after.iter().copied().any(refers))
    }
}
