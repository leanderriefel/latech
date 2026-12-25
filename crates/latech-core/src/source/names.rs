use crate::tex::format_io::{Decoder, MAX_COLLECTION};
use std::{fmt, ops::Index, rc::Rc};

const PAGE_LEN: usize = 128;

/// Control names in stable ID order, including private frozen controls.
/// A fork shares all pages. Its new names start pages of their own, so the
/// partly filled last page of the shared part never has to be copied.
#[derive(Clone, Default)]
pub struct ControlNames {
    pages: Vec<Rc<Vec<String>>>,
    /// Pages of names from `fork` on, when a fork left a shared page open.
    forked: Vec<Rc<Vec<String>>>,
    fork: usize,
    len: usize,
}

/// Prints the names by page, whichever fork they were added to.
impl fmt::Debug for ControlNames {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let names: Vec<_> = self.iter().collect();
        let pages: Vec<_> = names.chunks(PAGE_LEN).collect();
        f.debug_struct("ControlNames")
            .field("pages", &pages)
            .field("len", &self.len)
            .finish()
    }
}

impl ControlNames {
    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn get(&self, id: usize) -> Option<&String> {
        let (pages, id) = if self.forked.is_empty() || id < self.fork {
            (&self.pages, id)
        } else {
            (&self.forked, id - self.fork)
        };
        pages.get(id / PAGE_LEN)?.get(id % PAGE_LEN)
    }

    pub fn iter(&self) -> impl ExactSizeIterator<Item = &String> + DoubleEndedIterator {
        (0..self.len()).map(|id| &self[id])
    }

    pub fn starts_with(&self, prefix: &Self) -> bool {
        if self.len < prefix.len {
            return false;
        }
        // Pages that both sides hold are equal without reading their names.
        let shared = self
            .pages
            .iter()
            .zip(&prefix.pages)
            .take_while(|(page, first)| Rc::ptr_eq(page, first))
            .map(|(page, _)| page.len())
            .sum::<usize>();
        (shared..prefix.len).all(|id| self[id] == prefix[id])
    }

    #[cfg(test)]
    pub(crate) fn shares_storage(&self, other: &Self) -> bool {
        self.len == other.len
            && self.pages.len() == other.pages.len()
            && (self.pages.iter().zip(&other.pages)).all(|(a, b)| Rc::ptr_eq(a, b))
    }

    pub fn push(&mut self, name: String) {
        if self.forked.is_empty()
            && let Some(last) = self.pages.last_mut()
            && last.len() < PAGE_LEN
            && Rc::get_mut(last).is_none()
        {
            self.fork = self.len;
            self.forked.push(Rc::new(Vec::with_capacity(PAGE_LEN)));
        }
        let pages = if self.forked.is_empty() {
            &mut self.pages
        } else {
            &mut self.forked
        };
        if pages.last().is_none_or(|last| last.len() == PAGE_LEN) {
            pages.push(Rc::new(Vec::with_capacity(PAGE_LEN)));
        }
        Rc::make_mut(pages.last_mut().expect("current name page")).push(name);
        self.len += 1;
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
        Ok(Self {
            pages,
            len: count,
            ..Self::default()
        })
    }
}

impl Index<usize> for ControlNames {
    type Output = String;

    fn index(&self, id: usize) -> &String {
        self.get(id).expect("control name identity")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cached_length_tracks_page_boundaries_and_clones() {
        let mut names = ControlNames::default();
        for index in 0..PAGE_LEN * 2 + 3 {
            names.push(format!("name{index}"));
            assert_eq!(names.len(), index + 1);
            assert_eq!(names[index], format!("name{index}"));
        }
        let mut copy = names.clone();
        copy.push("extra".into());
        assert_eq!(copy.len(), names.len() + 1);
        assert_eq!(names.len(), PAGE_LEN * 2 + 3);
        assert_eq!(names[PAGE_LEN * 2 + 2], format!("name{}", PAGE_LEN * 2 + 2));
    }

    #[test]
    fn forks_share_pages_and_keep_their_own_names() {
        let mut base = ControlNames::default();
        for index in 0..PAGE_LEN + 5 {
            base.push(format!("name{index}"));
        }
        let mut forks = [base.clone(), base.clone()];
        for (side, fork) in forks.iter_mut().enumerate() {
            for index in 0..PAGE_LEN + 2 {
                fork.push(format!("fork{side}.{index}"));
            }
        }
        base.push("later".into());
        let mut second = forks[0].clone();
        second.push("second".into());
        assert_eq!(base[PAGE_LEN + 5], "later");
        for (side, fork) in forks.iter().enumerate() {
            assert!(Rc::ptr_eq(&fork.pages[1], &forks[0].pages[1]));
            assert_eq!(fork.len(), PAGE_LEN * 2 + 7);
            assert_eq!(fork.iter().len(), fork.len());
            assert_eq!(fork[PAGE_LEN + 4], format!("name{}", PAGE_LEN + 4));
            assert_eq!(fork[PAGE_LEN + 5], format!("fork{side}.0"));
            assert_eq!(fork[fork.len() - 1], format!("fork{side}.{}", PAGE_LEN + 1));
            assert!(fork.get(fork.len()).is_none());
            assert!(!fork.starts_with(&base) && !base.starts_with(fork));
        }
        assert!(second.starts_with(&forks[0]) && !second.starts_with(&forks[1]));
        assert_eq!(second[second.len() - 1], "second");
    }
}
