use super::{Op, OpError};
use crate::model::{Document, LayerKind};
use crate::sequence::Clip;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Splice {
    at: usize,
    before: Option<Uuid>,
    after: Option<Uuid>,
    remove: Vec<Uuid>,
    pub(super) insert: Vec<Clip>,
}

impl Splice {
    pub fn between(old: &[Clip], new: Vec<Clip>) -> Option<Self> {
        let at = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
        if at == old.len() && at == new.len() {
            return None;
        }
        let suffix = old[at..]
            .iter()
            .rev()
            .zip(new[at..].iter().rev())
            .take_while(|(a, b)| a == b)
            .count();
        let end = old.len() - suffix;
        let mut insert = new;
        insert.truncate(insert.len() - suffix);
        insert.drain(..at);
        insert.shrink_to_fit();
        Some(Self {
            at,
            before: at.checked_sub(1).and_then(|i| old.get(i)).map(|c| c.id),
            after: old.get(end).map(|c| c.id),
            remove: old[at..end].iter().map(|c| c.id).collect(),
            insert,
        })
    }

    pub fn one(old: &[Clip], at: usize, next: Clip) -> Option<Self> {
        let prior = old.get(at)?;
        if prior.id != next.id || prior == &next {
            return None;
        }
        Some(Self {
            at,
            before: at.checked_sub(1).and_then(|i| old.get(i)).map(|c| c.id),
            after: old.get(at + 1).map(|c| c.id),
            remove: vec![prior.id],
            insert: vec![next],
        })
    }

    pub fn start(&self) -> usize {
        self.at
    }
    pub fn removed(&self) -> usize {
        self.remove.len()
    }
    pub fn inserted(&self) -> usize {
        self.insert.len()
    }

    fn apply(&self, clips: &mut crate::sequence::list::Clips) -> Result<Self, OpError> {
        let end = self
            .at
            .checked_add(self.remove.len())
            .ok_or(OpError::BadIndex)?;
        let removed = clips.get(self.at..end).ok_or(OpError::BadIndex)?;
        if self.before
            != self
                .at
                .checked_sub(1)
                .and_then(|i| clips.get(i))
                .map(|c| c.id)
            || self.after != clips.get(end).map(|c| c.id)
            || !removed.iter().map(|c| c.id).eq(self.remove.iter().copied())
        {
            return Err(OpError::BadIndex);
        }
        let insert = clips
            .replace_span(self.at..end, &self.insert)
            .ok_or(OpError::BadIndex)?;
        Ok(Self {
            at: self.at,
            before: self.before,
            after: self.after,
            remove: self.insert.iter().map(|c| c.id).collect(),
            insert,
        })
    }
}

pub(super) fn apply(doc: &mut Document, op: &Op) -> Result<Op, OpError> {
    let (comp, layer) = match op {
        Op::SetSequenceClips { comp, layer, .. } | Op::SpliceSequence { comp, layer, .. } => {
            (*comp, *layer)
        }
        _ => return Err(OpError::UnknownLayer),
    };
    let owner = doc
        .comp_mut(comp)
        .ok_or(OpError::UnknownComp)?
        .layers
        .iter_mut()
        .find(|l| l.id == layer)
        .ok_or(OpError::UnknownLayer)?;
    let LayerKind::Sequence { clips: slot } = &mut owner.kind else {
        return Err(OpError::UnknownLayer);
    };
    match op {
        Op::SetSequenceClips { clips, .. } => Ok(Op::SetSequenceClips {
            comp,
            layer,
            clips: std::mem::replace(slot, clips.clone().into()).into_vec(),
        }),
        Op::SpliceSequence { edit, .. } => Ok(Op::SpliceSequence {
            comp,
            layer,
            edit: edit.apply(slot)?,
        }),
        _ => Err(OpError::UnknownLayer),
    }
}
