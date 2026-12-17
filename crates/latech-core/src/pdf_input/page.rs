use super::syntax::{Dictionary, SourceRef, Value};
use super::xref::{Blob, Objects, object_error};
use super::{Budget, PdfResult};
use crate::PdfVersion;
use std::collections::HashSet;
use std::rc::Rc;

const MAX_TREE_DEPTH: usize = 64;
const MAX_PAGES: usize = 65_536;
const MAX_JOINED_CONTENT: usize = 16 * 1024 * 1024;
const SP_PER_BP: f64 = 65_781.76;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) enum PageBox {
    Media,
    #[default]
    Crop,
    Bleed,
    Trim,
    Art,
}

impl PageBox {
    pub(crate) const OPTIONS: [(Self, &str); 5] = [
        (Self::Media, "mediabox"),
        (Self::Crop, "cropbox"),
        (Self::Bleed, "bleedbox"),
        (Self::Trim, "trimbox"),
        (Self::Art, "artbox"),
    ];
}

#[derive(Clone, Copy)]
enum Turn {
    None,
    Clockwise,
    Half,
    Counterclockwise,
}

impl Turn {
    fn parse(value: &Value) -> PdfResult<Self> {
        match value.integer().map(|value| value.rem_euclid(360)) {
            Some(0) => Ok(Self::None),
            Some(90) => Ok(Self::Clockwise),
            Some(180) => Ok(Self::Half),
            Some(270) => Ok(Self::Counterclockwise),
            _ => Err("PDF page /Rotate must be an integer multiple of 90".into()),
        }
    }

    fn matrix(self, [x0, y0, x1, y1]: [f64; 4]) -> Option<[f64; 6]> {
        match self {
            Self::None => None,
            Self::Clockwise => Some([0.0, -1.0, 1.0, 0.0, x0 - y0, y0 + x1]),
            Self::Half => Some([-1.0, 0.0, 0.0, -1.0, x0 + x1, y0 + y1]),
            Self::Counterclockwise => Some([0.0, 1.0, -1.0, 0.0, x0 + y1, y0 - x0]),
        }
    }
}

#[derive(Clone, Copy)]
struct Rect([f64; 4]);

impl Rect {
    fn parse(value: &Value, objects: &mut Objects, budget: &mut Budget) -> PdfResult<Self> {
        let Value::Array(values) = value else {
            return Err("PDF page box must be an array".into());
        };
        let mut coordinates = [0.0; 4];
        if values.len() != coordinates.len() {
            return Err("PDF page box requires four coordinates".into());
        }
        for (coordinate, value) in coordinates.iter_mut().zip(values.iter()) {
            *coordinate = objects
                .resolve(value, budget)?
                .numeric()
                .filter(|value| value.is_finite())
                .ok_or("PDF page box requires finite numeric coordinates")?;
        }
        let [x0, y0, x1, y1] = coordinates;
        Ok(Self([x0.min(x1), y0.min(y1), x0.max(x1), y0.max(y1)]))
    }

    fn intersect(self, Self([x0, y0, x1, y1]): Self) -> Self {
        let [a, b, c, d] = self.0;
        Self([a.max(x0), b.max(y0), c.min(x1), d.min(y1)])
    }
}

#[derive(Debug)]
pub struct PageGeometry {
    bounds: [f64; 4],
    matrix: Option<[f64; 6]>,
    extent_bp: [f64; 2],
    natural_sp: [i64; 2],
}

impl PageGeometry {
    fn new(bounds: Rect, rotation: Turn) -> PdfResult<Self> {
        let [x0, y0, x1, y1] = bounds.0;
        let mut extent_bp = [x1 - x0, y1 - y0];
        if matches!(rotation, Turn::Clockwise | Turn::Counterclockwise) {
            extent_bp.swap(0, 1);
        }
        // pdfTeX stores the original extent as a float before converting to sp.
        let rounded = extent_bp.map(|extent| (f64::from(extent as f32) * SP_PER_BP).round());
        if rounded
            .iter()
            .any(|&extent| !(1.0..=f64::from(i32::MAX)).contains(&extent))
        {
            return Err("PDF page box is empty or outside TeX's dimension range".into());
        }
        Ok(Self {
            bounds: bounds.0,
            matrix: rotation.matrix(bounds.0),
            extent_bp,
            natural_sp: rounded.map(|extent| extent as i64),
        })
    }

    pub fn natural_sp(&self) -> [i64; 2] {
        self.natural_sp
    }

    pub fn placement(&self, [x, y]: [f64; 2], [width, height]: [f64; 2]) -> [f64; 6] {
        let [natural_width, natural_height] = self.extent_bp;
        let [x0, y0, _, _] = self.bounds;
        let sx = width / natural_width;
        let sy = height / natural_height;
        [sx, 0.0, 0.0, sy, x - sx * x0, y - sy * y0]
    }

    pub(super) fn form_entries(&self) -> impl Iterator<Item = (&'static [u8], Value)> {
        std::iter::once((b"BBox".as_slice(), numbers(self.bounds))).chain(
            self.matrix
                .map(|matrix| (b"Matrix".as_slice(), numbers(matrix))),
        )
    }
}

fn numbers<const N: usize>(values: [f64; N]) -> Value {
    Value::Array(
        values
            .map(|value| {
                if value == 0.0 {
                    Value::Integer(0)
                } else {
                    Value::Real(Rc::from(value.to_string().into_bytes()))
                }
            })
            .into(),
    )
}

#[derive(Clone)]
pub(super) struct PageRecord {
    pub reference: SourceRef,
    dictionary: Dictionary<SourceRef>,
    boxes: [Rect; 5],
    rotate: Turn,
    resources: Option<Rc<ResourceInheritance>>,
}

impl PageRecord {
    pub fn geometry(
        &self,
        selection: PageBox,
        objects: &mut Objects,
        budget: &mut Budget,
    ) -> PdfResult<PageGeometry> {
        if let Some(unit) = self.dictionary.get(b"UserUnit")
            && let Some(unit) = objects.resolve(unit, budget)?.optional()
            && unit.numeric() != Some(1.0)
        {
            return Err("non-default PDF page /UserUnit is unsupported".into());
        }
        PageGeometry::new(self.boxes[selection as usize], self.rotate)
    }

    pub fn resources(&self, objects: &mut Objects, budget: &mut Budget) -> PdfResult<Value> {
        let mut inheritance = self.resources.as_deref();
        while let Some(node) = inheritance {
            let resource = objects.resolve(&node.value, budget)?;
            match resource {
                Value::Null => inheritance = node.parent.as_deref(),
                Value::Dict(_) => return Ok(node.value.clone()),
                _ => return Err("PDF page /Resources must be a dictionary".into()),
            }
        }
        Ok(Value::Dict(Dictionary::from_ordered(Vec::new())))
    }

    pub fn group(
        &self,
        resources: &Value,
        objects: &mut Objects,
        budget: &mut Budget,
    ) -> PdfResult<Option<SourceGroup>> {
        let Some(group) = self.dictionary.get(b"Group") else {
            return Ok(None);
        };
        let group_dict = objects.resolve(group, budget)?;
        let Some(group_dict) = group_dict.optional() else {
            return Ok(None);
        };
        let dictionary = group_dict
            .dictionary()
            .ok_or("PDF page /Group must be a dictionary")?;
        if !dictionary.is_name(b"S", b"Transparency") {
            return Err("unsupported PDF page group; expected /S /Transparency".into());
        }
        for (name, value) in dictionary.entries() {
            match name.as_ref() {
                b"I" | b"K"
                    if matches!(
                        objects.resolve(value, budget)?,
                        Value::Null | Value::Bool(_)
                    ) => {}
                b"S" | b"CS" => {}
                b"Type" if dictionary.is_name(b"Type", b"Group") => {}
                _ => {
                    return Err(format!(
                        "unsupported PDF transparency group entry /{}",
                        String::from_utf8_lossy(name)
                    ));
                }
            }
        }
        if let Some(color_space) = dictionary.get(b"CS")
            && let Some(resolved) = group_color_space(color_space, resources, objects, budget)?
        {
            let mut entries = dictionary.entries().to_vec();
            let index = entries
                .binary_search_by(|(name, _)| name.as_ref().cmp(b"CS"))
                .expect("group color space entry");
            entries[index].1 = resolved;
            return Ok(Some(SourceGroup::Direct(Dictionary::from_ordered(entries))));
        }
        Ok(Some(match group {
            Value::Ref(reference) => SourceGroup::Reference(*reference),
            _ => SourceGroup::Direct(dictionary.clone()),
        }))
    }

    pub fn content(&self, objects: &mut Objects, budget: &mut Budget) -> PdfResult<PageContent> {
        let Some(value) = self.dictionary.get(b"Contents").and_then(Value::optional) else {
            return Ok(PageContent::empty());
        };
        let target = match value {
            Value::Ref(reference) => objects.target(*reference, budget)?,
            _ => None,
        };
        let candidates = if let Some((reference, object)) = &target {
            if object.stream.is_some() {
                return PageContent::single(*reference, object, objects, budget);
            }
            &object.value
        } else if matches!(value, Value::Ref(_)) {
            return Ok(PageContent::empty());
        } else {
            value
        };

        if matches!(candidates, Value::Null) {
            return Ok(PageContent::empty());
        }
        let Value::Array(candidates) = candidates else {
            return Err("PDF page /Contents must be a local stream or an array of streams".into());
        };
        let mut joined = Vec::new();
        for (index, candidate) in candidates.iter().enumerate() {
            let Value::Ref(reference) = candidate else {
                return Err("PDF page /Contents array needs indirect stream references".into());
            };
            let (reference, object) = objects
                .target(*reference, budget)?
                .ok_or_else(|| object_error(*reference, "missing PDF page content stream"))?;
            if candidates.len() == 1 {
                return PageContent::single(reference, &object, objects, budget);
            }
            let decoded = objects
                .decode_content(reference, &object, budget)
                .map_err(|error| object_error(reference, error))?;
            let extra = decoded.bytes().len() + usize::from(index != 0);
            if extra > MAX_JOINED_CONTENT - joined.len() {
                return Err("joined PDF page content exceeds 16 MiB".into());
            }
            budget.retain(extra)?;
            joined
                .try_reserve(extra)
                .map_err(|_| "could not allocate joined PDF contents")?;
            if index != 0 {
                joined.push(b'\n');
            }
            joined.extend_from_slice(decoded.bytes());
        }
        Ok(PageContent {
            bytes: Blob::from_bytes(joined),
            filter: None,
            parameters: None,
        })
    }
}

pub(super) enum SourceGroup {
    Reference(SourceRef),
    Direct(Dictionary<SourceRef>),
}

fn group_color_space(
    value: &Value,
    resources: &Value,
    objects: &mut Objects,
    budget: &mut Budget,
) -> PdfResult<Option<Value>> {
    let mut definition = value.clone();
    let mut aliases = Vec::new();
    loop {
        match objects.resolve(&definition, budget)? {
            Value::Null if aliases.is_empty() => return Ok(None),
            Value::Name(name)
                if matches!(name.as_ref(), b"DeviceGray" | b"DeviceRGB" | b"DeviceCMYK") =>
            {
                break;
            }
            Value::Name(name) => {
                if aliases.len() == MAX_TREE_DEPTH || aliases.contains(&name) {
                    return Err("cyclic or over-deep PDF group color space alias".into());
                }
                let dictionary = objects.resolve(resources, budget)?;
                let color_spaces = dictionary
                    .dictionary()
                    .and_then(|dictionary| dictionary.get(b"ColorSpace"))
                    .ok_or("PDF group names a color space absent from page /Resources")?;
                let color_spaces = objects.resolve(color_spaces, budget)?;
                definition = color_spaces
                    .dictionary()
                    .and_then(|dictionary| dictionary.get(&name))
                    .cloned()
                    .ok_or_else(|| {
                        format!(
                            "PDF group color space /{} is undefined",
                            String::from_utf8_lossy(&name)
                        )
                    })?;
                aliases.push(name);
            }
            Value::Array(values)
                if matches!(
                    values.first(),
                    Some(Value::Name(name)) if matches!(name.as_ref(), b"CalGray" | b"CalRGB" | b"ICCBased")
                ) =>
            {
                break;
            }
            _ => return Err("unsupported PDF transparency group blending color space".into()),
        }
    }
    Ok((!aliases.is_empty()).then_some(definition))
}

pub(super) struct PageContent {
    pub bytes: Blob,
    pub filter: Option<Value>,
    pub parameters: Option<Value>,
}

impl PageContent {
    fn empty() -> Self {
        Self {
            bytes: Blob::from_bytes(Vec::new()),
            filter: None,
            parameters: None,
        }
    }

    fn single(
        reference: SourceRef,
        object: &super::xref::Object,
        objects: &mut Objects,
        budget: &mut Budget,
    ) -> PdfResult<Self> {
        let bytes = object
            .stream
            .as_ref()
            .ok_or_else(|| object_error(reference, "expected PDF page content stream"))?;
        let dictionary = object.dictionary()?;
        let filters = objects
            .stream_filters(dictionary, budget)
            .map_err(|error| object_error(reference, error))?;
        if !filters.is_empty()
            && filters
                .iter()
                .all(|filter| matches!(filter, super::filters::Filter::Flate(_)))
        {
            objects
                .validate_content(reference, object, &filters, budget)
                .map_err(|error| object_error(reference, error))?;
        }
        Ok(Self {
            bytes: bytes.clone(),
            filter: dictionary.get(b"Filter").and_then(Value::optional).cloned(),
            parameters: dictionary
                .get(b"DecodeParms")
                .and_then(Value::optional)
                .cloned(),
        })
    }
}

#[derive(Clone, Default)]
struct Inherited {
    media: Option<Rect>,
    crop: Option<Rect>,
    rotate: Option<Turn>,
    resources: Option<Rc<ResourceInheritance>>,
}

struct ResourceInheritance {
    value: Value,
    parent: Option<Rc<Self>>,
}

struct PageTree<'a> {
    objects: &'a mut Objects,
    budget: &'a mut Budget,
    seen: HashSet<SourceRef>,
    pages: Vec<PageRecord>,
}

pub(super) fn read_tree(
    objects: &mut Objects,
    root: SourceRef,
    mut version: PdfVersion,
    budget: &mut Budget,
) -> PdfResult<(Vec<PageRecord>, PdfVersion)> {
    let catalog = objects.required(root, budget)?;
    let dictionary = catalog.dictionary()?;
    if catalog.stream.is_some() || !dictionary.is_name(b"Type", b"Catalog") {
        return Err(object_error(root, "expected a PDF document catalog"));
    }
    if let Some(declared) = dictionary.get(b"Version") {
        match objects.resolve(declared, budget)? {
            Value::Null => {}
            Value::Name(name) => {
                let declared =
                    PdfVersion::parse(&name).map_err(|error| object_error(root, error))?;
                version = version.max(declared);
            }
            _ => return Err(object_error(root, "invalid PDF catalog /Version")),
        }
    }
    for key in [b"OCProperties".as_slice(), b"OutputIntents", b"Extensions"] {
        if dictionary.get(key).and_then(Value::optional).is_some() {
            return Err(object_error(
                root,
                format_args!("unsupported PDF catalog /{}", String::from_utf8_lossy(key)),
            ));
        }
    }
    let Some(Value::Ref(pages)) = dictionary.get(b"Pages") else {
        return Err(object_error(
            root,
            "expected an indirect PDF catalog /Pages",
        ));
    };
    let mut tree = PageTree {
        objects,
        budget,
        seen: HashSet::new(),
        pages: Vec::new(),
    };
    tree.walk(*pages, None, &Inherited::default(), 0)?;
    if tree.pages.is_empty() {
        return Err(object_error(*pages, "PDF page tree is empty"));
    }
    Ok((tree.pages, version))
}

impl PageTree<'_> {
    fn walk(
        &mut self,
        node: SourceRef,
        parent: Option<SourceRef>,
        inherited: &Inherited,
        depth: usize,
    ) -> PdfResult<()> {
        self.walk_node(node, parent, inherited, depth)
            .map_err(|error| object_error(node, error))
    }

    fn walk_node(
        &mut self,
        node: SourceRef,
        parent: Option<SourceRef>,
        inherited: &Inherited,
        depth: usize,
    ) -> PdfResult<()> {
        if depth == MAX_TREE_DEPTH || !self.seen.insert(node) {
            return Err("cyclic, duplicate or over-deep PDF page tree".into());
        }
        self.budget.retain(size_of::<SourceRef>())?;
        let object = self.objects.required(node, self.budget)?;
        let dictionary = object.dictionary()?;
        if object.stream.is_some() {
            return Err("PDF page tree node cannot be a stream".into());
        }
        match (parent, dictionary.get(b"Parent").and_then(Value::optional)) {
            (None, None) => {}
            (Some(expected), Some(Value::Ref(actual))) if expected == *actual => {}
            _ => return Err("PDF page tree /Parent does not match /Kids".into()),
        }

        let mut inherited = inherited.clone();
        if let Some(media) = optional_box(self.objects, self.budget, dictionary, b"MediaBox")? {
            inherited.media = Some(media);
        }
        if let Some(crop) = optional_box(self.objects, self.budget, dictionary, b"CropBox")? {
            inherited.crop = Some(crop);
        }
        if let Some(value) = dictionary.get(b"Rotate")
            && let Some(value) = self.objects.resolve(value, self.budget)?.optional()
        {
            inherited.rotate = Some(Turn::parse(value)?);
        }
        if let Some(value) = dictionary.get(b"Resources").and_then(Value::optional) {
            if !matches!(value, Value::Dict(_) | Value::Ref(_)) {
                return Err(
                    "PDF page tree /Resources must be a dictionary or an indirect reference".into(),
                );
            }
            self.budget.retain(size_of::<ResourceInheritance>())?;
            inherited.resources = Some(Rc::new(ResourceInheritance {
                value: value.clone(),
                parent: inherited.resources,
            }));
        }
        if dictionary.is_name(b"Type", b"Page") && parent.is_some() {
            let media = inherited
                .media
                .ok_or("PDF page has no effective /MediaBox")?;
            let [x0, y0, x1, y1] = media.0;
            if x1 <= x0 || y1 <= y0 {
                return Err("PDF page /MediaBox is empty".into());
            }
            if self.pages.len() == MAX_PAGES {
                return Err("PDF page count limit exceeded".into());
            }
            let crop = inherited.crop.unwrap_or(media).intersect(media);
            let mut boxes = [media, crop, crop, crop, crop];
            for (bound, name) in
                boxes[2..]
                    .iter_mut()
                    .zip([b"BleedBox".as_slice(), b"TrimBox", b"ArtBox"])
            {
                if let Some(declared) = optional_box(self.objects, self.budget, dictionary, name)? {
                    *bound = declared.intersect(media);
                }
            }
            self.budget.retain(size_of::<PageRecord>())?;
            self.pages.push(PageRecord {
                reference: node,
                dictionary: dictionary.clone(),
                boxes,
                rotate: inherited.rotate.unwrap_or(Turn::None),
                resources: inherited.resources,
            });
            return Ok(());
        }
        if !dictionary.is_name(b"Type", b"Pages") {
            return Err("expected /Type /Pages or a leaf /Type /Page".into());
        }

        let kids = dictionary
            .get(b"Kids")
            .ok_or("missing PDF page tree /Kids")?;
        let Value::Array(kids) = self.objects.resolve(kids, self.budget)? else {
            return Err("PDF page tree /Kids must be an array".into());
        };
        let count = dictionary
            .get(b"Count")
            .ok_or("missing PDF page tree /Count")?;
        let count = self
            .objects
            .resolve(count, self.budget)?
            .integer()
            .and_then(|number| usize::try_from(number).ok())
            .filter(|&count| count <= MAX_PAGES)
            .ok_or("invalid PDF page tree /Count")?;
        let before = self.pages.len();
        for kid in kids.iter() {
            let Value::Ref(kid) = kid else {
                return Err("PDF page tree /Kids needs indirect references".into());
            };
            self.walk(*kid, Some(node), &inherited, depth + 1)?;
        }
        if self.pages.len() - before != count {
            return Err(format!(
                "PDF page tree /Count is {count}, with {} actual leaf pages",
                self.pages.len() - before,
            ));
        }
        Ok(())
    }
}

fn optional_box(
    objects: &mut Objects,
    budget: &mut Budget,
    dictionary: &Dictionary<SourceRef>,
    name: &[u8],
) -> PdfResult<Option<Rect>> {
    let Some(value) = dictionary.get(name) else {
        return Ok(None);
    };
    let value = objects.resolve(value, budget)?;
    value
        .optional()
        .map(|value| Rect::parse(value, objects, budget))
        .transpose()
}
