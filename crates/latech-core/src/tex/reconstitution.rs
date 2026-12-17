//! Font-aware TeX word reconstruction after Liang hyphenation.
//!
//! Each machine invocation translates a cut prefix. The main and broken
//! branches advance independently until their original-character cursors meet;
//! shaping whole prefixes and suffixes independently would lose this property
//! when a ligature program propagates a change through the rest of a word.

use super::TexEngine;
use super::boxes::{BoxNode, FontGlyph, GlyphComponents, KernKind};
use crate::{CompileError, Origin};
use std::rc::Rc;

const NON_CHAR: u16 = 256;
const MAX_WORK: usize = 2_000_000;
const MAX_NODES: usize = 131_072;

#[derive(Clone, Copy)]
pub(super) struct SourceLetter {
    pub(super) character: char,
    pub(super) origin: Origin,
    pub(super) font: u16,
    /// Whether the source glyph carried ligature provenance that the
    /// reconstruction validation rejects, matching `ligature_components`.
    pub(super) ligature: bool,
}

pub(super) struct Request<'a> {
    pub(super) font: u16,
    pub(super) letters: &'a [SourceLetter],
    pub(super) breaks: u64,
    /// A same-font predecessor which is removed and reconstructed as hu[0].
    pub(super) initial: Option<&'a FontGlyph>,
    /// Restart from the implicit left boundary when there is no predecessor.
    pub(super) left_boundary: bool,
    /// The actual hypothetical right character; None is TeX's non_char.
    pub(super) right_boundary: Option<u8>,
    pub(super) origin: Origin,
    /// Remaining shared paragraph instruction budget; capped per word.
    pub(super) work_limit: usize,
}

pub(super) struct Output {
    pub(super) nodes: Vec<BoxNode>,
    pub(super) work: usize,
}

#[derive(Clone)]
struct Input {
    code: u16,
    origin: Origin,
}

struct Pending {
    character: u16,
    component: Option<FontGlyph>,
}

#[derive(Default)]
struct Cut {
    components: Vec<FontGlyph>,
    stack: Vec<Pending>,
    nodes: Vec<BoxNode>,
}

#[derive(Default)]
pub(super) struct ReconstructionScratch {
    input: Vec<Input>,
    cut: Cut,
    pre: Vec<BoxNode>,
    post: Vec<BoxNode>,
    replacement: Vec<BoxNode>,
    empty: Option<Rc<[BoxNode]>>,
}

struct Translation {
    end: usize,
    hyphen_passed: usize,
}

struct Machine<'a, 'engine> {
    engine: &'a TexEngine<'engine>,
    font: u16,
    origin: Origin,
    initial: Option<&'a FontGlyph>,
    work: &'a mut usize,
}

impl TexEngine<'_> {
    pub(super) fn source_reconstitute_word(
        &mut self,
        request: Request<'_>,
        scratch: &mut ReconstructionScratch,
        mut missing: impl FnMut(&mut Self, u16, char, Origin) -> Result<(), CompileError>,
    ) -> Result<Output, CompileError> {
        let n = request.letters.len();
        if n == 0
            || n > 63
            || request.breaks & 1 != 0
            || request.breaks >> n != 0
            || request.letters.iter().any(|letter| {
                letter.font != request.font || letter.character as u32 > 255 || letter.ligature
            })
            || request.initial.is_some_and(|glyph| {
                glyph.font != request.font
                    || glyph.character as u32 > 255
                    || glyph.ligature_components().is_some_and(|parts| {
                        parts.iter().any(|part| {
                            part.font != request.font
                                || part.character as u32 > 255
                                || part.ligature_components().is_some()
                        })
                    })
            })
        {
            return Err(self.source_map.error(
                request.origin,
                "invalid original-character context for font-aware hyphenation",
            ));
        }
        let initial = request.initial.filter(|glyph| {
            !(glyph.left_boundary_hit
                && glyph
                    .ligature_components()
                    .is_some_and(|parts| parts.is_empty()))
        });
        let ReconstructionScratch {
            input,
            cut,
            pre,
            post,
            replacement,
            empty,
        } = scratch;
        input.clear();
        input.try_reserve_exact(n + 1).map_err(|_| {
            self.source_map.error(
                request.origin,
                "unable to allocate hyphenation reconstruction input",
            )
        })?;
        input.push(Input {
            code: initial.map_or(NON_CHAR, |glyph| glyph.character as u16),
            origin: initial.map_or(request.origin, |glyph| glyph.origin),
        });
        input.extend(request.letters.iter().map(|letter| Input {
            code: letter.character as u16,
            origin: letter.origin,
        }));
        let mut hyphens = [false; 64];
        let mut remaining = request.breaks;
        while remaining != 0 {
            hyphens[remaining.trailing_zeros() as usize] = true;
            remaining &= remaining - 1;
        }
        let right = request.right_boundary.map_or(NON_CHAR, u16::from);
        let font_boundary = self
            .source_font_boundary_char(request.font)
            .map_or(NON_CHAR, u16::from);
        let hyphen = u8::try_from(self.source_font_hyphen_char(request.font))
            .map(u16::from)
            .map_err(|_| {
                self.source_map.error(
                    request.origin,
                    "invalid hyphen character in font-aware word reconstruction",
                )
            })?;
        let mut j = usize::from(request.initial.is_none() && !request.left_boundary);
        let initial_budget = request.work_limit.min(MAX_WORK);
        let mut work = initial_budget;
        let mut result = Vec::new();
        result
            .try_reserve_exact(n + request.breaks.count_ones() as usize)
            .map_err(|_| {
                self.source_map.error(
                    request.origin,
                    "unable to allocate hyphenation reconstruction nodes",
                )
            })?;
        loop {
            let mut l = j;
            let translated = Machine {
                engine: self,
                font: request.font,
                origin: request.origin,
                initial,
                work: &mut work,
            }
            .translate(cut, input, &hyphens, j..=n, right, hyphen)?;
            j = translated.end + 1;
            let mut hyphen_passed = translated.hyphen_passed;
            if hyphen_passed == 0 {
                append_nodes(self, &mut result, &mut cut.nodes, request.origin)?;
                if hyphens[j - 1] {
                    l = j;
                    hyphen_passed = j - 1;
                }
            }
            while hyphen_passed > 0 {
                std::mem::swap(replacement, &mut cut.nodes);
                let mut i = hyphen_passed;
                hyphens[i] = false;
                let break_origin = input[i].origin;
                // TeX requests the hyphen glyph independently for each actual
                // discretionary, including a missing-character warning.
                let visible_hyphen =
                    self.source_font_hyphen_glyph(request.font, break_origin, &mut missing)?;
                let saved = if let Some(glyph) = visible_hyphen {
                    i += 1;
                    Some(std::mem::replace(
                        &mut input[i],
                        Input {
                            code: glyph.character as u16,
                            origin: break_origin,
                        },
                    ))
                } else {
                    None
                };
                while l <= i {
                    let translated = Machine {
                        engine: self,
                        font: request.font,
                        origin: request.origin,
                        initial,
                        work: &mut work,
                    }
                    .translate(
                        cut,
                        input,
                        &hyphens,
                        l..=i,
                        font_boundary,
                        NON_CHAR,
                    )?;
                    l = translated.end + 1;
                    append_nodes(self, pre, &mut cut.nodes, request.origin)?;
                }
                if let Some(saved) = saved {
                    input[i] = saved;
                    l = i;
                    i -= 1;
                }
                debug_assert_eq!(l, i + 1);
                let saved_boundary = if self.source_font_has_left_boundary(request.font) {
                    l -= 1;
                    let saved = std::mem::replace(
                        &mut input[l],
                        Input {
                            code: NON_CHAR,
                            origin: break_origin,
                        },
                    );
                    Some((l, saved))
                } else {
                    None
                };
                let mut saved_boundary = saved_boundary;
                while l < j {
                    loop {
                        let translated = Machine {
                            engine: self,
                            font: request.font,
                            origin: request.origin,
                            initial,
                            work: &mut work,
                        }
                        .translate(
                            cut,
                            input,
                            &hyphens,
                            l..=n,
                            right,
                            NON_CHAR,
                        )?;
                        l = translated.end + 1;
                        if let Some((index, saved)) = saved_boundary.take() {
                            input[index] = saved;
                        }
                        append_nodes(self, post, &mut cut.nodes, request.origin)?;
                        if l >= j {
                            break;
                        }
                    }
                    while l > j {
                        let translated = Machine {
                            engine: self,
                            font: request.font,
                            origin: request.origin,
                            initial,
                            work: &mut work,
                        }
                        .translate(
                            cut,
                            input,
                            &hyphens,
                            j..=n,
                            right,
                            NON_CHAR,
                        )?;
                        j = translated.end + 1;
                        append_nodes(self, replacement, &mut cut.nodes, request.origin)?;
                    }
                }
                if replacement.len() > 127 {
                    // This is TeX's representational limit, not a resource
                    // failure: retain the original branch and forget the break.
                    append_nodes(self, &mut result, replacement, request.origin)?;
                    pre.clear();
                    post.clear();
                } else {
                    reserve_node(self, &mut result, request.origin)?;
                    result.push(BoxNode::Discretionary {
                        pre: take_fragment(pre, empty),
                        post: take_fragment(post, empty),
                        replace: take_fragment(replacement, empty),
                        origin: break_origin,
                    });
                }
                hyphen_passed = if hyphens[j - 1] { j - 1 } else { 0 };
            }
            if j > n {
                break;
            }
        }
        // The caller owns these buffers for one paragraph. Release large cuts between words.
        use super::boxes::clear_word_buffer;
        clear_word_buffer(&mut cut.components);
        clear_word_buffer(&mut cut.stack);
        clear_word_buffer(&mut cut.nodes);
        clear_word_buffer(pre);
        clear_word_buffer(post);
        clear_word_buffer(replacement);
        Ok(Output {
            nodes: result,
            work: initial_budget - work,
        })
    }
}

impl Machine<'_, '_> {
    fn step(&mut self) -> Result<(), CompileError> {
        if *self.work == 0 {
            return Err(self.engine.source_map.error(
                self.origin,
                "font-aware hyphenation exceeds its instruction-work budget",
            ));
        }
        *self.work -= 1;
        Ok(())
    }

    fn character(&self, input: &Input) -> Result<FontGlyph, CompileError> {
        let code = u8::try_from(input.code).map_err(|_| {
            self.engine.source_map.error(
                input.origin,
                "invalid character in hyphenation reconstruction",
            )
        })?;
        self.engine
            .font_glyph(self.font, char::from(code), input.origin)
    }

    fn translate(
        &mut self,
        cut: &mut Cut,
        input: &[Input],
        hyphens: &[bool; 64],
        range: std::ops::RangeInclusive<usize>,
        mut boundary: u16,
        mut hyphen: u16,
    ) -> Result<Translation, CompileError> {
        let (mut j, n) = range.into_inner();
        if j > n || n >= input.len() {
            return Err(self.engine.source_map.error(
                self.origin,
                "invalid cut-prefix cursor in hyphenation reconstruction",
            ));
        }
        let mut left = input[j].code;
        let Cut {
            components,
            stack,
            nodes,
        } = cut;
        debug_assert!(components.is_empty() && stack.is_empty() && nodes.is_empty());
        let mut ligature = false;
        let mut left_hit = false;
        let mut right_hit = false;
        if j == 0 {
            if let Some(initial) = self.initial {
                let original_components = initial.ligature_components();
                ligature = original_components.is_some();
                left_hit = ligature && initial.left_boundary_hit;
                let originals =
                    original_components.unwrap_or_else(|| std::slice::from_ref(initial));
                components.try_reserve(originals.len()).map_err(|_| {
                    self.engine.source_map.error(
                        self.origin,
                        "unable to allocate initial ligature components",
                    )
                })?;
                components.extend(originals.iter().cloned());
            }
        } else if left < NON_CHAR {
            reserve_glyph(self.engine, components, self.origin)?;
            components.push(self.character(&input[j])?);
        }
        let mut right = if j < n { input[j + 1].code } else { boundary };
        let mut right_hyphen = if hyphens[j] { hyphen } else { NON_CHAR };
        let mut hyphen_passed = 0usize;
        let mut kern = 0i64;
        loop {
            self.step()?;
            let test = if right_hyphen < NON_CHAR {
                right_hyphen
            } else {
                right
            };
            let instruction = self.engine.source_font_reconstitution_pair(
                self.font,
                left,
                test,
                self.work,
                self.origin,
                "font-aware hyphenation exceeds its instruction-work budget",
            )?;
            let mut done = true;
            if let Some((instruction, amount)) = instruction {
                if right_hyphen < NON_CHAR {
                    hyphen_passed = j;
                    hyphen = NON_CHAR;
                    right_hyphen = NON_CHAR;
                    continue;
                }
                if hyphen < NON_CHAR && hyphens[j] {
                    hyphen_passed = j;
                    hyphen = NON_CHAR;
                }
                if instruction.op >= 128 {
                    kern = amount;
                } else {
                    if left == NON_CHAR {
                        left_hit = true;
                    }
                    if j == n && stack.is_empty() {
                        right_hit = true;
                    }
                    let code = u16::from(instruction.remainder);
                    match instruction.op {
                        1 | 5 => {
                            left = code;
                            ligature = true;
                        }
                        2 | 6 => {
                            right = code;
                            if let Some(pending) = stack.last_mut() {
                                pending.character = code;
                            } else {
                                let component = if j == n {
                                    boundary = NON_CHAR;
                                    None
                                } else {
                                    Some(self.character(&input[j + 1])?)
                                };
                                reserve_pending(self.engine, stack, self.origin)?;
                                stack.push(Pending {
                                    character: code,
                                    component,
                                });
                            }
                        }
                        3 => {
                            right = code;
                            reserve_pending(self.engine, stack, self.origin)?;
                            stack.push(Pending {
                                character: code,
                                component: None,
                            });
                        }
                        7 | 11 => {
                            self.wrap(
                                nodes,
                                components,
                                left,
                                &mut ligature,
                                &mut left_hit,
                                false,
                                input[j].origin,
                            )?;
                            left = code;
                            ligature = true;
                        }
                        _ => {
                            left = code;
                            ligature = true;
                            if !stack.is_empty() {
                                self.pop(
                                    stack,
                                    components,
                                    input,
                                    hyphens,
                                    n,
                                    boundary,
                                    hyphen,
                                    &mut j,
                                    &mut right,
                                    &mut right_hyphen,
                                )?;
                            } else if j == n {
                                // The right boundary is consumed symbolically.
                                self.wrap(
                                    nodes,
                                    components,
                                    left,
                                    &mut ligature,
                                    &mut left_hit,
                                    right_hit,
                                    input[j].origin,
                                )?;
                                return Ok(Translation {
                                    end: j,
                                    hyphen_passed,
                                });
                            } else {
                                reserve_glyph(self.engine, components, self.origin)?;
                                components.push(self.character(&input[j + 1])?);
                                j += 1;
                                right = if j < n { input[j + 1].code } else { boundary };
                                right_hyphen = if hyphens[j] { hyphen } else { NON_CHAR };
                            }
                        }
                    }
                    done = instruction.op > 4 && instruction.op != 7;
                }
            } else if right_hyphen < NON_CHAR {
                right_hyphen = NON_CHAR;
                continue;
            }
            if !done {
                continue;
            }
            let terminal_right_hit = right_hit && stack.is_empty();
            self.wrap(
                nodes,
                components,
                left,
                &mut ligature,
                &mut left_hit,
                terminal_right_hit,
                input[j].origin,
            )?;
            if terminal_right_hit {
                right_hit = false;
            }
            if kern != 0 {
                reserve_node(self.engine, nodes, self.origin)?;
                nodes.push(BoxNode::Kern {
                    width: kern,
                    kind: KernKind::Normal,
                    origin: input[j].origin,
                });
                kern = 0;
            }
            if let Some(pending) = stack.last() {
                left = pending.character;
                ligature = true;
                self.pop(
                    stack,
                    components,
                    input,
                    hyphens,
                    n,
                    boundary,
                    hyphen,
                    &mut j,
                    &mut right,
                    &mut right_hyphen,
                )?;
            } else {
                return Ok(Translation {
                    end: j,
                    hyphen_passed,
                });
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn pop(
        &self,
        stack: &mut Vec<Pending>,
        components: &mut Vec<FontGlyph>,
        input: &[Input],
        hyphens: &[bool; 64],
        n: usize,
        boundary: u16,
        hyphen: u16,
        j: &mut usize,
        right: &mut u16,
        right_hyphen: &mut u16,
    ) -> Result<(), CompileError> {
        let pending = stack.pop().expect("checked nonempty ligature stack");
        if let Some(component) = pending.component {
            reserve_glyph(self.engine, components, self.origin)?;
            components.push(component);
            *j += 1;
        }
        if let Some(pending) = stack.last() {
            *right = pending.character;
        } else {
            *right = if *j < n { input[*j + 1].code } else { boundary };
            *right_hyphen = if hyphens[*j] { hyphen } else { NON_CHAR };
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn wrap(
        &self,
        nodes: &mut Vec<BoxNode>,
        components: &mut Vec<FontGlyph>,
        character: u16,
        ligature: &mut bool,
        left_hit: &mut bool,
        right_hit: bool,
        fallback_origin: Origin,
    ) -> Result<(), CompileError> {
        if *ligature {
            let mut origin = components
                .first()
                .map_or(fallback_origin, |part| part.origin);
            if let Some(first) = components.first()
                && components
                    .iter()
                    .all(|part| part.origin.expansion == first.origin.expansion)
            {
                let span = crate::Span {
                    start: components
                        .iter()
                        .map(|part| part.origin.span.start)
                        .min()
                        .unwrap(),
                    end: components
                        .iter()
                        .map(|part| part.origin.span.end)
                        .max()
                        .unwrap(),
                };
                if self.engine.source_map.locate(span).is_some() {
                    origin.span = span;
                }
            }
            let code = u8::try_from(character).map_err(|_| {
                self.engine
                    .source_map
                    .error(origin, "invalid output ligature in word reconstruction")
            })?;
            let mut glyph = self
                .engine
                .font_glyph(self.font, char::from(code), origin)?;
            glyph.components = GlyphComponents::Ligature(components.drain(..).collect());
            glyph.left_boundary_hit = *left_hit;
            glyph.right_boundary_hit = right_hit;
            reserve_node(self.engine, nodes, origin)?;
            nodes.push(BoxNode::Glyph(glyph));
            *ligature = false;
            *left_hit = false;
        } else {
            for component in components.drain(..) {
                reserve_node(self.engine, nodes, component.origin)?;
                nodes.push(BoxNode::Glyph(component));
            }
        }
        Ok(())
    }
}

fn take_fragment(nodes: &mut Vec<BoxNode>, empty: &mut Option<Rc<[BoxNode]>>) -> Rc<[BoxNode]> {
    if nodes.is_empty() {
        Rc::clone(empty.get_or_insert_default())
    } else {
        nodes.drain(..).collect()
    }
}

fn reserve_node(
    engine: &TexEngine<'_>,
    list: &mut Vec<BoxNode>,
    origin: Origin,
) -> Result<(), CompileError> {
    if list.len() >= MAX_NODES {
        return Err(engine
            .source_map
            .error(origin, "hyphenation reconstruction node limit exceeded"));
    }
    list.try_reserve(1).map_err(|_| {
        engine.source_map.error(
            origin,
            "unable to allocate hyphenation reconstruction nodes",
        )
    })
}

fn reserve_glyph(
    engine: &TexEngine<'_>,
    list: &mut Vec<FontGlyph>,
    origin: Origin,
) -> Result<(), CompileError> {
    if list.len() >= MAX_NODES {
        return Err(engine
            .source_map
            .error(origin, "hyphenation ligature component limit exceeded"));
    }
    list.try_reserve(1).map_err(|_| {
        engine
            .source_map
            .error(origin, "unable to allocate hyphenation ligature components")
    })
}

fn reserve_pending(
    engine: &TexEngine<'_>,
    list: &mut Vec<Pending>,
    origin: Origin,
) -> Result<(), CompileError> {
    if list.len() >= MAX_NODES {
        return Err(engine
            .source_map
            .error(origin, "hyphenation ligature stack limit exceeded"));
    }
    list.try_reserve(1).map_err(|_| {
        engine
            .source_map
            .error(origin, "unable to allocate hyphenation ligature stack")
    })
}

fn append_nodes(
    engine: &TexEngine<'_>,
    list: &mut Vec<BoxNode>,
    other: &mut Vec<BoxNode>,
    origin: Origin,
) -> Result<(), CompileError> {
    if other.len() > MAX_NODES.saturating_sub(list.len()) {
        return Err(engine
            .source_map
            .error(origin, "hyphenation reconstruction node limit exceeded"));
    }
    list.try_reserve(other.len()).map_err(|_| {
        engine.source_map.error(
            origin,
            "unable to allocate hyphenation reconstruction nodes",
        )
    })?;
    list.append(other);
    Ok(())
}
