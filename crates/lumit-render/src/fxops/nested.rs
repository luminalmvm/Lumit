use super::{intermediate_bytes, FxCache, Tex};

pub(super) struct InFrame {
    uses: std::collections::HashMap<u128, usize>,
    held: std::collections::HashMap<u128, (Tex, lumit_budget::Reservation)>,
}

#[derive(Clone, Copy)]
pub(crate) enum PictureKey {
    WithinFrame(u128),
    Stored(u128),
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
        let held = self
            .pins
            .get(&key)
            .or_else(|| self.carried.get(&key))
            .or_else(|| self.ahead.get(&key))
            .cloned()
            .or_else(|| self.held(&key));
        if let Some(found) = &held {
            self.carry(key, found);
        }
        if held.is_some() {
            self.nested_served += 1;
        } else {
            self.nested_made += 1;
        }
        held
    }

    /// File a nested comp's finished frame under its name: for the frame
    /// after this one always, and in the store when it is taking entries
    /// ([`Self::keep_outputs`]).
    pub fn put_nested(&mut self, key: u128, tex: Tex) {
        self.carry(key, &tex);
        if self.files() {
            self.file(key, tex);
        }
        self.saw([key]);
    }

    /// Whether a nested frame is held, for the decode planner — and if
    /// it is, hold it for the frame about to be rendered (see `pins`).
    pub fn pin_nested(&mut self, key: u128) -> bool {
        let held = self.carried.get(&key).cloned().or_else(|| self.held(&key));
        match held {
            Some(t) => {
                self.pins.insert(key, t);
                true
            }
            None => false,
        }
    }

    fn carry(&mut self, key: u128, tex: &Tex) {
        let bytes = intermediate_bytes(tex.width(), tex.height());
        if self.ahead.contains_key(&key) || self.ahead_bytes + bytes > self.lru.budget_bytes() / 2 {
            return;
        }
        self.ahead_bytes += bytes;
        self.ahead.insert(key, tex.clone());
    }

    /// Drop the previous frame's pins: called as each frame's plan begins.
    pub fn unpin_nested(&mut self) {
        self.pins.clear();
        self.carried = std::mem::take(&mut self.ahead);
        self.ahead_bytes = 0;
    }
}
