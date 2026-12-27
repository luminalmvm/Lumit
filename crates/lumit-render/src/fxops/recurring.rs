use std::collections::HashMap;

use uuid::Uuid;

use super::{FxCache, Tex};

const REMEMBERED: usize = 4096;
const LATE: u64 = 2;
const STEP: u64 = 4;

type Showing = (Uuid, u32);

pub(crate) fn bytes_of(tex: &Tex) -> u64 {
    lumit_gpu::texture_bytes(tex.format(), tex.width(), tex.height())
}

struct Held {
    tex: Tex,
    due: u64,
    room: lumit_budget::Reservation,
}

#[derive(Default)]
pub(super) struct Recurring {
    comp: Uuid,
    frame: u64,
    since: u64,
    last: HashMap<u128, (u64, Showing)>,
    gaps: HashMap<Showing, u64>,
    shown: HashMap<Uuid, u32>,
    held: HashMap<u128, Held>,
}

impl Recurring {
    pub(super) fn clear(&mut self) -> bool {
        let any = !self.held.is_empty();
        self.held.clear();
        any
    }

    pub(super) fn at_frame(&mut self, comp: Uuid, now: u64) {
        if comp != self.comp {
            *self = Self {
                comp,
                ..Self::default()
            };
        }
        if now < self.frame || now > self.frame + STEP {
            self.since = now;
        }
        self.frame = now;
        self.shown.clear();
        self.held.retain(|_, h| h.due + LATE >= now);
        if self.last.len() > REMEMBERED {
            let mut frames: Vec<u64> = self.last.values().map(|(f, _)| *f).collect();
            let middle = frames.len() / 2;
            let oldest = *frames.select_nth_unstable(middle).1;
            self.last.retain(|_, (f, _)| *f > oldest);
        }
    }

    fn asked(&mut self, key: u128, layer: Uuid) {
        let now = self.frame;
        if self.last.get(&key).is_some_and(|(at, _)| *at == now) {
            return;
        }
        let nth = self.shown.entry(layer).or_default();
        *nth += 1;
        let shown = self.last.insert(key, (now, (layer, *nth)));
        let Some((before, by)) = shown else {
            return;
        };
        if before >= self.since && now > before + 1 {
            self.gaps.insert(by, now - before);
        }
    }

    fn due(&self, key: u128) -> Option<u64> {
        let (at, by) = self.last.get(&key)?;
        Some(at + self.gaps.get(by)?)
    }

    pub(super) fn get(&self, key: u128) -> Option<&Tex> {
        self.held.get(&key).map(|h| &h.tex)
    }

    fn drop_latest(&mut self, after: u64) -> bool {
        let latest = self.held.iter().max_by_key(|(k, h)| (h.due, **k));
        match latest.map(|(k, h)| (*k, h.due)) {
            Some((key, due)) if due > after => self.held.remove(&key).is_some(),
            _ => false,
        }
    }

    fn bytes(&self) -> u64 {
        self.held.values().map(|h| h.room.bytes()).sum()
    }

    fn hold(
        &mut self,
        key: u128,
        tex: &Tex,
        ledger: &std::sync::Arc<lumit_budget::Ledger>,
    ) -> bool {
        let card = lumit_budget::Tier::Vram;
        let Some(due) = self.due(key).filter(|d| *d > self.frame) else {
            return false;
        };
        if let Some(held) = self.held.get_mut(&key) {
            held.due = due;
            return false;
        }
        let bytes = bytes_of(tex);
        let most = ledger.budget(card) / 4;
        let over = (self.bytes() + bytes).saturating_sub(most);
        let need = over.max(bytes.saturating_sub(ledger.spare(card)));
        let later = self.held.values().filter(|h| h.due > due);
        if bytes > most || later.map(|h| h.room.bytes()).sum::<u64>() < need {
            return false;
        }
        while self.bytes() + bytes > most || ledger.spare(card) < bytes {
            if !self.drop_latest(due) {
                return false;
            }
        }
        let Some(room) = ledger.try_reserve(card, bytes) else {
            return false;
        };
        let tex = tex.clone();
        self.held.insert(key, Held { tex, due, room });
        true
    }
}

impl FxCache {
    pub fn shown_by(&mut self, key: u128, layer: Uuid, made: Option<&Tex>) -> bool {
        if !self.repeats || self.keep || self.ahead_meta.aside {
            return false;
        }
        if made.is_none() {
            self.recurring.asked(key, layer);
        }
        let held = made.cloned().or_else(|| self.recurring.get(key).cloned());
        held.zip(self.ahead_meta.ledger.clone())
            .is_some_and(|(tex, ledger)| self.recurring.hold(key, &tex, &ledger))
    }

    pub fn make_room(&mut self, need: u64) {
        let Some(ledger) = self.ahead_meta.ledger.clone() else {
            return;
        };
        while ledger.free(lumit_budget::Tier::Vram) < need && self.recurring.drop_latest(0) {}
    }

    #[must_use]
    pub fn recurring_held(&self) -> usize {
        self.recurring.held.len()
    }
}
