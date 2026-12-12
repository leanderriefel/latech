//! Immutable expanded TeX marks in restricted lists and genuine split results.
//!
//! Classes use the engine's register range. Class zero is shared by the
//! singular and plural operations, whose primitive command identities remain
//! distinct. Mark insertion does not assign a register or complete a pending
//! afterassignment token. Source-profile page marks are updated at fire_up;
//! the native article renderer keeps its separate page-mark guard.
//! References: TeX WEB make_mark/vsplit and e-TeX's generalized marks:
//! https://github.com/TeX-Live/texlive-source/blob/trunk/texk/web2c/tex.web
//! https://github.com/TeX-Live/texlive-source/blob/trunk/texk/web2c/etexdir/etex.ch

use super::{CatCode, Key, Meaning, Primitive, TexEngine, TexToken, TexTokenKind};
use crate::{CompileError, Origin};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Command {
    Mark,
    Marks,
    Topmark,
    Firstmark,
    Botmark,
    Splitfirstmark,
    Splitbotmark,
    Topmarks,
    Firstmarks,
    Botmarks,
    Splitfirstmarks,
    Splitbotmarks,
}

impl Command {
    pub(super) fn expandable(self) -> bool {
        !matches!(self, Self::Mark | Self::Marks)
    }

    fn plural(self) -> bool {
        matches!(
            self,
            Self::Marks
                | Self::Topmarks
                | Self::Firstmarks
                | Self::Botmarks
                | Self::Splitfirstmarks
                | Self::Splitbotmarks
        )
    }
}

#[derive(Clone)]
struct SplitMarks {
    first: Rc<[TexToken]>,
    bot: Rc<[TexToken]>,
}
#[derive(Clone, Default)]
struct PageMarks {
    top: Option<Rc<[TexToken]>>,
    first: Option<Rc<[TexToken]>>,
    bot: Option<Rc<[TexToken]>>,
}

#[derive(Clone, Default)]
pub(super) struct State {
    split: HashMap<u16, SplitMarks>,
    page: HashMap<u16, PageMarks>,
    // Captured tokens may be retrieved long after their box is copied,
    // unpacked, or restored. Conservatively pin their arena IDs for this job
    // instead of scanning every saved box tree at each tail expansion.
    captured_traces: HashSet<u32>,
}

impl TexEngine<'_> {
    pub(super) fn update_page_marks(
        &mut self,
        nodes: &[super::boxes::BoxNode],
    ) -> Result<(), CompileError> {
        for marks in self.marks.page.values_mut() {
            if marks.bot.is_some() {
                marks.top = marks.bot.clone();
                marks.first = None;
            }
        }
        for node in nodes {
            if let super::boxes::BoxNode::Mark {
                class,
                tokens,
                origin,
            } = node
            {
                if !self.marks.page.contains_key(class) {
                    self.marks.page.try_reserve(1).map_err(|_| {
                        self.source_map
                            .error(*origin, "could not allocate page mark class")
                    })?;
                }
                let marks = self.marks.page.entry(*class).or_default();
                if marks.first.is_none() {
                    marks.first = Some(Rc::clone(tokens));
                }
                marks.bot = Some(Rc::clone(tokens));
            }
        }
        for marks in self.marks.page.values_mut() {
            if marks.first.is_none() {
                marks.first = marks.top.clone();
            }
        }
        Ok(())
    }
    pub(super) fn register_mark_primitives(&mut self) {
        for (name, command) in [
            ("mark", Command::Mark),
            ("marks", Command::Marks),
            ("topmark", Command::Topmark),
            ("firstmark", Command::Firstmark),
            ("botmark", Command::Botmark),
            ("splitfirstmark", Command::Splitfirstmark),
            ("splitbotmark", Command::Splitbotmark),
            ("topmarks", Command::Topmarks),
            ("firstmarks", Command::Firstmarks),
            ("botmarks", Command::Botmarks),
            ("splitfirstmarks", Command::Splitfirstmarks),
            ("splitbotmarks", Command::Splitbotmarks),
        ] {
            let id = self.intern(name);
            self.bindings.insert(
                Key::Control(id),
                Meaning::Primitive(Primitive::Mark(command)),
            );
        }
    }

    fn read_mark_class(&mut self, command: Command, origin: Origin) -> Result<u16, CompileError> {
        if !command.plural() {
            return Ok(0);
        }
        self.scan_register_index(origin, super::MissingNumber::Recover, "mark class")
    }

    pub(super) fn execute_mark(
        &mut self,
        command: Command,
        origin: Origin,
    ) -> Result<(), CompileError> {
        let class = self.read_mark_class(command, origin)?;
        self.scan_restricted(super::outer::ScannerStatus::Absorbing, origin, |engine| {
            engine.capture_mark_text(class, origin)
        })
    }

    fn capture_mark_text(&mut self, class: u16, origin: Origin) -> Result<(), CompileError> {
        let opening = self
            .next_nonspace_expanded()?
            .ok_or_else(|| self.source_map.error(origin, "missing braced mark text"))?;
        if !matches!(
            opening.kind,
            TexTokenKind::Character(_, CatCode::BeginGroup)
        ) {
            return Err(self
                .source_map
                .error(opening.origin, "mark text must begin with a group"));
        }
        // scan_toks(false,true) expands now, preserving protected/noexpanded
        // tokens and literal parameter characters with their original origins.
        let tokens = self.collect_live_expanded_list(origin, true, "mark expansion")?;
        for trace in std::iter::once(origin)
            .chain(tokens.iter().map(|token| token.origin))
            .filter_map(|origin| origin.expansion)
        {
            if !self.marks.captured_traces.contains(&trace) {
                self.marks.captured_traces.try_reserve(1).map_err(|_| {
                    self.source_map
                        .error(origin, "unable to retain mark token provenance")
                })?;
                self.marks.captured_traces.insert(trace);
            }
        }
        self.append_mark_node(class, tokens.into(), origin)
    }

    fn mark_tokens(
        &self,
        command: Command,
        class: u16,
        origin: Origin,
    ) -> Result<Option<Rc<[TexToken]>>, CompileError> {
        Ok(match command {
            Command::Splitfirstmark | Command::Splitfirstmarks => self
                .marks
                .split
                .get(&class)
                .map(|marks| Rc::clone(&marks.first)),
            Command::Splitbotmark | Command::Splitbotmarks => self
                .marks
                .split
                .get(&class)
                .map(|marks| Rc::clone(&marks.bot)),
            _ => {
                // Native article layout owns a separate page model. Source
                // formats query the actual top/first/bottom page mark state.
                if self.runtime.native_bootstrap {
                    return Err(self.source_map.error(
                        origin,
                        "page mark queries require the unfinished TeX page builder",
                    ));
                }
                self.marks.page.get(&class).and_then(|marks| match command {
                    Command::Topmark | Command::Topmarks => marks.top.clone(),
                    Command::Firstmark | Command::Firstmarks => marks.first.clone(),
                    Command::Botmark | Command::Botmarks => marks.bot.clone(),
                    _ => None,
                })
            }
        })
    }

    pub(super) fn mark_meaning(
        &self,
        kind: TexTokenKind,
        origin: Origin,
    ) -> Result<Option<String>, CompileError> {
        let Some(Primitive::Mark(command)) = self.primitive_meaning(kind) else {
            return Ok(None);
        };
        if !command.expandable() || command.plural() {
            return Ok(None);
        }
        // WEB print_meaning includes even an empty class-zero mark.
        let mut text = String::new();
        if let Some(tokens) = self.mark_tokens(command, 0, origin)? {
            for token in tokens.iter() {
                self.append_write_token(&mut text, token.kind, true, true);
                if text.len() > super::diagnostics::MAX_DIAGNOSTIC_BYTES {
                    return Err(self.source_map.error(origin, "mark meaning exceeds 1 MiB"));
                }
            }
        }
        Ok(Some(text))
    }

    pub(super) fn expand_mark(
        &mut self,
        command: Command,
        origin: Origin,
    ) -> Result<(), CompileError> {
        let class = self.read_mark_class(command, origin)?;
        let tokens = self.mark_tokens(command, class, origin)?;
        if let Some(tokens) = &tokens {
            self.trace_token_list(super::diagnostics::TokenListSource::Mark, tokens, origin)?;
        }
        // begin_token_list(mark_text) does not freeze the list: commands left
        // literal during capture resolve normally when the mark is retrieved.
        self.extra_replay_shared(tokens.unwrap_or_else(|| Rc::from([])), false, origin)
    }

    pub(super) fn reset_split_marks(&mut self) {
        // These results are global work state; groups never restore them.
        // Keep allocation for subsequent splits without retaining old tokens.
        self.marks.split.clear();
    }

    pub(super) fn marks_refer_to_trace(&self, trace: u32) -> bool {
        !self.marks.captured_traces.is_empty() && self.marks.captured_traces.contains(&trace)
    }

    pub(super) fn record_split_mark(
        &mut self,
        class: u16,
        tokens: Rc<[TexToken]>,
        origin: Origin,
    ) -> Result<(), CompileError> {
        if let Some(marks) = self.marks.split.get_mut(&class) {
            marks.bot = tokens;
        } else {
            self.marks.split.try_reserve(1).map_err(|_| {
                self.source_map
                    .error(origin, "unable to allocate split mark class")
            })?;
            self.marks.split.insert(
                class,
                SplitMarks {
                    first: Rc::clone(&tokens),
                    bot: tokens,
                },
            );
        }
        Ok(())
    }
}
