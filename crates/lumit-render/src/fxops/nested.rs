use super::{intermediate_bytes, FxCache, Tex};

#[derive(Default)]
pub(super) struct AheadMeta {
    pub(super) bytes: usize,
    tops: Vec<u128>,
    depth: u32,
    aside: bool,
}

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
        next.contains_key(&key) || self.held(&key).is_some()
    }

    fn carry(&mut self, key: u128, tex: &Tex) {
        if self.ahead_meta.aside {
            return;
        }
        let bytes = intermediate_bytes(tex.width(), tex.height());
        let cap = self.lru.budget_bytes() / 2;
        let top = self.keep && self.ahead_meta.depth == 0;
        if top && !self.ahead.contains_key(&key) && self.ahead_meta.bytes + bytes > cap {
            let tops = &self.ahead_meta.tops;
            self.ahead.retain(|k, _| tops.contains(k));
            self.ahead_meta.bytes = self
                .ahead
                .values()
                .map(|t| intermediate_bytes(t.width(), t.height()))
                .sum();
        }
        if self.ahead.contains_key(&key) || self.ahead_meta.bytes + bytes > cap {
            return;
        }
        if top {
            self.ahead_meta.tops.push(key);
        }
        self.ahead_meta.bytes += bytes;
        self.ahead.insert(key, tex.clone());
    }

    /// Drop the previous frame's pins: called as each frame's plan begins.
    pub fn unpin_nested(&mut self) {
        self.pins.clear();
        if self.ahead_meta.aside {
            return;
        }
        if !self.ahead.is_empty() {
            self.carried = std::mem::take(&mut self.ahead);
        }
        self.ahead_meta.bytes = 0;
        self.ahead_meta.tops.clear();
    }
}
