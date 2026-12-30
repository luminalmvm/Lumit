use super::{CachedTex, FxCache, Tex};
use lumit_cache::ByteSized;

const SEEN: usize = 512;

impl FxCache {
    pub fn file_repeats(&mut self, on: bool) {
        self.repeats = on;
    }

    pub fn drawn_again(&mut self, again: bool) {
        self.again = again;
    }

    pub(super) fn files(&self) -> bool {
        self.keep || self.repeats
    }

    fn total(&self) -> usize {
        self.lru.budget_bytes() + self.slice.budget_bytes()
    }

    pub(super) fn room(&self) -> usize {
        self.total() - self.total() / 4
    }

    fn borrow_room_for(&mut self, bytes: usize) {
        let (total, most) = (self.total(), self.room());
        let (to, from) = if self.keep {
            (&mut self.lru, &mut self.slice)
        } else {
            (&mut self.slice, &mut self.lru)
        };
        let want = to.used_bytes().saturating_add(bytes).min(most);
        if bytes <= most && want > to.budget_bytes() {
            from.set_budget(total - want);
            to.set_budget(want);
        }
    }

    pub(super) fn wanted(&self, key: u128) -> bool {
        self.keep || (self.repeats && (self.again || self.seen.contains(&key)))
    }

    pub(super) fn held(&mut self, key: &u128) -> Option<Tex> {
        if let Some(t) = self.lru.get(key) {
            return Some(t.0.clone());
        }
        self.slice.get(key).map(|t| t.0.clone())
    }

    pub(super) fn file(&mut self, key: u128, tex: Tex) -> bool {
        if !self.wanted(key) {
            return false;
        }
        let tex = CachedTex(tex);
        self.borrow_room_for(tex.byte_size());
        if self.keep {
            self.lru.insert(key, tex)
        } else {
            self.slice.insert(key, tex)
        }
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
