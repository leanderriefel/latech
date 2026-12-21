//! Explicit native dvips procedure transport. Resources are capabilities supplied
//! by the host; PostScript programs have no filesystem or process access.
use crate::pdfmark::{oc::OcProperty, structure::ObjectName};
use crate::{
    MAX_PAGE_POINTS, SourcePaintGlyph, SourcePaintImage, SourcePaintPage, SourcePaintRule,
    SourcePdfOptions, SourceSpecial, SourceSpecialHandler,
    pdfmark::{McidKind, PageContentCoverage, SourcePdfMarks, structure::AttachmentInputs},
    postscript::{Draw, Vm},
};
use latech_core::{Origin, ShippedPage};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::rc::Rc;

mod color;
mod eps;
use color::{Colors, Program};
use eps::Inclusion;

const SP_TO_BP: f64 = 7200. / (7227. * 65536.);
/// Maximum encoded size of a dvips PostScript resource.
pub const MAX_DVIPS_RESOURCE_BYTES: usize = 4 * 1024 * 1024;

/// Resolve explicitly authorized PostScript resources. Implementations should
/// bound reads before allocating; the backend accepts at most 4 MiB per resource
/// and 16 MiB per document across all resources and inline prologs. Names are
/// case-sensitive and are cached exactly as requested.
pub trait SourceBackendResources {
    fn header(&mut self, name: &str) -> Result<Vec<u8>, String>;

    fn eps(&mut self, _name: &str) -> Result<Vec<u8>, String> {
        Err("no explicit named EPS resource capability".into())
    }

    /// Resolve a managed output from the completed TeX job's write journal.
    /// Return None when the name should use ordinary explicit EPS lookup.
    fn generated_postscript(
        &mut self,
        _name: &str,
        _origin: Origin,
    ) -> Result<Option<Rc<str>>, String> {
        Ok(None)
    }
}

impl<F: FnMut(&str) -> Result<Vec<u8>, String>> SourceBackendResources for F {
    fn header(&mut self, name: &str) -> Result<Vec<u8>, String> {
        self(name)
    }
}

/// Executes actual `tex.pro` and discovered header programs before painting.
/// Actual `@start`, `bop`, `a`, `p`, `v` and `eop` procedures run in a bounded
/// VM; their native glyph, path, clipping, color and image-mask output becomes
/// PDF graphics. Font programs/encodings remain explicit host capabilities.
/// Inline `!` prologs may define procedures that emit supported pdfmarks.
/// The mark profile covers web and named links, destinations, flat bookmarks,
/// standard document info, document opening views and page-local marked content
/// (BMC, BDC with an MCID or OC property, and EMC).
/// Unknown executed operations, general font creation, IO and unsupported image
/// forms fail. Procedures may contain unresolved names until they execute.
/// This deliberately does not claim general dvips or PostScript compatibility.
pub struct DvipsBackend<R> {
    resources: R,
    attachment_inputs: AttachmentInputs,
    vm: Vm,
    loaded: BTreeSet<String>,
    included_files: BTreeMap<String, PostScriptFile>,
    prologs: Vec<(Origin, Vec<u8>)>,
    resource_bytes: usize,
    failure_origin: Option<Origin>,
    special_origin: Option<Origin>,
    ready: bool,
    options: SourcePdfOptions,
    page: Option<SourcePaintPage>,
    marked_content: MarkedContentPage,
    property_names: BTreeMap<ObjectName, String>,
    property_counter: u32,
    page_properties: BTreeMap<String, OcProperty>,
    colors: Colors,
}

enum PostScriptFile {
    Eps(Vec<u8>),
    Generated(Rc<str>),
}

#[derive(Default)]
struct MarkedContentPage {
    openings: Vec<ContentScope>,
    coverage: PageContentCoverage,
}

#[derive(Clone, Copy, Default)]
struct ContentScope {
    origin: Option<Origin>,
    owner: Option<McidKind>,
    inside_competing_owner: bool,
}

impl MarkedContentPage {
    fn scope(&self) -> ContentScope {
        self.openings.last().copied().unwrap_or_default()
    }

    fn begin(
        &mut self,
        tag: &str,
        mcid: Option<u32>,
        origin: Option<Origin>,
    ) -> Result<(), String> {
        use McidKind::{Artifact, Content};
        let parent = self.scope();
        let declared = if tag == "Artifact" {
            Some(Artifact)
        } else {
            mcid.map(|_| Content)
        };
        let owner = if parent.owner == Some(Artifact) {
            parent.owner
        } else {
            declared.or(parent.owner)
        };
        if let (Some(mcid), Some(kind)) = (mcid, owner)
            && self.coverage.mcids.insert(mcid, kind).is_some()
        {
            return Err(format!("duplicate pdfmark /MCID {mcid} on this page"));
        }
        self.openings.push(ContentScope {
            origin,
            owner,
            inside_competing_owner: parent.inside_competing_owner
                || (parent.owner == Some(Content) && declared.is_some()),
        });
        Ok(())
    }

    fn paint(&mut self, glyph: bool) {
        let scope = self.scope();
        self.coverage.unowned_paint |= scope.owner.is_none();
        self.coverage.ambiguous_text |= glyph && scope.owner != Some(McidKind::Artifact);
        self.coverage.overlapping_paint |= scope.inside_competing_owner;
    }
}

impl<R: SourceBackendResources> DvipsBackend<R> {
    pub fn new(resources: R) -> Self {
        Self::with_attachment_inputs(resources, AttachmentInputs::default())
    }

    pub(crate) fn with_attachment_inputs(
        resources: R,
        attachment_inputs: AttachmentInputs,
    ) -> Self {
        Self {
            resources,
            attachment_inputs,
            vm: Vm::new(),
            loaded: BTreeSet::new(),
            included_files: BTreeMap::new(),
            prologs: Vec::new(),
            resource_bytes: 0,
            failure_origin: None,
            special_origin: None,
            ready: false,
            options: SourcePdfOptions::default(),
            page: None,
            marked_content: MarkedContentPage::default(),
            property_names: BTreeMap::new(),
            property_counter: 0,
            page_properties: BTreeMap::new(),
            colors: Colors::new(),
        }
    }

    /// Origin of the special active when preflight/render failed. Bootstrap
    /// failures have no special origin and are reported as backend setup errors.
    pub fn failure_origin(&self) -> Option<Origin> {
        self.failure_origin
    }

    fn load(&mut self, header: Header<'_>) -> Result<(), String> {
        if self.loaded.contains(header.name) {
            return Ok(());
        }
        if self.loaded.len() == 64 {
            return Err("dvips backend exceeds 64 distinct header resources".into());
        }
        let bytes = self
            .resources
            .header(header.name)
            .map_err(|e| format!("PostScript header {:?}: {e}", header.name))?;
        self.charge_resource("header", header.name, bytes.len())?;
        for (label, code) in [
            ("pre", header.pre),
            ("resource", bytes.as_slice()),
            ("post", header.post),
        ] {
            self.vm
                .run(code)
                .map_err(|e| format!("PostScript header {:?} ({label}): {e}", header.name))?;
        }
        self.loaded.insert(header.name.to_owned());
        Ok(())
    }

    fn load_inclusion(&mut self, inclusion: &Inclusion<'_>, origin: Origin) -> Result<(), String> {
        let name = inclusion.name;
        if !self.included_files.contains_key(name) {
            if self.included_files.len() == 64 {
                return Err("dvips backend exceeds 64 distinct PSfile resources".into());
            }
            let generated = self
                .resources
                .generated_postscript(name, origin)
                .map_err(|error| format!("generated PostScript {name:?}: {error}"))?;
            let file = if let Some(source) = generated {
                self.charge_resource("generated file", name, source.len())?;
                PostScriptFile::Generated(source)
            } else {
                let bytes = self
                    .resources
                    .eps(name)
                    .map_err(|error| format!("PostScript EPS {name:?}: {error}"))?;
                self.charge_resource("EPS", name, bytes.len())?;
                eps::validate(&bytes)
                    .map_err(|error| format!("PostScript EPS {name:?}: {error}"))?;
                PostScriptFile::Eps(bytes)
            };
            self.included_files.insert(name.to_owned(), file);
        }
        if matches!(self.included_files[name], PostScriptFile::Generated(_))
            && inclusion.has_parameters()
        {
            return Err(format!(
                "generated PostScript {name:?} requires PSfile without placement parameters"
            ));
        }
        Ok(())
    }

    fn charge_resource(&mut self, kind: &str, name: &str, bytes: usize) -> Result<(), String> {
        if bytes > MAX_DVIPS_RESOURCE_BYTES {
            return Err(format!("PostScript {kind} {name:?} exceeds 4 MiB"));
        }
        if bytes > (16 * 1024 * 1024usize).saturating_sub(self.resource_bytes) {
            return Err("PostScript resources exceed 16 MiB aggregate resource budget".into());
        }
        self.resource_bytes += bytes;
        Ok(())
    }

    fn emit(&mut self, glyph: Option<&[u8]>, content: &mut Vec<u8>) -> Result<(), String> {
        let page = self.page.ok_or("dvips output has no active native page")?;
        for (submission, draw) in self.vm.draws() {
            if submission != page.page_index {
                return Err("PostScript paints outside the active native page after showpage; cross-page paint transport is not implemented".into());
            }
            match draw {
                Draw::BeginMarkedContent {
                    tag,
                    mcid,
                    property,
                } => {
                    self.marked_content.begin(&tag, mcid, self.failure_origin)?;
                    let tag = crate::pdf_name(&tag);
                    if let Some(property) = property {
                        let resource = match &property {
                            OcProperty::Named(name) => match self.property_names.get(name) {
                                Some(existing) => existing.clone(),
                                None => {
                                    self.property_counter = self
                                        .property_counter
                                        .checked_add(1)
                                        .ok_or("PostScript /OC property resource overflow")?;
                                    let resource = format!("oc{}", self.property_counter);
                                    self.property_names.insert(name.clone(), resource.clone());
                                    resource
                                }
                            },
                            OcProperty::Inline(_) => {
                                self.property_counter = self
                                    .property_counter
                                    .checked_add(1)
                                    .ok_or("PostScript /OC property resource overflow")?;
                                format!("oc{}", self.property_counter)
                            }
                        };
                        self.page_properties.insert(resource.clone(), property);
                        writeln!(content, "/{tag} /{resource} BDC").unwrap();
                    } else if let Some(mcid) = mcid {
                        writeln!(content, "/{tag} << /MCID {mcid} >> BDC").unwrap();
                    } else {
                        writeln!(content, "/{tag} BMC").unwrap();
                    }
                }
                Draw::EndMarkedContent => {
                    self.marked_content
                        .openings
                        .pop()
                        .ok_or("/EMC pdfmark without an open marked-content sequence")?;
                    content.extend_from_slice(b"EMC\n");
                }
                Draw::Graphics(bytes) => {
                    self.marked_content.paint(false);
                    content.extend_from_slice(&bytes);
                }
                Draw::Glyph { prefix, matrix } => {
                    self.marked_content.paint(true);
                    let glyph = glyph.ok_or(
                        "PostScript emitted a glyph outside its explicit native font capability",
                    )?;
                    content.extend_from_slice(&prefix);
                    for value in matrix {
                        write!(content, "{value:.10} ").unwrap();
                    }
                    content.extend_from_slice(b"cm\n");
                    content.extend_from_slice(glyph);
                    content.extend_from_slice(b"Q\n");
                }
            }
        }
        Ok(())
    }

    fn position(&self, x_bp: f64, y_bp: f64) -> Result<[f64; 2], String> {
        let page = self.page.ok_or("dvips backend has no active page")?;
        // tex.pro rounds the driver's physical one-inch translation to the
        // device grid. Source geometry already includes that integer-SP origin;
        // subtract it once before transporting the DVI-relative coordinates.
        let driver_origin = (72. / SP_TO_BP).round() * SP_TO_BP;
        Ok([
            (x_bp - driver_origin) / SP_TO_BP,
            (page.height_bp - driver_origin - y_bp) / SP_TO_BP,
        ])
    }

    fn color(
        &mut self,
        program: &Program,
        background: bool,
        content: &mut Vec<u8>,
    ) -> Result<(), String> {
        if background {
            self.vm.run(b"gsave")?;
        }
        self.vm.run(&program.code)?;
        if background {
            self.vm.run(b"clippath fill grestore")?;
        }
        if self
            .page
            .is_none_or(|page| self.vm.showpages() != page.page_index)
        {
            return Err("PostScript color program emitted an unexpected page".into());
        }
        self.emit(None, content)
    }
}

impl<R: SourceBackendResources> SourceSpecialHandler for DvipsBackend<R> {
    fn resolve_document_paper(
        &mut self,
        pages: &[ShippedPage],
        mut options: SourcePdfOptions,
    ) -> Result<SourcePdfOptions, String> {
        let configured = (options.page_width_sp.is_some() || options.page_height_sp.is_some())
            .then(|| options.configured_size_sp());
        self.failure_origin = None;
        if let Some(page) = pages
            .iter()
            .find(|page| page.magnification() != latech_core::Magnification::NORMAL)
        {
            self.failure_origin = Some(page.origin);
            return Err(format!(
                "dvips source PDF does not support \\mag={}",
                page.magnification().per_thousand()
            ));
        }
        for special in pages.iter().flat_map(ShippedPage::specials) {
            let Some(size) = paper_size(&special.payload) else {
                continue;
            };
            self.failure_origin = Some(special.origin);
            let [width, height] = size?;
            if let Some(size) = configured {
                if size != [width, height] {
                    return Err(format!(
                        "dvips papersize declaration requires matching --paper-sp {width} {height}"
                    ));
                }
            } else {
                options.page_width_sp = Some(width);
                options.page_height_sp = Some(height);
            }
        }
        self.failure_origin = None;
        Ok(options)
    }

    fn use_pdf_page_dimensions(&self) -> bool {
        false
    }
    fn configure_document(&mut self, options: SourcePdfOptions) -> Result<(), String> {
        self.options = options;
        Ok(())
    }
    fn begin_document(&mut self) -> Result<(), String> {
        self.vm = Vm::new();
        self.vm.enable_pdf_marks(self.attachment_inputs.clone());
        self.vm.native_device(SP_TO_BP);
        let [width, height] = self.options.configured_size_sp();
        self.vm.native_page(width as f64, height as f64)?;
        self.loaded.clear();
        self.included_files.clear();
        self.prologs.clear();
        self.resource_bytes = 0;
        self.property_names.clear();
        self.property_counter = 0;
        self.page_properties.clear();
        self.failure_origin = None;
        self.special_origin = None;
        self.ready = false;
        self.page = None;
        self.colors = Colors::new();
        self.load(Header {
            name: "tex.pro",
            pre: &[],
            post: &[],
        })?;
        self.vm
            .protect_bootstrap()
            .map_err(|e| format!("PostScript bootstrap tex.pro: {e}"))
    }

    fn preflight(&mut self, special: SourceSpecial<'_>) -> Result<(), String> {
        self.failure_origin = Some(special.origin);
        self.colors.visit(special.page_index)?;
        if is_blank_special(special.payload) {
            self.failure_origin = None;
            return Ok(());
        }
        if let Some(header) = parse_header(special.payload)? {
            self.load(header)?;
        } else if !self.colors.preflight(special.payload, special.origin)?
            && paper_arguments(special.payload).is_none()
        {
            if let Some(code) = inline_prolog(special.payload) {
                self.charge_resource(
                    "inline prolog",
                    "!",
                    code.len() + std::mem::size_of::<(Origin, Vec<u8>)>(),
                )?;
                self.prologs.push((special.origin, code.to_vec()));
            } else if let PageSpecial::File(inclusion) = parse_page_special(special.payload)? {
                self.load_inclusion(&inclusion, special.origin)?;
            }
            self.special_origin.get_or_insert(special.origin);
        }
        // A prolog may change dictionary context across its own pre/file/post,
        // but not across independently loaded headers in this bounded profile.
        self.vm.validate_native_paint()?;
        self.failure_origin = None;
        Ok(())
    }

    fn preflight_pdf_graphics(&mut self, origin: Origin) -> Result<(), String> {
        self.failure_origin = Some(origin);
        Err("pdfTeX graphics transforms are unavailable with the dvips backend".into())
    }

    fn end_preflight(&mut self) -> Result<(), String> {
        self.colors.finish()?;
        if let Some(origin) = self.special_origin {
            // dvips appends special.pro after prescanning explicit headers.
            // The host must authorize this actual program just like tex.pro.
            self.failure_origin = Some(origin);
            self.load(Header {
                name: "special.pro",
                pre: &[],
                post: &[],
            })?;
            self.failure_origin = None;
        }
        if let Some(origin) = self.colors.origin {
            // Like dvips's post-prescan header list, color.pro follows both
            // explicit resources and special.pro, with exact-name dedup.
            self.failure_origin = Some(origin);
            self.load(Header {
                name: "color.pro",
                pre: &[],
                post: &[],
            })?;
            self.failure_origin = None;
        }
        let prologs = std::mem::take(&mut self.prologs);
        if let Some((origin, _)) = prologs.first() {
            self.failure_origin = Some(*origin);
            self.vm.run(b"TeXDict begin @defspecial")?;
            for (origin, code) in prologs {
                self.failure_origin = Some(origin);
                self.vm.run(&code)?;
            }
            self.vm.run(b"@fedspecial end")?;
            self.vm.validate_native_paint()?;
            self.failure_origin = None;
        }
        self.vm.validate_native_paint()?;
        let [width, height] = self.options.configured_size_sp();
        self.vm.run(
            format!(
                "TeXDict begin {width} {height} 1000 {:.12} {:.12} (latech) @start end",
                72. / SP_TO_BP,
                72. / SP_TO_BP
            )
            .as_bytes(),
        )?;
        self.vm.validate_native_paint()?;
        if self.vm.showpages() != 0 {
            return Err(
                "PostScript resource/setup emitted a page before native page transport".into(),
            );
        }
        self.ready = true;
        Ok(())
    }

    fn begin_page(&mut self, page: SourcePaintPage, content: &mut Vec<u8>) -> Result<(), String> {
        if !self.ready || self.page.is_some() {
            return Err("dvips page lifecycle is out of order".into());
        }
        self.page = Some(page);
        self.marked_content = MarkedContentPage::default();
        self.page_properties.clear();
        self.vm.set_pdf_mark_page(Some(page.page_index));
        self.vm.run(
            format!(
                "TeXDict begin {} {} bop",
                page.page_index + 1,
                page.page_index
            )
            .as_bytes(),
        )?;
        if self.vm.showpages() != page.page_index {
            return Err("PostScript bop emitted an unexpected page".into());
        }
        self.emit(None, content)?;
        let colors = self.colors.begin_page(page.page_index)?;
        if let Some(background) = colors.background {
            self.failure_origin = background.origin;
            self.color(&background, true, content)?;
        }
        if let Some(top) = colors.foreground {
            self.failure_origin = top.origin;
            self.color(&top, false, content)?;
        }
        self.failure_origin = None;
        Ok(())
    }

    fn paint_glyph(
        &mut self,
        glyph: SourcePaintGlyph<'_>,
        content: &mut Vec<u8>,
    ) -> Result<(), String> {
        self.failure_origin = Some(glyph.origin);
        let slot = u8::try_from(glyph.character as u32)
            .map_err(|_| "dvips native font transport requires an 8-bit source slot")?;
        let [x, y] = self.position(glyph.x_bp, glyph.y_bp)?;
        self.vm.native_glyph(
            slot,
            x,
            y,
            [glyph.advance_bp / SP_TO_BP, -glyph.advance_y_bp / SP_TO_BP],
            [glyph.x_bp, glyph.y_bp],
        )?;
        self.emit(Some(glyph.pdf), content)?;
        self.failure_origin = None;
        Ok(())
    }

    fn paint_rule(
        &mut self,
        rule: SourcePaintRule<'_>,
        content: &mut Vec<u8>,
    ) -> Result<(), String> {
        self.failure_origin = Some(rule.origin);
        let [x, y] = self.position(rule.x_bp, rule.y_bp)?;
        self.vm.call(
            "v",
            &[x, y, rule.width_bp / SP_TO_BP, rule.height_bp / SP_TO_BP],
        )?;
        self.emit(None, content)?;
        self.failure_origin = None;
        Ok(())
    }

    fn paint_image(&mut self, image: SourcePaintImage<'_>, _: &mut Vec<u8>) -> Result<(), String> {
        self.failure_origin = Some(image.origin);
        Err("pdfTeX raster images require the native PDF backend".into())
    }

    fn end_page(&mut self, page: SourcePaintPage, content: &mut Vec<u8>) -> Result<(), String> {
        self.vm.call("eop", &[])?;
        self.vm.run(b"end")?;
        self.vm.validate_native_paint()?;
        self.vm.graphics_balanced()?;
        if self.vm.showpages() != page.page_index + 1 {
            return Err("PostScript eop must emit exactly one page".into());
        }
        self.emit(None, content)?;
        if let Some(scope) = self.marked_content.openings.last() {
            self.failure_origin = scope.origin;
            return Err("unclosed pdfmark marked-content sequence at end of page".into());
        }
        self.vm.set_pdf_mark_page(None);
        self.page = None;
        Ok(())
    }

    fn end_document(&mut self) -> Result<(), String> {
        let page_count = self.vm.showpages();
        self.vm.run(b"userdict /end-hook known { end-hook } if")?;
        self.vm.validate_native_paint()?;
        self.vm.graphics_balanced()?;
        if self.vm.showpages() != page_count {
            return Err("PostScript end-hook emits an extra native page".into());
        }
        if self.vm.draws().next().is_some() {
            return Err("PostScript end-hook paints after the last native page".into());
        }
        Ok(())
    }

    fn take_pdf_marks(&mut self) -> SourcePdfMarks {
        let mut marks = self.vm.take_pdf_marks();
        marks.coverage = std::mem::take(&mut self.marked_content.coverage);
        marks.document_uuid = self.vm.take_document_uuid();
        marks.properties = std::mem::take(&mut self.page_properties);
        marks
    }

    fn render(&mut self, special: SourceSpecial<'_>, content: &mut Vec<u8>) -> Result<(), String> {
        self.failure_origin = Some(special.origin);
        if !self.ready || self.page.is_none_or(|p| p.page_index != special.page_index) {
            return Err("dvips special has no matching active page".into());
        }
        if is_blank_special(special.payload) {
            self.failure_origin = None;
            return Ok(());
        }
        if let Some(header) = parse_header(special.payload)? {
            if !self.loaded.contains(header.name) {
                return Err("dvips header was not executed by document preflight".into());
            }
            // Header resources already executed in the prolog, before all
            // pages, including pages preceding their source special.
        } else if let Some(program) = self.colors.render(special.payload, special.origin)? {
            if let Some(program) = program {
                self.color(&program, false, content)?;
            }
        } else if paper_arguments(special.payload).is_none()
            && inline_prolog(special.payload).is_none()
        {
            let [x, y] = self.position(special.x_bp, special.y_bp)?;
            self.vm.call("a", &[x, y])?;
            match parse_page_special(special.payload)? {
                PageSpecial::Raw(code) => {
                    self.vm.run(code)?;
                    // Raw ps: invalidates dvips's positioning cache. Its next
                    // hvpos emits an absolute position through actual a.
                    self.vm.call("a", &[x, y])?;
                }
                PageSpecial::Restored(code) => {
                    restored_special(&mut self.vm, |vm| vm.run(code))?;
                }
                PageSpecial::File(inclusion) => {
                    let file = self
                        .included_files
                        .get(inclusion.name)
                        .ok_or("dvips PSfile resource was not loaded by document preflight")?;
                    match file {
                        PostScriptFile::Eps(source) => {
                            inclusion
                                .render_eps(&mut self.vm, source)
                                .map_err(|error| {
                                    format!("PostScript EPS {:?}: {error}", inclusion.name)
                                })?;
                        }
                        PostScriptFile::Generated(source) => {
                            restored_special(&mut self.vm, |vm| {
                                vm.run_generated_file(source.as_bytes())
                            })
                            .map_err(|error| {
                                format!("generated PostScript {:?}: {error}", inclusion.name)
                            })?;
                        }
                    }
                }
            }
            if self.vm.showpages() != special.page_index {
                return Err("PostScript page special emitted an unexpected page".into());
            }
            self.emit(None, content)?;
        }
        self.failure_origin = None;
        Ok(())
    }
}

struct Header<'a> {
    name: &'a str,
    pre: &'a [u8],
    post: &'a [u8],
}

enum PageSpecial<'a> {
    Raw(&'a [u8]),
    Restored(&'a [u8]),
    File(Inclusion<'a>),
}

fn restored_special(
    vm: &mut Vm,
    program: impl FnOnce(&mut Vm) -> Result<(), String>,
) -> Result<(), String> {
    vm.call("@beginspecial", &[])?;
    vm.call("@setspecial", &[])?;
    program(vm)?;
    vm.call("@endspecial", &[])
}

fn is_blank_special(payload: &[u8]) -> bool {
    payload.iter().all(|&byte| byte <= b' ')
}

fn inline_prolog(payload: &[u8]) -> Option<&[u8]> {
    trim(payload).strip_prefix(b"!")
}

fn parse_page_special(payload: &[u8]) -> Result<PageSpecial<'_>, String> {
    let payload = trim(payload);
    if let Some(code) = payload.strip_prefix(b"\"") {
        return Ok(PageSpecial::Restored(code));
    }
    if let Some(code) = payload.strip_prefix(b"ps:") {
        if code.starts_with(b":") {
            return Err("dvips ps:: positioning variants are not implemented".into());
        }
        let code = trim(code);
        if code.strip_prefix(b"plotfile").is_some_and(|tail| {
            tail.is_empty() || tail.first().is_some_and(u8::is_ascii_whitespace)
        }) {
            return Err("dvips ps: plotfile requires unsupported external file access".into());
        }
        return Ok(PageSpecial::Raw(code));
    }
    if let Some(inclusion) = Inclusion::parse(payload)? {
        return Ok(PageSpecial::File(inclusion));
    }
    Err("unsupported dvips special: expected header, color/background, papersize, PSfile, ! prolog, ps: program or quote program".into())
}

pub(crate) fn paper_arguments(payload: &[u8]) -> Option<&[u8]> {
    let rest = payload.trim_ascii_start().strip_prefix(b"papersize")?;
    rest.first()
        .is_none_or(|b| *b == b'=' || b.is_ascii_whitespace())
        .then_some(rest)
}

pub(crate) fn paper_size(payload: &[u8]) -> Option<Result<[i64; 2], String>> {
    let arguments = paper_arguments(payload)?;
    Some(validate_special_bytes(payload).and_then(|()| parse_paper(arguments)))
}

fn parse_paper(arguments: &[u8]) -> Result<[i64; 2], String> {
    let rest = arguments.trim_ascii_start();
    let rest = rest.strip_prefix(b"=").unwrap_or(rest);
    let text = std::str::from_utf8(rest).map_err(|_| "dvips papersize must be ASCII")?;
    let (width, height) = text
        .split_once(',')
        .ok_or("dvips papersize requires width,height with explicit units")?;
    Ok([paper_dimension(width)?, paper_dimension(height)?])
}

fn paper_dimension(text: &str) -> Result<i64, String> {
    let text = text.trim();
    if text.len() > 64 || !text.is_ascii() {
        return Err("dvips paper dimension exceeds bounded ASCII syntax".into());
    }
    let split = text
        .find(|c: char| c.is_ascii_alphabetic())
        .ok_or("dvips paper dimension requires explicit units")?;
    let scale = match &text[split..] {
        "cm" => 1_864_680,
        "pt" => 65_536,
        "pc" => 786_432,
        "mm" => 186_468,
        "sp" => 1,
        "bp" => 65_782,
        "dd" => 70_124,
        "cc" => 841_489,
        "in" => 4_736_286,
        _ => return Err("unsupported dvips paper dimension units".into()),
    };
    let number = text[..split].trim();
    let (whole, fraction) = number.split_once('.').unwrap_or((number, ""));
    if (whole.is_empty() && fraction.is_empty())
        || !whole.bytes().all(|c| c.is_ascii_digit())
        || !fraction.bytes().all(|c| c.is_ascii_digit())
    {
        return Err("dvips paper dimension must be a positive decimal".into());
    }
    let whole = if whole.is_empty() {
        0
    } else {
        whole
            .parse::<i64>()
            .map_err(|_| "dvips paper dimension overflow")?
    };
    if whole > 100_000_000 {
        return Err("dvips paper dimension overflow".into());
    }
    // Match dvips papersiz.c's integer unit scales and four digits plus a
    // half-digit of fractional precision, rather than parsing these as TeX
    // dimensions with different unit rounding.
    let (mut num, mut den) = (0, 1);
    for c in fraction.bytes().take(5) {
        if den <= 1000 {
            den *= 10;
            num = num * 10 + i64::from(c - b'0');
        } else {
            den *= 2;
            num = num * 2 + i64::from((c - b'0') / 5);
        }
    }
    let value = whole * scale + num * (scale / den) + ((scale % den) * num * 2 + den) / (2 * den);
    if !(1..=0x40000000).contains(&value) {
        return Err("dvips paper dimension exceeds positive 30-bit bound".into());
    }
    if value as f64 * SP_TO_BP > f64::from(MAX_PAGE_POINTS) {
        return Err(format!(
            "dvips paper dimension exceeds {MAX_PAGE_POINTS} big points"
        ));
    }
    Ok(value)
}

fn trim(mut s: &[u8]) -> &[u8] {
    while s.first().is_some_and(|b| b.is_ascii_whitespace()) {
        s = &s[1..];
    }
    while s.last().is_some_and(|b| b.is_ascii_whitespace()) {
        s = &s[..s.len() - 1];
    }
    s
}

fn braced<'a>(s: &mut &'a [u8]) -> Result<&'a [u8], String> {
    *s = trim(s);
    if s.first() != Some(&b'{') {
        return Err("dvips extended header arguments require braces".into());
    }
    let mut depth = 0usize;
    for (index, byte) in s.iter().enumerate() {
        match byte {
            b'{' => {
                depth += 1;
                if depth > 128 {
                    return Err("dvips header argument nesting exceeds 128".into());
                }
            }
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    let result = &s[1..index];
                    *s = &s[index + 1..];
                    return Ok(result);
                }
            }
            _ => {}
        }
    }
    Err("unclosed dvips header argument".into())
}

fn validate_special_bytes(payload: &[u8]) -> Result<(), String> {
    if payload.len() > 1024 * 1024 {
        return Err("dvips special exceeds 1 MiB".into());
    }
    if payload.contains(&0) {
        return Err(
            "dvips specials containing NUL require unsupported C-string truncation semantics"
                .into(),
        );
    }
    Ok(())
}

fn parse_header(payload: &[u8]) -> Result<Option<Header<'_>>, String> {
    validate_special_bytes(payload)?;
    let payload = trim(payload);
    let Some(mut rest) = payload.strip_prefix(b"header") else {
        return Ok(None);
    };
    if !rest
        .first()
        .is_some_and(|b| b.is_ascii_whitespace() || *b == b'=')
    {
        return Ok(None);
    }
    rest = trim(rest);
    rest = trim(rest.strip_prefix(b"=").unwrap_or(rest));
    let mut pre = &[][..];
    let mut post = &[][..];
    let name = if rest.starts_with(b"{") {
        let name = trim(braced(&mut rest)?);
        for (label, target) in [
            (b"pre".as_slice(), &mut pre),
            (b"post".as_slice(), &mut post),
        ] {
            rest = trim(rest);
            if let Some(tail) = rest.strip_prefix(label) {
                rest = trim(tail);
                rest = trim(rest.strip_prefix(b"=").unwrap_or(rest));
                *target = braced(&mut rest)?;
            }
        }
        if !trim(rest).is_empty() {
            return Err("unsupported trailing dvips header arguments".into());
        }
        name
    } else {
        rest
    };
    let name = name
        .strip_prefix(b"(")
        .and_then(|s| s.strip_suffix(b")"))
        .unwrap_or(name);
    let name = std::str::from_utf8(trim(name)).map_err(|_| "dvips header name must be UTF-8")?;
    if name.is_empty() || name.len() > 1024 || name.bytes().any(|b| b.is_ascii_control()) {
        return Err("dvips header name must contain 1..1024 non-control bytes".into());
    }
    Ok(Some(Header { name, pre, post }))
}
