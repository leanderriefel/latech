//! TeX's one-token `dont_expand` marker, distinct from copied list material.
//!
//! The marker does not change the control token's identity. On its next raw
//! read, only an expandable command has the temporary relax command with
//! `no_expand_flag=257`; unexpandable commands retain their normal meaning.
//! A saved body or a backed-up token retains the original token, not the
//! consumed marker. An assignment can separately snapshot the relax meaning.
//!
//! Reference: TeX WEB's `no_expand_flag` and `dont_expand` sections:
//! https://github.com/TeX-Live/texlive-source/blob/trunk/texk/web2c/tex.web

use super::{InputFrame, Key, MAX_EXPANSION_DEPTH, Meaning, Primitive, TexEngine, TexTokenKind};
use crate::{CompileError, Origin};
use std::rc::Rc;

impl TexEngine<'_> {
    /// Whether this token's binding is an expandable TeX command. Protected
    /// macros are still expandable commands; their definition-copy exception
    /// does not turn them into the temporary noexpand relax command.
    pub(super) fn token_command_expandable(&self, kind: TexTokenKind) -> bool {
        let key = match kind {
            TexTokenKind::Control(id) => Key::Control(id),
            TexTokenKind::Active(character) => Key::Active(character),
            _ => return false,
        };
        match self.bindings.get(&key) {
            None | Some(Meaning::Undefined | Meaning::Macro(_)) => true,
            Some(Meaning::Primitive(primitive)) => match primitive {
                &super::alignments::END_TEMPLATE
                | Primitive::Noexpand
                | Primitive::Expandafter
                | Primitive::Csname
                | Primitive::Unless
                | Primitive::Iftrue
                | Primitive::Iffalse
                | Primitive::Ifdefined
                | Primitive::Ifcsname
                | Primitive::Ifincsname
                | Primitive::Ifx
                | Primitive::Ifnum
                | Primitive::If
                | Primitive::Ifcat
                | Primitive::Ifodd
                | Primitive::Ifcase
                | Primitive::Or
                | Primitive::Else
                | Primitive::Fi
                | Primitive::The
                | Primitive::Number
                | Primitive::Input
                | Primitive::Endinput
                | Primitive::Scantokens
                | Primitive::Utility(_) => true,
                Primitive::Runtime(command) => command.expandable(),
                Primitive::Latex(command) => command.expandable(),
                Primitive::Extra(command) => command.expandable(),
                Primitive::Expansion(command) => command.expandable(),
                Primitive::Font(command) => command.expandable(),
                Primitive::Box(command) => command.conditional(),
                Primitive::Mark(command) => command.expandable(),
                Primitive::Dimension(super::dimensions::Command::Ifdim)
                | Primitive::Stream(super::streams::Command::Ifeof) => true,
                _ => false,
            },
            _ => false,
        }
    }

    pub(super) fn push_noexpand(&mut self, origin: Origin) -> Result<(), CompileError> {
        let token = self.next_raw_normal()?.ok_or_else(|| {
            self.source_map
                .error(origin, "missing token after \\noexpand")
        })?;
        let needed = 1 + usize::from(self.lookahead.is_some());
        if self.frames.len() + needed > MAX_EXPANSION_DEPTH {
            return Err(self
                .source_map
                .error(origin, "macro expansion depth exceeded"));
        }
        if let Some(pending) = self.lookahead.take() {
            self.frames.push(InputFrame::Replay {
                tokens: Rc::from([pending]),
                index: 0,
                frozen: self.lookahead_frozen,
            });
        }
        // Non-control tokens also pass through this one-token frame, retaining
        // their ordinary command, category, source, and group effects.
        let token = self.alignment_back_token(token);
        self.frames.push(InputFrame::Noexpand { token });
        Ok(())
    }

    /// A transient tag and a let-snapshotted relax257 compare equally. Neither
    /// compares equal to TeX's ordinary relax256 command.
    pub(super) fn current_noexpand_relax(&self, kind: TexTokenKind, tagged: bool) -> bool {
        tagged || self.primitive_meaning(kind) == Some(Primitive::NoexpandRelax)
    }

    /// Assignment snapshots the current command, while back_input and saved
    /// definition bodies keep only the original token's identity.
    pub(super) fn current_raw_meaning(&self, kind: TexTokenKind) -> Meaning {
        if self.raw_noexpand {
            return Meaning::Primitive(Primitive::NoexpandRelax);
        }
        match kind {
            TexTokenKind::Control(id) => self
                .bindings
                .get(&Key::Control(id))
                .cloned()
                .unwrap_or(Meaning::Undefined),
            TexTokenKind::Active(character) => self
                .bindings
                .get(&Key::Active(character))
                .cloned()
                .unwrap_or(Meaning::Undefined),
            kind => Meaning::Token(kind),
        }
    }
}
