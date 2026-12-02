use super::{Destination, View, string, structure::ObjectName, text::decode_text_string};
use std::collections::{BTreeMap, HashSet};

#[derive(Clone, Copy)]
pub(crate) enum PageMode {
    UseNone,
    UseOutlines,
    UseThumbs,
    FullScreen,
    UseOc,
    UseAttachments,
}

impl PageMode {
    pub(crate) fn from_name(name: &str) -> Option<Self> {
        [
            Self::UseNone,
            Self::UseOutlines,
            Self::UseThumbs,
            Self::FullScreen,
            Self::UseOc,
            Self::UseAttachments,
        ]
        .into_iter()
        .find(|mode| mode.name() == name)
    }

    pub(super) fn name(self) -> &'static str {
        match self {
            Self::UseNone => "UseNone",
            Self::UseOutlines => "UseOutlines",
            Self::UseThumbs => "UseThumbs",
            Self::FullScreen => "FullScreen",
            Self::UseOc => "UseOC",
            Self::UseAttachments => "UseAttachments",
        }
    }
}

pub(crate) enum OpenAction {
    Page(Destination),
    GoTo(Box<GoToAction>),
}

pub(crate) struct GoToAction {
    pub has_type: bool,
    pub destination: GoToDestination,
    pub structure: Option<StructureDestination>,
}

pub(crate) enum GoToDestination {
    Page(Destination),
    Named(Vec<u8>),
}

pub(crate) struct StructureDestination {
    pub target: ObjectName,
    pub view: View,
}

impl OpenAction {
    pub(super) fn structure_target(&self) -> Option<&ObjectName> {
        match self {
            Self::Page(_) => None,
            Self::GoTo(action) => action
                .structure
                .as_ref()
                .map(|destination| &destination.target),
        }
    }

    pub(super) fn write(
        &self,
        out: &mut Vec<u8>,
        pages: &[(u32, u32)],
        names: &BTreeMap<Vec<u8>, Destination>,
        structure_id: Option<u32>,
    ) -> Result<(), String> {
        let action = match self {
            Self::Page(page) => return page.write(out, pages),
            Self::GoTo(action) => action,
        };
        out.extend_from_slice(b"<<");
        if action.has_type {
            out.extend_from_slice(b" /Type /Action");
        }
        out.extend_from_slice(b" /S /GoTo /D ");
        match &action.destination {
            GoToDestination::Page(page) => page.write(out, pages)?,
            GoToDestination::Named(name) => {
                if !names.contains_key(name) {
                    return Err(format!(
                        "undefined pdfmark /OpenAction /D destination {:?}",
                        String::from_utf8_lossy(name)
                    ));
                }
                string(out, name);
            }
        }
        if let Some(structure) = &action.structure {
            out.extend_from_slice(b" /SD ");
            let id = structure_id.expect("validated /OpenAction structure destination");
            structure.view.write_on(out, id);
        }
        out.extend_from_slice(b" >>");
        Ok(())
    }
}

pub(crate) struct DocumentLanguage(Box<str>);

impl DocumentLanguage {
    pub(crate) fn from_pdf_text(bytes: &[u8]) -> Result<Self, String> {
        let tag = decode_text_string(bytes, "pdfmark catalog /Lang")?;
        if !tag.is_empty() && !well_formed_tag(&tag) {
            return Err("pdfmark catalog /Lang requires a well-formed language tag".into());
        }
        Ok(Self(tag.into_boxed_str()))
    }

    pub(super) fn as_bytes(&self) -> &[u8] {
        self.0.as_bytes()
    }
}

fn well_formed_tag(tag: &str) -> bool {
    // RFC 5646 defines this closed set independently of its subtag grammar.
    const GRANDFATHERED: &[&str] = &[
        "en-GB-oed",
        "i-ami",
        "i-bnn",
        "i-default",
        "i-enochian",
        "i-hak",
        "i-klingon",
        "i-lux",
        "i-mingo",
        "i-navajo",
        "i-pwn",
        "i-tao",
        "i-tay",
        "i-tsu",
        "sgn-BE-FR",
        "sgn-BE-NL",
        "sgn-CH-DE",
        "art-lojban",
        "cel-gaulish",
        "no-bok",
        "no-nyn",
        "zh-guoyu",
        "zh-hakka",
        "zh-min",
        "zh-min-nan",
        "zh-xiang",
    ];
    if GRANDFATHERED
        .iter()
        .any(|entry| tag.eq_ignore_ascii_case(entry))
    {
        return true;
    }

    let mut subtags = tag.split('-').peekable();
    let primary = subtags.next().expect("split yields an initial subtag");
    if primary.eq_ignore_ascii_case("x") {
        return private_use(subtags);
    }
    if !(2..=8).contains(&primary.len()) || !letters(primary) {
        return false;
    }
    if primary.len() <= 3 {
        for _ in 0..3 {
            if subtags
                .next_if(|tag| tag.len() == 3 && letters(tag))
                .is_none()
            {
                break;
            }
        }
    }
    subtags.next_if(|tag| tag.len() == 4 && letters(tag));
    subtags.next_if(|tag| {
        (tag.len() == 2 && letters(tag))
            || (tag.len() == 3 && tag.bytes().all(|byte| byte.is_ascii_digit()))
    });

    let mut variants = HashSet::new();
    while let Some(variant) = subtags.next_if(|tag| {
        ((5..=8).contains(&tag.len()) || (tag.len() == 4 && tag.as_bytes()[0].is_ascii_digit()))
            && alphanumeric(tag, 4)
    }) {
        let mut key = [0; 8];
        for (byte, lower) in variant.bytes().zip(&mut key) {
            *lower = byte.to_ascii_lowercase();
        }
        if !variants.insert(key) {
            return false;
        }
    }

    let mut extensions = HashSet::new();
    while let Some(singleton) = subtags.next() {
        if singleton.eq_ignore_ascii_case("x") {
            return private_use(subtags);
        }
        let [letter] = singleton.as_bytes() else {
            return false;
        };
        if !letter.is_ascii_alphanumeric()
            || !extensions.insert(letter.to_ascii_lowercase())
            || subtags.next_if(|tag| alphanumeric(tag, 2)).is_none()
        {
            return false;
        }
        while subtags.next_if(|tag| alphanumeric(tag, 2)).is_some() {}
    }
    true
}

fn letters(tag: &str) -> bool {
    tag.bytes().all(|byte| byte.is_ascii_alphabetic())
}

fn alphanumeric(tag: &str, minimum: usize) -> bool {
    (minimum..=8).contains(&tag.len()) && tag.bytes().all(|byte| byte.is_ascii_alphanumeric())
}

fn private_use<'a>(mut subtags: impl Iterator<Item = &'a str>) -> bool {
    subtags.next().is_some_and(|tag| alphanumeric(tag, 1))
        && subtags.all(|tag| alphanumeric(tag, 1))
}
