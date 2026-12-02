use super::ObjectName;
use crate::pdf_name;
use std::{collections::BTreeMap, io::Write, num::NonZeroU32, rc::Rc};

pub(crate) struct ClassMap(pub BTreeMap<Rc<str>, ClassAttributes>);

pub(crate) enum ClassAttributes {
    Single(ClassAttribute),
    Array(Vec<ClassAttribute>),
}

pub(crate) enum ClassAttribute {
    Table {
        col_span: Option<NonZeroU32>,
        scope: Option<&'static str>,
    },
    Layout {
        text_align: Option<&'static str>,
    },
}

pub(crate) enum ElementClasses {
    Single(Rc<str>),
    Array(Vec<Rc<str>>),
}

impl ClassMap {
    pub(super) fn write(self, body: &mut Vec<u8>) {
        body.extend_from_slice(b"<<");
        for (class, attributes) in self.0 {
            put!(body, " /{} ", pdf_name(&class));
            match attributes {
                ClassAttributes::Single(attribute) => attribute.write(body),
                ClassAttributes::Array(attributes) => {
                    body.push(b'[');
                    for attribute in attributes {
                        body.push(b' ');
                        attribute.write(body);
                    }
                    body.extend_from_slice(b" ]");
                }
            }
        }
    }
}

impl ClassAttribute {
    fn write(self, body: &mut Vec<u8>) {
        match self {
            Self::Table { col_span, scope } => {
                body.extend_from_slice(b"<< /O /Table");
                if let Some(span) = col_span {
                    put!(body, " /ColSpan {span}");
                }
                if let Some(scope) = scope {
                    put!(body, " /Scope /{scope}");
                }
            }
            Self::Layout { text_align } => {
                body.extend_from_slice(b"<< /O /Layout");
                if let Some(align) = text_align {
                    put!(body, " /TextAlign /{align}");
                }
            }
        }
        body.extend_from_slice(b" >>");
    }
}

impl ElementClasses {
    pub(crate) fn allocated_bytes(&self) -> usize {
        match self {
            Self::Single(_) => 0,
            Self::Array(classes) => classes.capacity() * size_of::<Rc<str>>(),
        }
    }

    pub(super) fn validate(&self, map: &ClassMap, element: &ObjectName) -> Result<(), String> {
        let classes = match self {
            Self::Single(class) => std::slice::from_ref(class),
            Self::Array(classes) => classes.as_slice(),
        };
        for class in classes {
            if !map.0.contains_key(class) {
                return Err(format!(
                    "structure element {element} references undefined /ClassMap class /{class}"
                ));
            }
        }
        Ok(())
    }

    pub(super) fn write(self, body: &mut Vec<u8>) {
        match self {
            Self::Single(class) => put!(body, " /C /{}", pdf_name(&class)),
            Self::Array(classes) => {
                body.extend_from_slice(b" /C [");
                for class in classes {
                    put!(body, " /{}", pdf_name(&class));
                }
                body.extend_from_slice(b" ]");
            }
        }
    }
}
