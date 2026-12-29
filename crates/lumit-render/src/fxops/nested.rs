use std::collections::{HashMap, HashSet};

use super::{intermediate_bytes, FxCache, Tex};

#[derive(Default)]
pub(super) struct AheadMeta {
    pub(super) bytes: usize,
    depths: HashMap<u128, u32>,
    asked: HashSet<u128>,
    asked_before: HashSet<u128>,
    again: HashSet<u128>,
    depth: u32,
    pub(super) aside: bool,
    pub(super) ledger: Option<std::sync::Arc<lumit_budget::Ledger>>,
}

impl AheadMeta {
    pub(super) fn empty(&mut self) {
        self.bytes = 0;
        self.depths.clear();
    }
}

pub(super) struct InFrame {
    uses: std::collections::HashMap<u128, usize>,
    held: std::collections::HashMap<u128, (Tex, lumit_budget::Reservation)>,
}

#[derive(Clone, Copy)]
pub(crate) enum PictureKey {
    WithinFrame(u128),
    Stored(u128),
}

impl PictureKey {
    pub(crate) fn stored(self) -> Option<u128> {
        match self {
            Self::Stored(key) => Some(key),
            Self::WithinFrame(_) => None,
        }
    }
}

impl FxCache {
    pub(crate) fn share_nested(&mut self, uses: std::collections::HashMap<u128, usize>) {
        self.in_frame = (!uses.is_empty()).then_some(InFrame {
            uses,
            held: Default::default(),
        });
    }

    pub(crate) fn finish_nested(&mut self) {
        self.in_frame = None;
    }

    pub(crate) fn picture_key(&self, key: u128, scale: f32, samples: u32) -> Option<PictureKey> {
        let texture = || super::nested_texture_key(key, scale, samples);
        match self
            .in_frame
            .as_ref()
            .and_then(|frame| frame.uses.get(&key))
        {
            Some(0 | 1) => None,
            Some(_) => Some(PictureKey::WithinFrame(texture())),
            None => Some(PictureKey::Stored(texture())),
        }
    }

    pub(crate) fn picture(&mut self, key: PictureKey) -> Option<Tex> {
        match key {
            PictureKey::WithinFrame(k) => self
                .in_frame
                .as_ref()?
                .held
                .get(&k)
                .map(|(tex, _)| tex.clone()),
            PictureKey::Stored(k) => self.nested(k),
        }
    }

    pub(crate) fn finish_picture(
        &mut self,
        ctx: &lumit_gpu::GpuContext,
        key: PictureKey,
        tex: &Tex,
    ) {
        let key = match key {
            PictureKey::WithinFrame(k) => k,
            PictureKey::Stored(k) => return self.put_nested(k, tex.clone()),
        };
        let Some(frame) = &mut self.in_frame else {
            return;
        };
        if ctx.vram_pressure().should_trim() {
            frame.held.clear();
            return;
        }
        let bytes = lumit_gpu::texture_bytes(tex.format(), tex.width(), tex.height());
        if let Some(room) = ctx.ledger().try_reserve(lumit_budget::Tier::Vram, bytes) {
            frame.held.insert(key, (tex.clone(), room));
        }
    }

    pub fn nested(&mut self, key: u128) -> Option<Tex> {
        let held = self.moment(key);
        self.nested_made += u64::from(held.is_none());
        held
    }

    pub(crate) fn moment(&mut self, key: u128) -> Option<Tex> {
        let meta = &mut self.ahead_meta;
        if !meta.asked.insert(key) || meta.asked_before.contains(&key) {
            meta.again.insert(key);
        }
        let held = self
            .pins
            .get(&key)
            .or_else(|| self.carried.get(&key))
            .or_else(|| self.ahead.get(&key))
            .or_else(|| self.recurring.get(key))
            .cloned()
            .or_else(|| self.held(&key));
        if let Some(found) = &held {
            self.carry(key, found);
        }
        self.nested_served += u64::from(held.is_some());
        held
    }

    /// File a nested comp's finished frame under its name: for the frame
    /// after this one always, and in the store when it is taking entries
    /// ([`Self::keep_outputs`]).
    pub fn put_nested(&mut self, key: u128, tex: Tex) {
        self.carry(key, &tex);
        if self.recurring.get(key).is_none() {
            self.file(key, tex);
        }
        self.saw([key]);
    }

    /// Whether a nested frame is held, for the decode planner — and if
    /// it is, hold it for the frame about to be rendered (see `pins`).
    pub fn pin_nested(&mut self, key: u128) -> bool {
        let held = self
            .carried
            .get(&key)
            .or_else(|| self.recurring.get(key))
            .cloned()
            .or_else(|| self.held(&key));
        match held {
            Some(t) => {
                self.pins.insert(key, t);
                true
            }
            None => false,
        }
    }

    pub fn set_aside(&mut self, aside: bool) {
        self.ahead_meta.aside = aside;
    }

    pub fn enter_nested(&mut self, entered: bool) {
        let depth = &mut self.ahead_meta.depth;
        *depth = if entered {
            *depth + 1
        } else {
            depth.saturating_sub(1)
        };
    }

    pub fn pinned(&self, key: u128) -> bool {
        self.pins.contains_key(&key)
    }

    pub fn holds_nested(&mut self, key: u128) -> bool {
        let next = if self.ahead.is_empty() {
            &self.carried
        } else {
            &self.ahead
        };
        next.contains_key(&key) || self.recurring.get(key).is_some() || self.held(&key).is_some()
    }

    pub(crate) fn carry(&mut self, key: u128, tex: &Tex) {
        if self.ahead_meta.aside {
            return;
        }
        let bytes = intermediate_bytes(tex.width(), tex.height());
        let card = self.ahead_meta.ledger.as_ref();
        let share = card.map_or(0, |l| l.budget(lumit_budget::Tier::Vram) / 8);
        let cap = self.nested_kept().max(share as usize);
        if self.ahead.contains_key(&key) || bytes > cap {
            return;
        }
        let depth = self.ahead_meta.depth;
        let top = self.keep && depth == 0;
        self.let_nested_go(cap - bytes, |d, again| d > depth && (top || !again));
        if self.ahead_meta.bytes + bytes > cap {
            return;
        }
        self.ahead_meta.depths.insert(key, depth);
        self.ahead_meta.bytes += bytes;
        self.ahead.insert(key, tex.clone());
    }

    pub(crate) fn carries(&self, tex: &Tex) -> bool {
        self.ahead.values().any(|held| held == tex)
    }

    fn nested_kept(&self) -> usize {
        self.lru.budget_bytes() / 2
    }

    pub fn close_nested(&mut self) {
        self.let_nested_go(self.nested_kept(), |_, _| true);
    }

    fn let_nested_go(&mut self, most: usize, may_go: impl Fn(u32, bool) -> bool) {
        let meta = &mut self.ahead_meta;
        if meta.bytes <= most {
            return;
        }
        let mut order: Vec<(bool, u32, u128)> = meta
            .depths
            .iter()
            .map(|(k, d)| (!meta.again.contains(k), *d, *k))
            .filter(|(once, d, _)| may_go(*d, !once))
            .collect();
        order.sort_unstable();
        while let Some((_, _, k)) = order.pop().filter(|_| meta.bytes > most) {
            meta.depths.remove(&k);
            if let Some(gone) = self.ahead.remove(&k) {
                meta.bytes -= intermediate_bytes(gone.width(), gone.height());
            }
        }
    }

    /// Drop the previous frame's pins: called as each frame's plan begins.
    pub fn unpin_nested(&mut self, (comp, frame): (uuid::Uuid, u64)) {
        self.pins.clear();
        if self.ahead_meta.aside {
            return;
        }
        if !self.ahead.is_empty() {
            self.carried = std::mem::take(&mut self.ahead);
        }
        self.recurring.at_frame(comp, frame);
        let meta = &mut self.ahead_meta;
        meta.empty();
        meta.again.clear();
        meta.asked_before = std::mem::take(&mut meta.asked);
    }
}
