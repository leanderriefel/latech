use super::{DestinationId, PdfLink, PdfLinkTarget, ShippedPdfMark};
use crate::Origin;
use crate::tex::boxes::TexBox;
use std::collections::{BTreeMap, HashSet};
use std::rc::Rc;

type Result<T> = std::result::Result<T, &'static str>;

#[derive(Clone, Default)]
pub(in crate::tex) struct State {
    active: Vec<Active>,
    suppress_running: bool,
    pub(in crate::tex) outlines: Vec<crate::PdfOutline>,
    destinations: HashSet<DestinationId>,
    unresolved: BTreeMap<DestinationId, Origin>,
    budget: JobBudget,
}

#[derive(Clone, Default)]
struct JobBudget {
    payload_bytes: usize,
    annotations: usize,
}

impl JobBudget {
    fn charge(&mut self, amount: usize) -> Result<()> {
        if amount > 16 * 1024 * 1024 - self.payload_bytes {
            return Err("PDF link targets exceed the 16 MiB job limit");
        }
        self.payload_bytes += amount;
        Ok(())
    }

    fn charge_link(&mut self, link: &PdfLink) -> Result<()> {
        // Like outlines, rectangles live until PDF finalization. Even a one-byte
        // target costs a shipped mark and a separate PDF writer entry per copy.
        if self.annotations >= 65_535 {
            return Err("PDF job exceeds the 65535-link annotation limit");
        }
        self.charge(match &link.target {
            PdfLinkTarget::GoTo(name) | PdfLinkTarget::Uri(name) => name.len(),
            PdfLinkTarget::GoToNumber(number) => format!("num{number}").len(),
            PdfLinkTarget::Viewer(action) => action.name().len(),
        })?;
        self.annotations += 1;
        Ok(())
    }
}

#[derive(Clone)]
struct Active {
    level: usize,
    dimensions: [Option<i64>; 3],
    link: Rc<PdfLink>,
    origin: Origin,
    segment: Option<usize>,
}

#[derive(Default)]
pub(in crate::tex) struct Page {
    pub(in crate::tex) marks: Vec<ShippedPdfMark>,
    pub(in crate::tex) transformed: bool,
    margin: i64,
    links: usize,
}

impl Page {
    pub(in crate::tex) fn new(margin: i64) -> Self {
        Self {
            margin,
            ..Self::default()
        }
    }

    fn append_segment(
        &mut self,
        budget: &mut JobBudget,
        active: &mut Active,
        parent: &TexBox,
        point: [i64; 2],
        start: i64,
    ) -> Result<()> {
        if self.transformed {
            return Err("PDF links inside a transformed graphics state are unsupported");
        }
        if self.links >= 8191 {
            return Err("PDF page exceeds the 8191-link annotation limit");
        }
        let [x, y] = point;
        let [width, height, depth] = active.dimensions;
        let right = match width {
            Some(w) => start.checked_add(w),
            None => x.checked_add(parent.width),
        };
        let rect_sp = [
            start.checked_sub(self.margin),
            y.checked_sub(height.unwrap_or(parent.height))
                .and_then(|v| v.checked_sub(self.margin)),
            right.and_then(|v| v.checked_add(self.margin)),
            y.checked_add(depth.unwrap_or(parent.depth))
                .and_then(|v| v.checked_add(self.margin)),
        ];
        let [Some(left), Some(top), Some(right), Some(bottom)] = rect_sp else {
            return Err("PDF link rectangle overflow");
        };
        budget.charge_link(&active.link)?;
        self.marks
            .try_reserve(1)
            .map_err(|_| "could not allocate shipped PDF link")?;
        active.segment = Some(self.marks.len());
        self.marks.push(ShippedPdfMark::Link {
            rect_sp: [left, top, right, bottom],
            link: Rc::clone(&active.link),
            origin: active.origin,
        });
        self.links += 1;
        Ok(())
    }
}

impl State {
    pub(super) fn outline(&mut self, outline: crate::PdfOutline, origin: Origin) -> Result<()> {
        if self.outlines.len() >= 65535 {
            return Err("PDF outline count exceeds 65535");
        }
        self.budget
            .charge(outline.title.len() + outline.target.len())?;
        let target = match outline.target_number {
            Some(number) => DestinationId::Numeric(number),
            None => DestinationId::Named(Rc::clone(&outline.target)),
        };
        self.reference(target, origin)?;
        self.outlines.push(outline);
        Ok(())
    }

    fn reference(&mut self, target: DestinationId, origin: Origin) -> Result<()> {
        if !self.destinations.contains(&target) {
            self.unresolved.entry(target).or_insert(origin);
            if self.destinations.len() + self.unresolved.len() > 4095 {
                return Err("PDF destinations exceed the 4095-name limit");
            }
        }
        Ok(())
    }

    pub(in crate::tex) fn reference_numeric(&mut self, number: u32, origin: Origin) -> Result<()> {
        self.reference(DestinationId::Numeric(number), origin)
    }

    pub(in crate::tex) fn take_unresolved(&mut self) -> BTreeMap<DestinationId, Origin> {
        std::mem::take(&mut self.unresolved)
    }

    pub(in crate::tex) fn unfinished(&self) -> Option<Origin> {
        self.active.last().map(|active| active.origin)
    }

    pub(in crate::tex) fn begin_page(&mut self) {
        for active in &mut self.active {
            active.segment = None;
        }
    }

    pub(in crate::tex) fn set_running(&mut self, enabled: bool) {
        self.suppress_running = !enabled;
    }

    pub(in crate::tex) fn begin_line(
        &mut self,
        page: &mut Page,
        level: usize,
        parent: &TexBox,
        point: [i64; 2],
    ) -> Result<()> {
        if self.suppress_running {
            return Ok(());
        }
        for active in &mut self.active {
            if active.level == level {
                page.append_segment(&mut self.budget, active, parent, point, point[0])?;
            }
        }
        Ok(())
    }

    pub(in crate::tex) fn start(
        &mut self,
        page: &mut Page,
        line: (&TexBox, [i64; 2], usize),
        x: i64,
        spec: &super::LinkSpec,
        origin: Origin,
    ) -> Result<()> {
        if self.active.len() == 10 {
            return Err("PDF link stack size exceeded (10)");
        }
        match &spec.link.target {
            PdfLinkTarget::GoTo(name) => {
                self.reference(DestinationId::Named(Rc::clone(name)), origin)?
            }
            PdfLinkTarget::GoToNumber(number) => {
                self.reference(DestinationId::Numeric(*number), origin)?
            }
            PdfLinkTarget::Uri(_) | PdfLinkTarget::Viewer(_) => {}
        }
        let (parent, point, level) = line;
        let mut active = Active {
            level,
            dimensions: spec.dimensions,
            link: Rc::clone(&spec.link),
            origin,
            segment: None,
        };
        page.append_segment(&mut self.budget, &mut active, parent, point, x)?;
        self.active.push(active);
        Ok(())
    }

    pub(in crate::tex) fn end(&mut self, page: &mut Page, level: usize, x: i64) -> Result<()> {
        let active = self
            .active
            .pop()
            .ok_or("\\pdfendlink without \\pdfstartlink")?;
        if active.level != level {
            return Err("\\pdfendlink at a different box nesting level than \\pdfstartlink");
        }
        // If every continuation on this page was suppressed, there is no
        // rectangle to close. A previous page's rectangles are already final.
        if active.dimensions[0].is_none()
            && let Some(index) = active.segment
        {
            if page.transformed {
                return Err("PDF links inside a transformed graphics state are unsupported");
            }
            let ShippedPdfMark::Link { rect_sp, .. } = &mut page.marks[index] else {
                unreachable!()
            };
            rect_sp[2] = x
                .checked_add(page.margin)
                .ok_or("PDF link rectangle overflow")?;
        }
        Ok(())
    }

    pub(in crate::tex) fn destination(
        &mut self,
        page: &mut Page,
        target: DestinationId,
        point_sp: [i64; 2],
        view: super::PdfDestinationView,
        origin: Origin,
    ) -> Result<bool> {
        if page.transformed {
            return Err("PDF destinations inside a transformed graphics state are unsupported");
        }
        if !self.destinations.insert(target.clone()) {
            return Ok(false);
        }
        self.unresolved.remove(&target);
        if self.destinations.len() + self.unresolved.len() > 4095 {
            return Err("PDF destinations exceed the 4095-name limit");
        }
        self.budget.charge(target.payload_len())?;
        let mark = match target {
            DestinationId::Named(name) => ShippedPdfMark::Destination {
                name,
                point_sp,
                view,
                origin,
            },
            DestinationId::Numeric(number) => ShippedPdfMark::NumericDestination {
                number,
                point_sp,
                view,
                origin,
            },
        };
        page.marks.push(mark);
        Ok(true)
    }
}

impl State {
    pub(in crate::tex) fn checkpoint_ready(&self) -> bool {
        self.active.is_empty()
            && !self.suppress_running
            && self.outlines.is_empty()
            && self.destinations.is_empty()
            && self.unresolved.is_empty()
            && self.budget.payload_bytes == 0
            && self.budget.annotations == 0
    }
}
