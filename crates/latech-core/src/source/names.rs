use crate::tex::format_io::{Decoder, MAX_COLLECTION};
use std::{ops::Index, rc::Rc};

const PAGE_LEN: usize = 128;

/// Control names in stable ID order, including private frozen controls.
/// A fork shares complete pages. Only the last page can still grow.
#[derive(Clone, Debug, Default)]
pub struct ControlNames {
    pages: Vec<Rc<Vec<String>>>,
}

impl ControlNames {
    pub fn len(&self) -> usize {
        self.pages
            .last()
            .map_or(0, |last| (self.pages.len() - 1) * PAGE_LEN + last.len())
    }

    pub fn is_empty(&self) -> bool {
        self.pages.is_empty()
    }

    pub fn get(&self, id: usize) -> Option<&String> {
        self.pages.get(id / PAGE_LEN)?.get(id % PAGE_LEN)
    }

    pub fn iter(&self) -> impl ExactSizeIterator<Item = &String> + DoubleEndedIterator {
        (0..self.len()).map(|id| &self[id])
    }

    pub fn starts_with(&self, prefix: &Self) -> bool {
        self.len() >= prefix.len()
            && self
                .pages
                .iter()
                .zip(&prefix.pages)
                .all(|(page, first)| Rc::ptr_eq(page, first) || page.starts_with(first))
    }

    pub fn push(&mut self, name: String) {
        if self.pages.last().is_none_or(|last| last.len() == PAGE_LEN) {
            self.pages.push(Rc::new(Vec::with_capacity(PAGE_LEN)));
        }
        Rc::make_mut(self.pages.last_mut().expect("current name page")).push(name);
    }

    pub(crate) fn decode(reader: &mut Decoder<'_>) -> Result<Self, String> {
        let count = reader.count(MAX_COLLECTION, 8)?;
        let mut pages = reader.vector(count.div_ceil(PAGE_LEN))?;
        for start in (0..count).step_by(PAGE_LEN) {
            let len = (count - start).min(PAGE_LEN);
            let mut page = reader.vector(len)?;
            for _ in 0..len {
                page.push(reader.string()?);
            }
            pages.push(reader.snapshot(page)?);
        }
        Ok(Self { pages })
    }
}

impl Index<usize> for ControlNames {
    type Output = String;

    fn index(&self, id: usize) -> &String {
        &self.pages[id / PAGE_LEN][id % PAGE_LEN]
    }
}
