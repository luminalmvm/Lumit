use super::{intermediate_bytes, FxCache, Tex};

impl FxCache {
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
