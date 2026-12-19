use super::{
    AnnotationSpec, DestinationId, PdfLink, PdfLinkTarget, PdfOutlineTarget,
    PdfStructureDestinationTarget, ShippedPdfMark, StructureDestinationSpec, ThreadSpec,
};
use crate::Origin;
use crate::pdf_input::annotations::PdfAnnotation;
use crate::tex::boxes::TexBox;
use crate::{PdfThreadBead, PdfThreadKey};
use std::collections::{BTreeMap, HashSet};
use std::rc::Rc;

type Result<T> = std::result::Result<T, &'static str>;

/// pdfTeX's annotation matrix stack in shipout coordinates. Display y grows
/// downward, so the PDF matrix `[a b c d]` acts as `[a -c; -b d]` here.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::tex) struct Affine {
    linear: [f64; 4],
    translation: [f64; 2],
}

impl Affine {
    pub(in crate::tex) fn from_pdf_matrix([a, b, c, d]: [f64; 4], [x, y]: [i64; 2]) -> Self {
        let (x, y) = (x as f64, y as f64);
        Self {
            linear: [a, -c, -b, d],
            translation: [x * (1.0 - a) + c * y, y * (1.0 - d) + b * x],
        }
    }

    /// Apply the new local matrix at the current point, then the previous
    /// matrix, matching pdfTeX's `pdfsetmatrix` stack composition.
    pub(in crate::tex) fn then_local(self, local: Self) -> Self {
        let [o00, o01, o10, o11] = self.linear;
        let [l00, l01, l10, l11] = local.linear;
        let [otx, oty] = self.translation;
        let [ltx, lty] = local.translation;
        Self {
            linear: [
                o00 * l00 + o01 * l10,
                o00 * l01 + o01 * l11,
                o10 * l00 + o11 * l10,
                o10 * l01 + o11 * l11,
            ],
            translation: [o00 * ltx + o01 * lty + otx, o10 * ltx + o11 * lty + oty],
        }
    }

    fn apply(self, x: i64, y: i64, error: &'static str) -> Result<[i64; 2]> {
        let [a, b, c, d] = self.linear;
        let [tx, ty] = self.translation;
        let x = x as f64;
        let y = y as f64;
        Ok([
            rounded_sp(a * x + b * y + tx, error)?,
            rounded_sp(c * x + d * y + ty, error)?,
        ])
    }
}

const LINK_RECT_OVERFLOW: &str = "PDF link rectangle overflow";
const DEST_RECT_OVERFLOW: &str = "PDF destination rectangle overflow";
const ANNOTATION_RECT_OVERFLOW: &str = "PDF annotation rectangle overflow";
const THREAD_RECT_OVERFLOW: &str = "PDF thread rectangle overflow";
const MAX_PDF_PAGE_REFERENCES: usize = 10_000;

fn rounded_sp(value: f64, error: &'static str) -> Result<i64> {
    if !value.is_finite() {
        return Err(error);
    }
    let rounded = value.round();
    if rounded < i64::MIN as f64 || rounded > i64::MAX as f64 {
        return Err(error);
    }
    Ok(rounded as i64)
}

fn transform_rect(
    transform: Affine,
    [left, top, right, bottom]: [i64; 4],
    error: &'static str,
) -> Result<[i64; 4]> {
    let corners = [
        transform.apply(left, top, error)?,
        transform.apply(left, bottom, error)?,
        transform.apply(right, top, error)?,
        transform.apply(right, bottom, error)?,
    ];
    let mut rect = [corners[0][0], corners[0][1], corners[0][0], corners[0][1]];
    for [x, y] in corners.into_iter().skip(1) {
        rect[0] = rect[0].min(x);
        rect[1] = rect[1].min(y);
        rect[2] = rect[2].max(x);
        rect[3] = rect[3].max(y);
    }
    Ok(rect)
}

fn with_margin(
    [left, top, right, bottom]: [i64; 4],
    margin: i64,
    error: &'static str,
) -> Result<[i64; 4]> {
    Ok([
        left.checked_sub(margin).ok_or(error)?,
        top.checked_sub(margin).ok_or(error)?,
        right.checked_add(margin).ok_or(error)?,
        bottom.checked_add(margin).ok_or(error)?,
    ])
}

fn transform_destination(
    point: [i64; 2],
    view: super::PdfDestinationView,
    transform: Option<Affine>,
    margin: i64,
) -> Result<([i64; 2], super::PdfDestinationView)> {
    use super::PdfDestinationView as View;
    match view {
        View::FitR {
            width,
            height,
            depth,
        } => {
            if transform.is_none() && margin == 0 {
                return Ok((point, view));
            }
            let [x, y] = point;
            let raw = [
                x,
                y.checked_sub(height).ok_or(DEST_RECT_OVERFLOW)?,
                x.checked_add(width).ok_or(DEST_RECT_OVERFLOW)?,
                y.checked_add(depth).ok_or(DEST_RECT_OVERFLOW)?,
            ];
            let rect = match transform {
                Some(transform) => transform_rect(transform, raw, DEST_RECT_OVERFLOW)?,
                None => raw,
            };
            let [left, top, right, bottom] = with_margin(rect, margin, DEST_RECT_OVERFLOW)?;
            // FitR extents are relative to an anchor. Use the transformed
            // top-left so the writer reconstructs the axis-aligned rectangle.
            Ok((
                [left, top],
                View::FitR {
                    width: right.checked_sub(left).ok_or(DEST_RECT_OVERFLOW)?,
                    height: 0,
                    depth: bottom.checked_sub(top).ok_or(DEST_RECT_OVERFLOW)?,
                },
            ))
        }
        View::Xyz { .. } | View::FitH | View::FitBH | View::FitV | View::FitBV => {
            let Some(transform) = transform else {
                return Ok((point, view));
            };
            let [x, y] = point;
            let transformed = transform_rect(transform, [x, y, x, y], DEST_RECT_OVERFLOW)?;
            let [left, top, _, _] = with_margin(transformed, margin, DEST_RECT_OVERFLOW)?;
            Ok(([left, top], view))
        }
        View::Fit | View::FitB => Ok((point, view)),
    }
}

#[derive(Clone, Copy)]
pub(in crate::tex) struct ThreadAnchor {
    pub(in crate::tex) left: i64,
    pub(in crate::tex) current_v: i64,
    pub(in crate::tex) box_top: i64,
    pub(in crate::tex) box_right: i64,
    pub(in crate::tex) box_bottom: i64,
}

impl ThreadAnchor {
    fn rect(self, dimensions: [Option<i64>; 3]) -> Result<[i64; 4]> {
        let right = match dimensions[0] {
            Some(width) => self.left.checked_add(width),
            None => Some(self.box_right),
        }
        .ok_or(THREAD_RECT_OVERFLOW)?;
        let top = match dimensions[1] {
            Some(height) => self.current_v.checked_sub(height),
            None => Some(self.box_top),
        }
        .ok_or(THREAD_RECT_OVERFLOW)?;
        let bottom = match dimensions[2] {
            Some(depth) => self.current_v.checked_add(depth),
            None => Some(self.box_bottom),
        }
        .ok_or(THREAD_RECT_OVERFLOW)?;
        Ok([self.left, top, right, bottom])
    }
}

#[derive(Clone)]
struct LastThread {
    mark: usize,
}

#[derive(Clone)]
struct ThreadState {
    level: i64,
    dimensions: [Option<i64>; 3],
    key: Option<PdfThreadKey>,
    last: Option<LastThread>,
}

impl Default for ThreadState {
    fn default() -> Self {
        Self {
            level: 0,
            dimensions: [Some(0); 3],
            key: None,
            last: None,
        }
    }
}

impl ThreadState {
    fn checkpoint_ready(&self) -> bool {
        self.level == 0
            && self.dimensions == [Some(0); 3]
            && self.key.is_none()
            && self.last.is_none()
    }
}

#[derive(Clone, Default)]
pub(in crate::tex) struct State {
    active: Vec<Active>,
    suppress_running: bool,
    pub(in crate::tex) outlines: Vec<crate::PdfOutline>,
    destinations: HashSet<DestinationId>,
    structure_destinations: HashSet<DestinationId>,
    unresolved: BTreeMap<DestinationId, Origin>,
    unresolved_structures: BTreeMap<DestinationId, Origin>,
    referenced_pages: BTreeMap<u32, Origin>,
    budget: JobBudget,
    threads: ThreadState,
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
        self.charge(link.target.payload_len())?;
        if let Some(structure) = &link.structure {
            self.charge(structure.payload_len())?;
        }
        if let Some(entries) = &link.entries {
            self.charge(entries.encoded_size_bound())?;
        }
        for item in &link.additional_actions {
            self.charge(item.event.len() + item.action.payload_len() + 2)?;
        }
        if let Some(structure) = &link.action_structure {
            self.charge(structure.payload_len())?;
        }
        for step in &link.action_next {
            self.charge(step.payload_len())?;
        }
        self.annotations += 1;
        Ok(())
    }

    fn charge_annotation(&mut self, annotation: &PdfAnnotation) -> Result<()> {
        if self.annotations >= 65_535 {
            return Err("PDF job exceeds the 65535-link annotation limit");
        }
        self.charge(annotation.payload_len())?;
        self.annotations += 1;
        Ok(())
    }

    fn charge_thread(&mut self, bead: &crate::PdfThreadBead) -> Result<()> {
        self.charge(bead.payload_len())
    }
}

#[derive(Clone)]
struct Active {
    level: usize,
    dimensions: [Option<i64>; 3],
    link: Rc<PdfLink>,
    origin: Origin,
    segment: Option<usize>,
    raw_rect: Option<[i64; 4]>,
}

#[derive(Default)]
pub(in crate::tex) struct Page {
    pub(in crate::tex) marks: Vec<ShippedPdfMark>,
    margin: i64,
    dest_margin: i64,
    thread_margin: i64,
    links: usize,
}

impl Page {
    pub(in crate::tex) fn new(margin: i64, dest_margin: i64, thread_margin: i64) -> Self {
        Self {
            margin,
            dest_margin,
            thread_margin,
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
        transform: Option<Affine>,
    ) -> Result<()> {
        if self.links >= 8191 {
            return Err("PDF page exceeds the 8191-link annotation limit");
        }
        let [x, y] = point;
        let [width, height, depth] = active.dimensions;
        let right = match width {
            Some(w) => start.checked_add(w),
            None => x.checked_add(parent.width),
        }
        .ok_or("PDF link rectangle overflow")?;
        let top = y
            .checked_sub(height.unwrap_or(parent.height))
            .ok_or("PDF link rectangle overflow")?;
        let bottom = y
            .checked_add(depth.unwrap_or(parent.depth))
            .ok_or("PDF link rectangle overflow")?;
        let raw = [start, top, right, bottom];
        let transformed = match transform {
            Some(transform) => transform_rect(transform, raw, LINK_RECT_OVERFLOW)?,
            None => raw,
        };
        let rect_sp = with_margin(transformed, self.margin, LINK_RECT_OVERFLOW)?;
        budget.charge_link(&active.link)?;
        self.marks
            .try_reserve(1)
            .map_err(|_| "could not allocate shipped PDF link")?;
        active.segment = Some(self.marks.len());
        active.raw_rect = Some(raw);
        self.marks.push(ShippedPdfMark::Link {
            rect_sp,
            link: Rc::clone(&active.link),
            origin: active.origin,
        });
        self.links += 1;
        Ok(())
    }
}

fn shipped_thread_rect(
    margin: i64,
    raw_rect: [i64; 4],
    transform: Option<Affine>,
) -> Result<[i64; 4]> {
    let transformed = match transform {
        Some(transform) => transform_rect(transform, raw_rect, THREAD_RECT_OVERFLOW)?,
        None => raw_rect,
    };
    with_margin(transformed, margin, THREAD_RECT_OVERFLOW)
}

impl Page {
    fn update_thread_bottom(&mut self, index: usize, bottom: i64) -> Result<()> {
        let bottom = bottom
            .checked_add(self.thread_margin)
            .ok_or(THREAD_RECT_OVERFLOW)?;
        let Some(ShippedPdfMark::Thread { rect_sp, .. }) = self.marks.get_mut(index) else {
            return Err("PDF thread bead mark is missing");
        };
        rect_sp[3] = bottom;
        Ok(())
    }
}

impl State {
    pub(super) fn outline(&mut self, outline: crate::PdfOutline, origin: Origin) -> Result<()> {
        if self.outlines.len() >= 65535 {
            return Err("PDF outline count exceeds 65535");
        }
        let target = match &outline.target {
            PdfOutlineTarget::Named(name) => {
                self.budget.charge(outline.title.len() + name.len())?;
                Some(DestinationId::Named(Rc::clone(name)))
            }
            PdfOutlineTarget::Numeric(number) => {
                self.budget
                    .charge(outline.title.len() + format!("num{number}").len())?;
                Some(DestinationId::Numeric(*number))
            }
            PdfOutlineTarget::Page(destination) => {
                self.budget.charge(
                    outline.title.len()
                        + format!("page{}", destination.index).len()
                        + destination.view.encoded().len(),
                )?;
                self.reference_page(destination.index, origin)?;
                None
            }
            PdfOutlineTarget::GoToSourcePage { source, view } => {
                self.budget.charge(
                    outline.title.len() + format!("{source} 0 R").len() + view.encoded().len(),
                )?;
                None
            }
            PdfOutlineTarget::GoToDestinationObject(source) => {
                self.budget
                    .charge(outline.title.len() + format!("{source} 0 R").len())?;
                None
            }
            PdfOutlineTarget::Remote(remote) => {
                self.budget
                    .charge(outline.title.len() + remote.payload_len())?;
                None
            }
            PdfOutlineTarget::Uri(uri) => {
                self.budget
                    .charge(outline.title.len() + uri.payload_len())?;
                None
            }
            PdfOutlineTarget::Launch(launch) => {
                self.budget
                    .charge(outline.title.len() + launch.payload_len())?;
                None
            }
            PdfOutlineTarget::JavaScript(action) => {
                self.budget
                    .charge(outline.title.len() + action.payload_len())?;
                None
            }
            PdfOutlineTarget::SetOcgState(action) => {
                self.budget
                    .charge(outline.title.len() + action.payload_len())?;
                None
            }
            PdfOutlineTarget::ResetForm(action) => {
                self.budget
                    .charge(outline.title.len() + action.payload_len())?;
                None
            }
            PdfOutlineTarget::SubmitForm(action) => {
                self.budget
                    .charge(outline.title.len() + action.payload_len())?;
                None
            }
            PdfOutlineTarget::Thread(action) => {
                self.budget
                    .charge(outline.title.len() + action.payload_len())?;
                None
            }
            PdfOutlineTarget::Viewer(action) => {
                self.budget
                    .charge(outline.title.len() + action.name().len())?;
                None
            }
        };
        if let Some(structure) = &outline.structure {
            self.budget.charge(structure.payload_len())?;
            self.reference_structure(structure.clone(), origin)?;
        }
        if let Some(structure) = &outline.action_structure {
            self.budget.charge(structure.payload_len())?;
        }
        if let Some(element) = &outline.structure_element {
            match element {
                crate::PdfOutlineStructureElement::Reference(source) => {
                    self.budget.charge(format!("{source} 0 R").len())?;
                }
                crate::PdfOutlineStructureElement::Direct(entries) => {
                    self.budget.charge(entries.encoded_size_bound())?;
                }
            }
        }
        for step in &outline.action_next {
            self.budget.charge(step.payload_len())?;
        }
        if let Some(target) = target {
            self.reference(target, origin)?;
        }
        self.outlines.push(outline);
        Ok(())
    }

    pub(in crate::tex) fn annotation(
        &mut self,
        page: &mut Page,
        spec: &AnnotationSpec,
        raw_rect: [i64; 4],
        origin: Origin,
        transform: Option<Affine>,
    ) -> Result<()> {
        if page.links >= 8191 {
            return Err("PDF page exceeds the 8191-link annotation limit");
        }
        let rect_sp = match transform {
            Some(transform) => transform_rect(transform, raw_rect, ANNOTATION_RECT_OVERFLOW)?,
            None => raw_rect,
        };
        self.budget.charge_annotation(&spec.annotation)?;
        page.marks
            .try_reserve(1)
            .map_err(|_| "could not allocate shipped PDF annotation")?;
        page.marks.push(ShippedPdfMark::Annotation {
            rect_sp,
            annotation: std::rc::Rc::clone(&spec.annotation),
            origin,
        });
        page.links += 1;
        Ok(())
    }

    fn append_thread_mark(
        &mut self,
        page: &mut Page,
        spec: &ThreadSpec,
        raw_rect: [i64; 4],
        origin: Origin,
        transform: Option<Affine>,
    ) -> Result<usize> {
        let rect_sp = shipped_thread_rect(page.thread_margin, raw_rect, transform)?;
        self.budget.charge_thread(&spec.bead)?;
        page.marks
            .try_reserve(1)
            .map_err(|_| "could not allocate shipped PDF thread bead")?;
        let index = page.marks.len();
        page.marks.push(ShippedPdfMark::Thread {
            rect_sp,
            bead: Rc::clone(&spec.bead),
            origin,
        });
        Ok(index)
    }

    pub(in crate::tex) fn plain_thread(
        &mut self,
        page: &mut Page,
        spec: &ThreadSpec,
        anchor: ThreadAnchor,
        origin: Origin,
        transform: Option<Affine>,
    ) -> Result<()> {
        let raw_rect = anchor.rect(spec.dimensions)?;
        let mark = self.append_thread_mark(page, spec, raw_rect, origin, transform)?;
        self.threads.last = Some(LastThread { mark });
        Ok(())
    }

    pub(in crate::tex) fn start_thread(
        &mut self,
        page: &mut Page,
        spec: &ThreadSpec,
        anchor: ThreadAnchor,
        origin: Origin,
        transform: Option<Affine>,
        depth: usize,
    ) -> Result<()> {
        let raw_rect = anchor.rect(spec.dimensions)?;
        let mark = self.append_thread_mark(page, spec, raw_rect, origin, transform)?;
        self.threads.level = depth as i64;
        self.threads.dimensions = spec.dimensions;
        self.threads.key = Some(spec.bead.key.clone());
        self.threads.last = Some(LastThread { mark });
        Ok(())
    }

    pub(in crate::tex) fn enter_vertical_box(
        &mut self,
        page: &mut Page,
        depth: usize,
        anchor: ThreadAnchor,
        origin: Origin,
        transform: Option<Affine>,
    ) -> Result<()> {
        if self.threads.last.is_none()
            || self.threads.dimensions[2].is_some()
            || self.threads.level != depth as i64
        {
            return Ok(());
        }
        let Some(key) = self.threads.key.clone() else {
            return Ok(());
        };
        let dimensions = self.threads.dimensions;
        let raw_rect = anchor.rect(dimensions)?;
        let spec = ThreadSpec {
            dimensions,
            bead: Rc::new(PdfThreadBead {
                key,
                attributes: None,
            }),
        };
        let mark = self.append_thread_mark(page, &spec, raw_rect, origin, transform)?;
        self.threads.last = Some(LastThread { mark });
        Ok(())
    }

    pub(in crate::tex) fn end_thread(
        &mut self,
        page: &mut Page,
        depth: usize,
        bottom: i64,
    ) -> Result<()> {
        if self.threads.level != depth as i64 {
            return Err("\\pdfendthread ended up in different nesting level than \\pdfstartthread");
        }
        if self.threads.dimensions[2].is_none()
            && let Some(last) = &self.threads.last
        {
            page.update_thread_bottom(last.mark, bottom)?;
        }
        self.threads.last = None;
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

    fn reference_structure(&mut self, target: DestinationId, origin: Origin) -> Result<()> {
        if !self.structure_destinations.contains(&target) {
            self.unresolved_structures.entry(target).or_insert(origin);
            if self.structure_destinations.len() + self.unresolved_structures.len() > 4095 {
                return Err("PDF structure destinations exceed the 4095-name limit");
            }
        }
        Ok(())
    }

    fn reference_page(&mut self, page: u32, origin: Origin) -> Result<()> {
        if !self.referenced_pages.contains_key(&page)
            && self.referenced_pages.len() >= MAX_PDF_PAGE_REFERENCES
        {
            return Err("PDF page destinations exceed the 10000-page reference limit");
        }
        self.referenced_pages.entry(page).or_insert(origin);
        Ok(())
    }

    pub(in crate::tex) fn reference_numeric(&mut self, number: u32, origin: Origin) -> Result<()> {
        self.reference(DestinationId::Numeric(number), origin)
    }

    pub(in crate::tex) fn take_unresolved(&mut self) -> BTreeMap<DestinationId, Origin> {
        std::mem::take(&mut self.unresolved)
    }

    pub(in crate::tex) fn take_unresolved_structures(&mut self) -> BTreeMap<DestinationId, Origin> {
        std::mem::take(&mut self.unresolved_structures)
    }

    pub(in crate::tex) fn take_missing_pages(
        &mut self,
        shipped_pages: usize,
    ) -> BTreeMap<u32, Origin> {
        std::mem::take(&mut self.referenced_pages)
            .into_iter()
            .filter(|&(page, _)| page as usize >= shipped_pages)
            .collect()
    }

    pub(in crate::tex) fn unfinished(&self) -> Option<Origin> {
        self.active.last().map(|active| active.origin)
    }

    pub(in crate::tex) fn begin_page(&mut self) {
        for active in &mut self.active {
            active.segment = None;
        }
        self.threads.last = None;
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
        transform: Option<Affine>,
    ) -> Result<()> {
        if self.suppress_running {
            return Ok(());
        }
        for active in &mut self.active {
            if active.level == level {
                page.append_segment(&mut self.budget, active, parent, point, point[0], transform)?;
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
        transform: Option<Affine>,
    ) -> Result<()> {
        if self.active.len() == 10 {
            return Err("PDF link stack size exceeded (10)");
        }
        if let Some(structure) = &spec.link.structure {
            self.reference_structure(structure.clone(), origin)?;
        }
        match &spec.link.target {
            PdfLinkTarget::NoAction => {}
            PdfLinkTarget::GoTo(name) => {
                self.reference(DestinationId::Named(Rc::clone(name)), origin)?
            }
            PdfLinkTarget::GoToNumber(number) => {
                self.reference(DestinationId::Numeric(*number), origin)?
            }
            PdfLinkTarget::GoToPage(destination) => {
                self.reference_page(destination.index, origin)?
            }
            PdfLinkTarget::GoToSourcePage { .. }
            | PdfLinkTarget::GoToDestinationObject(_)
            | PdfLinkTarget::GoToRemote(_)
            | PdfLinkTarget::ActionObject(_)
            | PdfLinkTarget::Uri(_)
            | PdfLinkTarget::Launch(_)
            | PdfLinkTarget::JavaScript(_)
            | PdfLinkTarget::SetOcgState(_)
            | PdfLinkTarget::ResetForm(_)
            | PdfLinkTarget::SubmitForm(_)
            | PdfLinkTarget::Thread(_)
            | PdfLinkTarget::Viewer(_) => {}
        }
        let (parent, point, level) = line;
        let mut active = Active {
            level,
            dimensions: spec.dimensions,
            link: Rc::clone(&spec.link),
            origin,
            segment: None,
            raw_rect: None,
        };
        page.append_segment(&mut self.budget, &mut active, parent, point, x, transform)?;
        self.active.push(active);
        Ok(())
    }

    pub(in crate::tex) fn end(
        &mut self,
        page: &mut Page,
        level: usize,
        x: i64,
        transform: Option<Affine>,
    ) -> Result<()> {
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
            let ShippedPdfMark::Link { rect_sp, .. } = &mut page.marks[index] else {
                unreachable!()
            };
            if let Some(transform) = transform {
                let [left, top, _, bottom] =
                    active.raw_rect.ok_or("PDF link rectangle overflow")?;
                let raw_right = x
                    .checked_add(page.margin)
                    .ok_or("PDF link rectangle overflow")?;
                let transformed = transform_rect(
                    transform,
                    [left, top, raw_right, bottom],
                    LINK_RECT_OVERFLOW,
                )?;
                *rect_sp = with_margin(transformed, page.margin, LINK_RECT_OVERFLOW)?;
            } else {
                rect_sp[2] = x
                    .checked_add(page.margin)
                    .ok_or("PDF link rectangle overflow")?;
            }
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
        transform: Option<Affine>,
    ) -> Result<bool> {
        if self.destinations.contains(&target) {
            return Ok(false);
        }
        let (point_sp, view) = transform_destination(point_sp, view, transform, page.dest_margin)?;
        self.destinations.insert(target.clone());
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

    pub(in crate::tex) fn structure_destination(
        &mut self,
        page: &mut Page,
        spec: &StructureDestinationSpec,
        point_sp: [i64; 2],
        view: super::PdfDestinationView,
        origin: Origin,
        transform: Option<Affine>,
    ) -> Result<bool> {
        if self.structure_destinations.contains(&spec.target) {
            return Ok(false);
        }
        let (point_sp, view) = transform_destination(point_sp, view, transform, page.dest_margin)?;
        self.structure_destinations.insert(spec.target.clone());
        self.unresolved_structures.remove(&spec.target);
        if self.structure_destinations.len() + self.unresolved_structures.len() > 4095 {
            return Err("PDF structure destinations exceed the 4095-name limit");
        }
        self.budget.charge(spec.target.payload_len())?;
        page.marks.push(ShippedPdfMark::StructureDestination {
            key: spec.target.clone(),
            target: PdfStructureDestinationTarget::Object(spec.object),
            point_sp,
            view,
            origin,
        });
        Ok(true)
    }
}

impl State {
    pub(in crate::tex) fn checkpoint_ready(&self) -> bool {
        self.active.is_empty()
            && !self.suppress_running
            && self.outlines.is_empty()
            && self.destinations.is_empty()
            && self.structure_destinations.is_empty()
            && self.unresolved.is_empty()
            && self.unresolved_structures.is_empty()
            && self.referenced_pages.is_empty()
            && self.budget.payload_bytes == 0
            && self.budget.annotations == 0
            && self.threads.checkpoint_ready()
    }
}
