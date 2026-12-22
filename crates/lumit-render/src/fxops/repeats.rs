use super::{CachedTex, FxCache, Tex};

const SEEN: usize = 512;

impl FxCache {
    pub fn file_repeats(&mut self, on: bool) {
        self.repeats = on;
    }

    pub(super) fn files(&self) -> bool {
        self.keep || self.repeats
    }

    pub(super) fn room(&self) -> usize {
        if self.keep {
            self.lru.budget_bytes()
        } else {
            self.slice.budget_bytes()
        }
    }

    pub(super) fn wanted(&self, key: u128) -> bool {
        self.keep || (self.repeats && self.seen.contains(&key))
    }

    pub(super) fn held(&mut self, key: &u128) -> Option<Tex> {
        if let Some(t) = self.lru.get(key) {
            return Some(t.0.clone());
        }
        self.slice.get(key).map(|t| t.0.clone())
    }

    pub(super) fn file(&mut self, key: u128, tex: Tex) -> bool {
        if self.keep {
            return self.lru.insert(key, CachedTex(tex));
        }
        self.wanted(key) && self.slice.insert(key, CachedTex(tex))
    }

    pub(super) fn saw(&mut self, keys: impl IntoIterator<Item = u128>) {
        if !self.repeats {
            return;
        }
        for key in keys {
            if self.seen.contains(&key) {
                continue;
            }
            if self.seen.len() >= SEEN {
                self.seen.pop_front();
            }
            self.seen.push_back(key);
        }
    }

    pub fn kept(&mut self, key: u128) -> Option<Tex> {
        self.held(&key)
    }

    pub fn keep_picture(&mut self, key: u128, tex: Tex) -> bool {
        let taken = self.files() && self.file(key, tex);
        self.saw([key]);
        taken
    }
}
