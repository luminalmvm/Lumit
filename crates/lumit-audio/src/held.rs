use crate::block::{MixWork, RingSource};
use crate::plan::MixPlan;
use crate::Shared;
use std::sync::mpsc::{SyncSender, TrySendError};
use std::sync::Arc;

pub(crate) struct Plans {
    pub(crate) now: Option<Arc<MixPlan>>,
    was: Option<Arc<MixPlan>>,
    stray: Option<Arc<MixPlan>>,
    faded: usize,
    fade: usize,
    work: MixWork,
    old: Box<[f32]>,
    graves: SyncSender<Arc<MixPlan>>,
}

impl Plans {
    pub(crate) fn new(rate: u32, shared: &Shared) -> Self {
        let fade = (rate as usize / 200).max(16);
        Self {
            now: None,
            was: None,
            stray: None,
            faded: 0,
            fade,
            work: MixWork::new(rate).with_scratch(),
            old: vec![0.0; fade * 2].into_boxed_slice(),
            graves: shared.graves.clone(),
        }
    }

    pub(crate) fn update(&mut self, shared: &Shared, fades: bool, work: &MixWork) {
        if let Some(stray) = self.stray.take() {
            self.bury(stray);
        }
        if self.was.is_some() && fades {
            return;
        }
        if let Some(was) = self.was.take() {
            self.bury(was);
        }
        let id = shared.plan.load().as_ref().map(|p| p.id);
        if id == self.now.as_ref().map(|p| p.id) {
            return;
        }
        let new = shared.plan.load_full();
        match std::mem::replace(&mut self.now, new) {
            Some(old) if fades && self.now.is_some() && self.work.prepare_fade(shared, &old) => {
                self.work.copy_state_from(work);
                self.was = Some(old);
                self.faded = 0;
            }
            Some(old) => self.bury(old),
            None => {}
        }
    }

    pub(crate) fn fade_into(&mut self, start: usize, mixed: &mut [f32]) {
        let Some(was) = self.was.as_deref() else {
            return;
        };
        let frames = (mixed.len() / 2).min(self.fade.saturating_sub(self.faded));
        if let Some(old) = self.old.get_mut(..frames * 2) {
            was.mix_block(
                start,
                old,
                &mut self.work,
                &mut RingSource::default(),
                None,
                None,
            );
            for (k, (m, o)) in mixed
                .chunks_exact_mut(2)
                .zip(old.chunks_exact(2))
                .enumerate()
            {
                let t = (self.faded + k + 1) as f32 / self.fade as f32;
                m[0] = o[0] + (m[0] - o[0]) * t;
                m[1] = o[1] + (m[1] - o[1]) * t;
            }
            self.faded += frames;
        }
        if self.faded >= self.fade {
            if let Some(was) = self.was.take() {
                self.bury(was);
            }
        }
    }

    fn bury(&mut self, plan: Arc<MixPlan>) {
        match self.graves.try_send(plan) {
            Ok(()) => {}
            Err(TrySendError::Full(plan) | TrySendError::Disconnected(plan)) => {
                if self.stray.is_none() {
                    self.stray = Some(plan);
                }
            }
        }
    }
}
