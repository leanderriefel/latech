//! Streaming TeX82 page-break selection for native vertical contributions.
//!
//! This module owns accounting and the contribution/page boundary only. The
//! caller runs output routines, handles marks, packs box 255 and ships pages.
//! Unconsumed break nodes remain at the front of the contribution queue.
//! A selected penalty is changed to 10000 before that list is replayed.
//! Reference: TeX WEB build_page, freeze_page_specs and fire_up:
//! https://github.com/TeX-Live/texlive-source/blob/trunk/texk/web2c/tex.web

use super::boxes::{BoxKind, BoxNode};
use super::dimensions::{Glue, MAX_DIMENSION};
use super::parameters::GlueParameter;
use crate::{CompileError, Origin};
use std::collections::{BTreeMap, VecDeque};
use std::rc::Rc;

const INF_BAD: i64 = 10_000;
const INF_PENALTY: i64 = 10_000;
const EJECT_PENALTY: i64 = -10_000;
const DEPLORABLE: i64 = 100_000;
pub(super) const AWFUL_BAD: i64 = 1_073_741_823;
const MAX_PAGE_NODES: usize = 131_072;
const MAX_INSERTION_WORK: usize = 2_000_000;

#[derive(Clone, Copy, Debug)]
pub(super) struct Settings {
    pub(super) goal: i64,
    pub(super) max_depth: i64,
    pub(super) top_skip: Glue,
    pub(super) save_discards: bool,
    /// Physical/expanded origin for the derived top-skip glue.
    pub(super) origin: Origin,
}

#[derive(Debug)]
pub(super) struct PageBreak {
    pub(super) page: Vec<BoxNode>,
    /// The goal saved when the winning candidate was selected.
    pub(super) goal: i64,
    pub(super) max_depth: i64,
    pub(super) output_penalty: i64,
    pub(super) origin: Origin,
    pub(super) insertions: Vec<InsertionPlan>,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct InsertionSettings {
    pub(super) factor: i64,
    pub(super) limit: i64,
    pub(super) skip: Glue,
    pub(super) initial_height: i64,
}

pub(super) enum PageTrace<'a> {
    Specs {
        goal: i64,
        max_depth: i64,
    },
    Break {
        so_far: &'a [i64; 8],
        badness: i64,
        penalty: i64,
        cost: i64,
        best: bool,
    },
    Split {
        class: u8,
        target: i64,
        accepted: i64,
        penalty: i64,
    },
}

pub(super) trait PageContext {
    fn trace_page(&mut self, event: PageTrace<'_>, origin: Origin) -> Result<(), CompileError>;

    fn insertion_settings(
        &mut self,
        class: u8,
        first: bool,
        origin: Origin,
    ) -> Result<InsertionSettings, CompileError>;

    fn infinite_skip_shrink(&mut self, class: u8, origin: Origin) -> Result<(), CompileError>;

    fn infinite_page_shrink(&mut self, origin: Origin) -> Result<(), CompileError>;

    fn infinite_split_shrink(&mut self, origin: Origin) -> Result<(), CompileError>;
}

#[derive(Clone, Copy, Debug)]
pub(super) struct InsertionSplit {
    pub(super) node: usize,
    pub(super) at: usize,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct InsertionPlan {
    pub(super) class: u8,
    pub(super) last: usize,
    pub(super) split: Option<InsertionSplit>,
}

pub(super) struct PageActivity<'a> {
    pub(super) page: &'a [BoxNode],
    pub(super) pending: &'a VecDeque<BoxNode>,
    pub(super) totals: Option<&'a [i64; 8]>,
    pub(super) insertions: Vec<InsertionActivity>,
}

pub(super) struct InsertionActivity {
    pub(super) class: u8,
    pub(super) added: i64,
    pub(super) split: Option<usize>,
}

#[derive(Clone)]
struct InsertionClass {
    height: i64,
    last: Option<usize>,
    split: Option<InsertionSplit>,
    winning: Option<InsertionPlan>,
}

#[derive(Clone, Copy, Default, Eq, PartialEq)]
enum Contents {
    #[default]
    Empty,
    InsertsOnly,
    BoxThere,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct BreakError {
    pub(super) origin: Origin,
    pub(super) message: &'static str,
}

pub(super) enum PumpError {
    Break(BreakError),
    Execution(CompileError),
}

impl From<BreakError> for PumpError {
    fn from(error: BreakError) -> Self {
        Self::Break(error)
    }
}

impl From<CompileError> for PumpError {
    fn from(error: CompileError) -> Self {
        Self::Execution(error)
    }
}

#[derive(Clone)]
pub(super) struct State {
    page: Vec<BoxNode>,
    pending: VecDeque<BoxNode>,
    pub(super) discards: Vec<BoxNode>,
    contents: Contents,
    insertions: BTreeMap<u8, InsertionClass>,
    insert_penalties: i64,
    insertion_work: usize,
    max_depth: i64,
    // goal, total, normal/fil/fill/filll stretch, normal shrink, depth.
    so_far: [i64; 8],
    best: Option<usize>,
    best_goal: i64,
    least_cost: i64,
    last_penalty: i64,
    last_kern: i64,
    last_skip: Option<Glue>,
    last_node_type: i64,
}

impl Default for State {
    fn default() -> Self {
        Self {
            page: Vec::new(),
            pending: VecDeque::new(),
            discards: Vec::new(),
            contents: Contents::Empty,
            insertions: BTreeMap::new(),
            insert_penalties: 0,
            insertion_work: 0,
            max_depth: 0,
            so_far: [0; 8],
            best: None,
            best_goal: 0,
            least_cost: AWFUL_BAD,
            last_penalty: 0,
            last_kern: 0,
            last_skip: None,
            last_node_type: -1,
        }
    }
}

impl State {
    /// Queue without building, for a caller which currently owns control.
    pub(super) fn enqueue(&mut self, node: BoxNode) -> Result<(), BreakError> {
        let origin = node_origin(&node);
        self.check_capacity(1, origin)?;
        self.pending
            .try_reserve(1)
            .map_err(|_| failure(origin, "could not allocate page contribution"))?;
        self.pending.push_back(node);
        Ok(())
    }

    /// Put held-over contributions back before subsequently queued material.
    /// Output-routine generated material, if any, must precede these nodes;
    /// the caller may prepend it in a second call before pumping.
    pub(super) fn prepend_remainder(&mut self, nodes: Vec<BoxNode>) -> Result<(), BreakError> {
        let Some(first) = nodes.first() else {
            return Ok(());
        };
        self.reserve_remainder(nodes.len(), node_origin(first))?;
        for node in nodes.into_iter().rev() {
            self.pending.push_front(node);
        }
        Ok(())
    }

    fn reserve_remainder(&mut self, added: usize, origin: Origin) -> Result<(), BreakError> {
        self.check_capacity(added, origin)?;
        self.pending
            .try_reserve(added)
            .map_err(|_| failure(origin, "could not restore page contributions"))
    }

    pub(super) fn is_empty(&self) -> bool {
        self.page.is_empty() && self.pending.is_empty()
    }

    pub(super) fn format_boundary_error(&self) -> Option<&'static str> {
        (!self.is_empty()).then_some("cannot capture a format with pending TeX page contributions")
    }

    pub(super) fn pending_tail(&self) -> Option<&BoxNode> {
        self.pending.back()
    }
    pub(super) fn any_alignment_node(&self, mut matches: impl FnMut(&BoxNode) -> bool) -> bool {
        self.page
            .iter()
            .chain(self.pending.iter())
            .any(&mut matches)
    }
    pub(super) fn pending_tail_mut(&mut self) -> Option<&mut BoxNode> {
        self.pending.back_mut()
    }

    pub(super) fn pop_pending_tail(&mut self) -> Option<BoxNode> {
        self.pending.pop_back()
    }

    /// TeX masks empty-page accounting outside an active output routine.
    /// Inside output, the triggering totals survive, except depth is reset by
    /// start_new_page. The saved winning packing goal is returned separately.
    pub(super) fn dimension(&self, index: usize, output_active: bool) -> i64 {
        if self.contents == Contents::Empty && !output_active {
            if index == 0 { MAX_DIMENSION } else { 0 }
        } else {
            self.so_far[index]
        }
    }

    /// These assignments are global, independent of save levels. A first box
    /// freezes fresh settings and overwrites any prior empty-page assignment.
    pub(super) fn set_dimension(&mut self, index: usize, value: i64) -> Result<(), &'static str> {
        let slot = self
            .so_far
            .get_mut(index)
            .ok_or("invalid page dimension index")?;
        if !(-MAX_DIMENSION..=MAX_DIMENSION).contains(&value) {
            return Err("page dimension assignment exceeds TeX's dimension range");
        }
        *slot = value;
        Ok(())
    }

    pub(super) fn last_penalty(&self) -> i64 {
        self.last_penalty
    }
    pub(super) fn last_kern(&self) -> i64 {
        self.last_kern
    }
    pub(super) fn last_skip(&self) -> Option<Glue> {
        self.last_skip
    }
    pub(super) fn last_node_type(&self) -> i64 {
        self.last_node_type
    }

    pub(super) fn insert_penalties(&self) -> i64 {
        self.insert_penalties
    }

    pub(super) fn activity_lists(
        &self,
        factor: impl Fn(u8) -> i64,
        origin: Origin,
    ) -> Result<PageActivity<'_>, BreakError> {
        let mut insertions = Vec::with_capacity(self.insertions.len());
        let mut ordinals = [0usize; 256];
        for (index, node) in self.page.iter().enumerate() {
            if let BoxNode::Insertion { class, .. } = node
                && self
                    .insertions
                    .get(class)
                    .ok_or_else(|| failure(origin, "current page insertion has no class record"))?
                    .split
                    .is_some_and(|split| index <= split.node)
            {
                ordinals[usize::from(*class)] += 1;
            }
        }
        for (&class, state) in &self.insertions {
            insertions.push(InsertionActivity {
                class,
                added: weighted(state.height, factor(class), origin)?,
                split: state.split.map(|_| ordinals[usize::from(class)]),
            });
        }
        Ok(PageActivity {
            page: &self.page,
            pending: &self.pending,
            totals: (self.contents != Contents::Empty).then_some(&self.so_far),
            insertions,
        })
    }

    pub(super) fn set_insert_penalties(&mut self, value: i64) {
        self.insert_penalties = value;
    }

    /// Run at genuine executive build-page boundaries. Rules, skips, kerns,
    /// marks and whatsits can be queued without triggering this operation.
    /// A final kern remains pending until its successor becomes available.
    pub(super) fn pump(
        &mut self,
        settings: Settings,
        context: &mut impl PageContext,
    ) -> Result<Option<PageBreak>, PumpError> {
        while let Some(mut node) = self.pending.pop_front() {
            let origin = node_origin(&node);
            self.update_last(&node);
            match &mut node {
                BoxNode::Discretionary { .. } => {
                    return Err(failure(
                        origin,
                        "discretionary nodes cannot be contributed to a vertical TeX page",
                    )
                    .into());
                }
                BoxNode::Glyph(_) => {
                    return Err(failure(
                        origin,
                        "glyph nodes cannot be contributed to a vertical TeX page",
                    )
                    .into());
                }
                BoxNode::Glue { .. } | BoxNode::Kern { .. } | BoxNode::Penalty { .. }
                    if self.contents != Contents::BoxThere =>
                {
                    if settings.save_discards {
                        self.discards
                            .try_reserve(1)
                            .map_err(|_| failure(origin, "could not allocate page discards"))?;
                        self.discards.push(node);
                    }
                    continue;
                }
                BoxNode::Box { value, .. } if self.contents != Contents::BoxThere => {
                    self.begin_page(settings, value.height, node, context)?;
                    continue;
                }
                BoxNode::Rule { height, .. } if self.contents != Contents::BoxThere => {
                    self.begin_page(settings, height.unwrap_or(0), node, context)?;
                    continue;
                }
                BoxNode::Kern { .. } if self.pending.is_empty() => {
                    self.pending.push_front(node);
                    return Ok(None);
                }
                BoxNode::Insertion { .. } => {
                    self.plan_insertion(&mut node, settings, context)?;
                }
                _ => {}
            }
            let penalty = match &node {
                BoxNode::Glue { .. } => self.page.last().is_some_and(precedes_break).then_some(0),
                BoxNode::Kern { .. } => {
                    matches!(self.pending.front(), Some(BoxNode::Glue { .. })).then_some(0)
                }
                BoxNode::Penalty { value, .. } => Some(*value),
                _ => None,
            };
            if let Some(penalty) = penalty.filter(|&value| value < INF_PENALTY) {
                let badness = self.badness(origin)?;
                let mut cost = if badness == AWFUL_BAD {
                    AWFUL_BAD
                } else if penalty <= EJECT_PENALTY {
                    penalty
                } else if badness < INF_BAD {
                    sum(
                        sum(badness, penalty, origin)?,
                        self.insert_penalties,
                        origin,
                    )?
                } else {
                    DEPLORABLE
                };
                if self.insert_penalties >= INF_PENALTY {
                    cost = AWFUL_BAD;
                }
                let best = cost <= self.least_cost;
                context.trace_page(
                    PageTrace::Break {
                        so_far: &self.so_far,
                        badness,
                        penalty,
                        cost,
                        best,
                    },
                    origin,
                )?;
                if best {
                    self.best = Some(self.page.len());
                    self.best_goal = self.so_far[0];
                    self.least_cost = cost;
                    self.charge_insertion_work(self.insertions.len(), origin)?;
                    for (&class, state) in &mut self.insertions {
                        state.winning = state.last.map(|last| InsertionPlan {
                            class,
                            last,
                            split: state.split,
                        });
                    }
                }
                if cost == AWFUL_BAD || penalty <= EJECT_PENALTY {
                    return Ok(Some(self.fire(node)?));
                }
            }
            // Only glue retained on this page is made finite. A discarded
            // node or a breakpoint moved to the next page must not report.
            if let BoxNode::Glue { spec, .. } = &mut node
                && spec.shrink.order != 0
                && spec.shrink.amount != 0
            {
                context.infinite_page_shrink(origin)?;
                spec.shrink.order = 0;
            }
            self.account(&node)?;
            self.page
                .try_reserve(1)
                .map_err(|_| failure(origin, "could not allocate current page node"))?;
            self.page.push(node);
        }
        Ok(None)
    }

    fn begin_page(
        &mut self,
        settings: Settings,
        first_height: i64,
        node: BoxNode,
        context: &mut impl PageContext,
    ) -> Result<(), PumpError> {
        let origin = node_origin(&node);
        if self.contents == Contents::Empty {
            self.freeze_page_specs(settings, Contents::BoxThere, context, origin)?;
        } else {
            self.contents = Contents::BoxThere;
        }
        let mut spec = settings.top_skip;
        spec.width = if spec.width > first_height {
            spec.width
                .checked_sub(first_height)
                .ok_or_else(|| failure(origin, "page top skip arithmetic overflow"))?
        } else {
            0
        };
        self.check_capacity(2, origin)?;
        self.pending
            .try_reserve(2)
            .map_err(|_| failure(origin, "could not allocate page top skip"))?;
        self.pending.push_front(node);
        self.pending
            .push_front(BoxNode::parameter_glue(GlueParameter::Top, spec, origin));
        Ok(())
    }

    fn freeze_page_specs(
        &mut self,
        settings: Settings,
        contents: Contents,
        context: &mut impl PageContext,
        origin: Origin,
    ) -> Result<(), PumpError> {
        if !(-MAX_DIMENSION..=MAX_DIMENSION).contains(&settings.goal)
            || !(-MAX_DIMENSION..=MAX_DIMENSION).contains(&settings.max_depth)
        {
            return Err(failure(
                settings.origin,
                "page specifications exceed TeX's dimension range",
            )
            .into());
        }
        self.contents = contents;
        self.max_depth = settings.max_depth;
        self.so_far = [0; 8];
        self.so_far[0] = settings.goal;
        self.best = None;
        self.least_cost = AWFUL_BAD;
        context.trace_page(
            PageTrace::Specs {
                goal: settings.goal,
                max_depth: settings.max_depth,
            },
            origin,
        )?;
        Ok(())
    }

    fn charge_insertion_work(&mut self, added: usize, origin: Origin) -> Result<(), BreakError> {
        if added > MAX_INSERTION_WORK.saturating_sub(self.insertion_work) {
            return Err(failure(
                origin,
                "insertion page planning work limit exceeded",
            ));
        }
        self.insertion_work += added;
        Ok(())
    }

    fn plan_insertion(
        &mut self,
        node: &mut BoxNode,
        settings: Settings,
        context: &mut impl PageContext,
    ) -> Result<(), PumpError> {
        let BoxNode::Insertion {
            class,
            value,
            split_max_depth,
            float_cost,
            origin,
            ..
        } = node
        else {
            unreachable!("insertion planner node");
        };
        let origin = *origin;
        if self.contents == Contents::Empty {
            self.freeze_page_specs(settings, Contents::InsertsOnly, context, origin)?;
        }
        if self
            .insertions
            .get(class)
            .is_some_and(|state| state.split.is_some())
        {
            self.insert_penalties = sum(self.insert_penalties, *float_cost, origin)?;
            return Ok(());
        }
        let first = !self.insertions.contains_key(class);
        let config = context.insertion_settings(*class, first, origin)?;
        if first {
            let initial = weighted(config.initial_height, config.factor, origin)?;
            self.so_far[0] = sum(
                sum(self.so_far[0], -initial, origin)?,
                -config.skip.width,
                origin,
            )?;
            let index = 2 + usize::from(config.skip.stretch.order);
            let slot = self
                .so_far
                .get_mut(index)
                .filter(|_| index <= 5)
                .ok_or_else(|| failure(origin, "invalid insertion skip stretch order"))?;
            *slot = sum(*slot, config.skip.stretch.amount, origin)?;
            self.so_far[6] = sum(self.so_far[6], config.skip.shrink.amount, origin)?;
            if config.skip.shrink.order != 0 && config.skip.shrink.amount != 0 {
                context.infinite_skip_shrink(*class, origin)?;
            }
            self.insertions.insert(
                *class,
                InsertionClass {
                    height: config.initial_height,
                    last: None,
                    split: None,
                    winning: None,
                },
            );
        }
        let mut state = self
            .insertions
            .remove(class)
            .expect("insertion class initialized");
        state.last = Some(self.page.len());
        let natural = sum(value.height, value.depth, origin)?;
        let needed = weighted(natural, config.factor, origin)?;
        let available = sum(
            sum(
                sum(self.so_far[0], -self.so_far[1], origin)?,
                -self.so_far[7],
                origin,
            )?,
            self.so_far[6],
            origin,
        )?;
        if (needed <= 0 || needed <= available)
            && sum(natural, state.height, origin)? <= config.limit
        {
            self.so_far[0] = sum(self.so_far[0], -needed, origin)?;
            state.height = sum(state.height, natural, origin)?;
        } else {
            let mut target = if config.factor <= 0 {
                MAX_DIMENSION
            } else {
                let unweighted = sum(
                    sum(self.so_far[0], -self.so_far[1], origin)?,
                    -self.so_far[7],
                    origin,
                )?;
                if config.factor == 1000 {
                    unweighted
                } else {
                    (unweighted / config.factor)
                        .checked_mul(1000)
                        .ok_or_else(|| {
                            failure(origin, "insertion split target arithmetic overflow")
                        })?
                }
            };
            target = target.min(sum(config.limit, -state.height, origin)?);
            self.charge_insertion_work(value.nodes.len(), origin)?;
            let selected = super::vertical_break::select(
                &value.nodes,
                target,
                *split_max_depth,
                context,
                origin,
            )?;
            if selected.finite_shrink_end != 0 {
                self.charge_insertion_work(value.nodes.len(), origin)?;
                let nodes = &mut Rc::make_mut(value).nodes;
                selected.make_shrink_finite(0, Rc::make_mut(nodes));
            }
            let accepted = sum(selected.height, selected.depth, origin)?;
            state.height = sum(state.height, accepted, origin)?;
            context.trace_page(
                PageTrace::Split {
                    class: *class,
                    target,
                    accepted,
                    penalty: selected.penalty,
                },
                origin,
            )?;
            self.so_far[0] = sum(
                self.so_far[0],
                -weighted(accepted, config.factor, origin)?,
                origin,
            )?;
            state.split = Some(InsertionSplit {
                node: self.page.len(),
                at: selected.at,
            });
            self.insert_penalties = sum(self.insert_penalties, selected.penalty, origin)?;
        }
        self.insertions.insert(*class, state);
        Ok(())
    }

    fn update_last(&mut self, node: &BoxNode) {
        self.last_penalty = 0;
        self.last_kern = 0;
        self.last_skip = None;
        self.last_node_type = node_type(node);
        match node {
            BoxNode::Glue { spec, .. } => self.last_skip = Some(*spec),
            BoxNode::Kern { width, .. } => self.last_kern = *width,
            BoxNode::Penalty { value, .. } => self.last_penalty = *value,
            _ => {}
        }
    }

    fn account(&mut self, node: &BoxNode) -> Result<(), BreakError> {
        let origin = node_origin(node);
        match node {
            BoxNode::Box { value, .. } => {
                self.so_far[1] = sum(
                    sum(self.so_far[1], self.so_far[7], origin)?,
                    value.height,
                    origin,
                )?;
                self.so_far[7] = value.depth;
            }
            BoxNode::Image { image, .. } => {
                self.so_far[1] = sum(
                    sum(self.so_far[1], self.so_far[7], origin)?,
                    image.height,
                    origin,
                )?;
                self.so_far[7] = image.depth;
            }
            BoxNode::Rule { height, depth, .. } => {
                self.so_far[1] = sum(
                    sum(self.so_far[1], self.so_far[7], origin)?,
                    height.unwrap_or(0),
                    origin,
                )?;
                self.so_far[7] = depth.unwrap_or(0);
            }
            BoxNode::Glue { spec, .. } => {
                let index = 2 + usize::from(spec.stretch.order);
                let slot = self
                    .so_far
                    .get_mut(index)
                    .filter(|_| index <= 5)
                    .ok_or_else(|| failure(origin, "invalid page glue stretch order"))?;
                *slot = sum(*slot, spec.stretch.amount, origin)?;
                self.so_far[6] = sum(self.so_far[6], spec.shrink.amount, origin)?;
                self.so_far[1] = sum(
                    sum(self.so_far[1], self.so_far[7], origin)?,
                    spec.width,
                    origin,
                )?;
                self.so_far[7] = 0;
            }
            BoxNode::Kern { width, .. } => {
                self.so_far[1] = sum(sum(self.so_far[1], self.so_far[7], origin)?, *width, origin)?;
                self.so_far[7] = 0;
            }
            BoxNode::Penalty { .. }
            | BoxNode::Insertion { .. }
            | BoxNode::Mark { .. }
            | BoxNode::DeferredOutput(_)
            | BoxNode::Special(_)
            | BoxNode::PdfGraphics { .. }
            | BoxNode::PdfSavePos { .. }
            | BoxNode::PdfObject { .. }
            | BoxNode::PdfLink { .. }
            | BoxNode::Language { .. } => {}
            BoxNode::Discretionary { .. } => {
                return Err(failure(
                    origin,
                    "discretionary nodes cannot be contributed to a vertical TeX page",
                ));
            }
            BoxNode::MathBoundary { .. } | BoxNode::Adjustment { .. } | BoxNode::Glyph(_) => {
                return Err(failure(
                    origin,
                    "glyph nodes cannot be contributed to a vertical TeX page",
                ));
            }
        }
        if self.so_far[7] > self.max_depth {
            let excess = self.so_far[7]
                .checked_sub(self.max_depth)
                .ok_or_else(|| failure(origin, "page depth arithmetic overflow"))?;
            self.so_far[1] = sum(self.so_far[1], excess, origin)?;
            self.so_far[7] = self.max_depth;
        }
        Ok(())
    }

    fn badness(&self, origin: Origin) -> Result<i64, BreakError> {
        let goal = self.so_far[0];
        let total = self.so_far[1];
        if total < goal {
            if self.so_far[3..=5].iter().any(|&amount| amount != 0) {
                Ok(0)
            } else {
                let amount = goal
                    .checked_sub(total)
                    .ok_or_else(|| failure(origin, "page badness arithmetic overflow"))?;
                Ok(tex_badness(amount, self.so_far[2]))
            }
        } else {
            let amount = total
                .checked_sub(goal)
                .ok_or_else(|| failure(origin, "page badness arithmetic overflow"))?;
            if amount > self.so_far[6] {
                Ok(AWFUL_BAD)
            } else {
                Ok(tex_badness(amount, self.so_far[6]))
            }
        }
    }

    fn fire(&mut self, mut current: BoxNode) -> Result<PageBreak, BreakError> {
        let origin = node_origin(&current);
        let best = self
            .best
            .ok_or_else(|| failure(origin, "page break has no selected candidate"))?;
        let mut page = std::mem::take(&mut self.page);
        let chosen = page.get_mut(best).unwrap_or(&mut current);
        let chosen_origin = node_origin(chosen);
        let output_penalty = if let BoxNode::Penalty { value, .. } = chosen {
            let penalty = *value;
            *value = INF_PENALTY;
            penalty
        } else {
            INF_PENALTY
        };
        // A single unvbox can queue many pages. Leave the unread suffix in place.
        self.reserve_remainder(page.len() - best + 1, chosen_origin)?;
        self.pending.push_front(current);
        for node in page.drain(best..).rev() {
            self.pending.push_front(node);
        }
        let result = PageBreak {
            page,
            goal: self.best_goal,
            max_depth: self.max_depth,
            output_penalty,
            origin: chosen_origin,
            insertions: self
                .insertions
                .values()
                .filter_map(|state| state.winning)
                .collect(),
        };
        // WEB start_new_page deliberately leaves the triggering totals for
        // inspection by an active output routine; depth and last-node data reset.
        self.contents = Contents::Empty;
        self.insertions.clear();
        self.insert_penalties = 0;
        self.max_depth = 0;
        self.so_far[7] = 0;
        self.best = None;
        self.least_cost = AWFUL_BAD;
        self.last_penalty = 0;
        self.last_kern = 0;
        self.last_skip = None;
        self.last_node_type = -1;
        Ok(result)
    }

    fn check_capacity(&self, added: usize, origin: Origin) -> Result<(), BreakError> {
        if self
            .page
            .len()
            .saturating_add(self.pending.len())
            .saturating_add(self.discards.len())
            .saturating_add(added)
            > MAX_PAGE_NODES
        {
            return Err(failure(
                origin,
                "current page node limit exceeded (131072 nodes)",
            ));
        }
        Ok(())
    }
}

/// e-TeX's external node numbers. Character nodes are zero; allocated nodes
/// expose TeX's internal type plus one. Unsupported node families have no IR
/// representation here and must be implemented before they can be queried.
/// Reference: e-TeX change file, scan_something_internal / last_node_type.
pub(super) fn node_type(node: &BoxNode) -> i64 {
    match node {
        BoxNode::Glyph(glyph) => {
            if glyph.ligature_components().is_some() {
                7
            } else {
                0
            }
        }
        BoxNode::Box { value, .. } => {
            if value.unresolved_alignment {
                14
            } else if value.kind == BoxKind::Horizontal {
                1
            } else {
                2
            }
        }
        BoxNode::Rule { .. } => 3,
        BoxNode::Insertion { .. } => 4,
        BoxNode::MathBoundary { .. } => 10,
        BoxNode::Discretionary { .. } => 8,
        BoxNode::Mark { .. } => 5,
        BoxNode::Adjustment { .. } => 6,
        BoxNode::DeferredOutput(_)
        | BoxNode::Special(_)
        | BoxNode::PdfGraphics { .. }
        | BoxNode::PdfSavePos { .. }
        | BoxNode::PdfObject { .. }
        | BoxNode::PdfLink { .. }
        | BoxNode::Language { .. }
        | BoxNode::Image { .. } => 9,
        BoxNode::Glue { .. } => 11,
        BoxNode::Kern { .. } => 12,
        BoxNode::Penalty { .. } => 13,
    }
}

fn precedes_break(node: &BoxNode) -> bool {
    matches!(
        node,
        BoxNode::Box { .. }
            | BoxNode::Rule { .. }
            | BoxNode::Insertion { .. }
            | BoxNode::Mark { .. }
            | BoxNode::DeferredOutput(_)
            | BoxNode::Special(_)
            | BoxNode::PdfGraphics { .. }
            | BoxNode::PdfSavePos { .. }
            | BoxNode::PdfObject { .. }
            | BoxNode::PdfLink { .. }
            | BoxNode::Language { .. }
            | BoxNode::Image { .. }
    )
}

fn node_origin(node: &BoxNode) -> Origin {
    match node {
        BoxNode::Glyph(glyph) => glyph.origin,
        BoxNode::Box { origin, .. }
        | BoxNode::Rule { origin, .. }
        | BoxNode::Glue { origin, .. }
        | BoxNode::Kern { origin, .. }
        | BoxNode::Penalty { origin, .. }
        | BoxNode::Mark { origin, .. }
        | BoxNode::Adjustment { origin, .. }
        | BoxNode::Insertion { origin, .. }
        | BoxNode::Discretionary { origin, .. }
        | BoxNode::Language { origin, .. }
        | BoxNode::Image { origin, .. }
        | BoxNode::PdfGraphics { origin, .. }
        | BoxNode::PdfSavePos { origin }
        | BoxNode::PdfObject { origin, .. }
        | BoxNode::PdfLink { origin, .. }
        | BoxNode::MathBoundary { origin, .. } => *origin,
        BoxNode::DeferredOutput(value) => value.origin(),
        BoxNode::Special(value) => value.origin,
    }
}

fn failure(origin: Origin, message: &'static str) -> BreakError {
    BreakError { origin, message }
}

fn sum(left: i64, right: i64, origin: Origin) -> Result<i64, BreakError> {
    left.checked_add(right)
        .ok_or_else(|| failure(origin, "page dimension arithmetic overflow"))
}

fn weighted(height: i64, factor: i64, origin: Origin) -> Result<i64, BreakError> {
    if factor == 1000 {
        return Ok(height);
    }
    // WEB deliberately divides before multiplying, with truncation toward zero.
    (height / 1000)
        .checked_mul(factor)
        .ok_or_else(|| failure(origin, "insertion scaling arithmetic overflow"))
}

fn tex_badness(amount: i64, available: i64) -> i64 {
    if amount == 0 {
        return 0;
    }
    if available <= 0 {
        return INF_BAD;
    }
    let ratio = if amount <= 7_230_584 {
        amount * 297 / available
    } else if available >= 1_663_497 {
        amount / (available / 297)
    } else {
        amount
    };
    if ratio > 1_290 {
        INF_BAD
    } else {
        (ratio * ratio * ratio + 131_072) / 262_144
    }
}

impl State {
    pub(super) fn checkpoint_ready(&self) -> bool {
        self.pending.is_empty()
            && self.discards.is_empty()
            && self.page.iter().all(|node| {
                matches!(
                    node,
                    BoxNode::DeferredOutput(_)
                        | BoxNode::Special(_)
                        | BoxNode::PdfGraphics { .. }
                        | BoxNode::PdfSavePos { .. }
                )
            })
            && self.insertions.is_empty()
            && self.insert_penalties == 0
            && self.insertion_work == 0
            && self.best.is_none()
            && self.last_kern == 0
            && self.last_skip.is_none()
    }
}

impl State {
    pub(super) fn write_checkpoint(&self, w: &mut super::format_io::Encoder) -> Result<(), String> {
        use super::{boxes::format, specials::SpecialText};
        w.u8(match self.contents {
            Contents::Empty => 0,
            Contents::InsertsOnly => 1,
            Contents::BoxThere => 2,
        })?;
        for value in self.so_far.into_iter().chain([
            self.max_depth,
            self.best_goal,
            self.least_cost,
            self.last_penalty,
            self.last_node_type,
        ]) {
            w.i64(value)?;
        }
        w.usize(self.page.len())?;
        for node in &self.page {
            match node {
                BoxNode::DeferredOutput(output) => {
                    w.u8(0)?;
                    format::encode_deferred(w, output)?;
                }
                BoxNode::Special(special) => {
                    let (tag, tokens) = match &special.text {
                        SpecialText::Expanded(tokens) => (1, tokens),
                        SpecialText::Shipout(tokens) => (2, tokens),
                    };
                    format::validate_tokens(tokens)?;
                    w.u8(tag)?;
                    w.tokens(tokens)?;
                    w.origin(special.origin)?;
                }
                BoxNode::PdfGraphics { operation, origin } => {
                    w.u8(3)?;
                    super::pdf_graphics::encode(w, operation)?;
                    w.origin(*origin)?;
                }
                BoxNode::PdfSavePos { origin } => {
                    w.u8(4)?;
                    w.origin(*origin)?;
                }
                _ => return Err("unsupported page contribution".into()),
            }
        }
        Ok(())
    }

    pub(super) fn read_checkpoint(
        &mut self,
        d: &mut super::format_io::Decoder<'_>,
    ) -> Result<(), String> {
        use super::{
            boxes::format,
            specials::{Special, SpecialText},
        };
        self.contents = match d.u8()? {
            0 => Contents::Empty,
            1 => Contents::InsertsOnly,
            2 => Contents::BoxThere,
            _ => return d.fail("unknown page state"),
        };
        for value in self.so_far.iter_mut().chain([
            &mut self.max_depth,
            &mut self.best_goal,
            &mut self.least_cost,
            &mut self.last_penalty,
            &mut self.last_node_type,
        ]) {
            *value = d.i64()?;
        }
        let count = d.count(MAX_PAGE_NODES, 6)?;
        self.page = d.vector(count)?;
        for _ in 0..count {
            self.page.push(match d.u8()? {
                0 => BoxNode::DeferredOutput(format::decode_deferred(d)?),
                tag @ 1..=2 => {
                    let tokens = d.tokens()?;
                    format::validate_tokens(&tokens)?;
                    BoxNode::Special(Special {
                        text: if tag == 1 {
                            SpecialText::Expanded(tokens)
                        } else {
                            SpecialText::Shipout(tokens)
                        },
                        origin: d.origin()?,
                    })
                }
                3 => BoxNode::PdfGraphics {
                    operation: super::pdf_graphics::decode(d)?,
                    origin: d.origin()?,
                },
                4 => BoxNode::PdfSavePos {
                    origin: d.origin()?,
                },
                _ => return d.fail("unknown page contribution"),
            });
        }
        Ok(())
    }
}
