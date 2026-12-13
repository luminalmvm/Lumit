use super::Clip;
use serde::{Deserialize, Serialize};
use std::sync::{Arc, Weak};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Clips(Arc<Vec<Clip>>);

#[derive(Clone, Default)]
pub struct Revision(Weak<Vec<Clip>>);

impl Clips {
    pub fn revision(&self) -> Revision {
        Revision(Arc::downgrade(&self.0))
    }

    pub fn unchanged(&self, revision: &Revision) -> bool {
        revision.0.as_ptr() == Arc::as_ptr(&self.0)
    }

    pub fn same_snapshot(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    pub fn into_vec(self) -> Vec<Clip> {
        Arc::unwrap_or_clone(self.0)
    }
}

impl PartialEq for Clips {
    fn eq(&self, other: &Self) -> bool {
        self.same_snapshot(other) || *self.0 == *other.0
    }
}

impl From<Vec<Clip>> for Clips {
    fn from(clips: Vec<Clip>) -> Self {
        Self(Arc::new(clips))
    }
}

impl FromIterator<Clip> for Clips {
    fn from_iter<I: IntoIterator<Item = Clip>>(iter: I) -> Self {
        Vec::from_iter(iter).into()
    }
}

impl std::ops::Deref for Clips {
    type Target = Vec<Clip>;
    fn deref(&self) -> &Vec<Clip> {
        &self.0
    }
}

impl std::ops::DerefMut for Clips {
    fn deref_mut(&mut self) -> &mut Vec<Clip> {
        Arc::make_mut(&mut self.0)
    }
}

impl IntoIterator for Clips {
    type Item = Clip;
    type IntoIter = std::vec::IntoIter<Clip>;
    fn into_iter(self) -> Self::IntoIter {
        self.into_vec().into_iter()
    }
}

impl<'a> IntoIterator for &'a Clips {
    type Item = &'a Clip;
    type IntoIter = std::slice::Iter<'a, Clip>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

impl<'a> IntoIterator for &'a mut Clips {
    type Item = &'a mut Clip;
    type IntoIter = std::slice::IterMut<'a, Clip>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter_mut()
    }
}
