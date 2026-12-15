use super::{intermediate_bytes, FxCache, Tex};

pub(super) struct InFrame {
    repeated: std::collections::HashSet<u128>,
    held: std::collections::HashMap<u128, (Tex, lumit_budget::Reservation)>,
}

impl FxCache {
    pub(crate) fn share_nested(&mut self, repeated: std::collections::HashSet<u128>) {
        self.in_frame = Some(InFrame {
            repeated,
            held: Default::default(),
        });
    }

    pub(crate) fn finish_nested(&mut self) {
        self.in_frame = None;
    }

    pub(crate) fn needs_nested(&self, key: u128) -> bool {
        self.in_frame
            .as_ref()
            .is_none_or(|frame| frame.repeated.contains(&key))
    }

    pub(crate) fn finish_picture(&mut self, ctx: &lumit_gpu::GpuContext, key: u128, tex: &Tex) {
        let Some(frame) = &mut self.in_frame else {
            self.put_nested(key, tex.clone());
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
        if let Some(frame) = &self.in_frame {
            return frame.held.get(&key).map(|(tex, _)| tex.clone());
        }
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
