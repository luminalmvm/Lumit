//! A memo of frame names, so a name is computed once per edit rather than once
//! per ask.
//!
//! # In plain terms
//!
//! Every cached frame is filed under a content hash — a walk of the whole
//! composition at that frame's time (docs/06 §5.2). The walk is cheap beside a
//! composite, but it is not free, and several consumers ask for the same names
//! over and over: the cache bar names hundreds of frames each time it redraws,
//! playback names each coming frame to look it up in the tiers, the idle fill
//! names its whole window. During playback of a cached span those repeated
//! walks were most of what the worker thread spent its deadline on.
//!
//! The names are deterministic: for one committed document, one composition,
//! one frame and one preview quality, the walk always produces the same hash.
//! So the answer is remembered here, keyed by `(view, comp, frame, quality
//! tag)` — the view because the Viewer's own way of looking is folded into a
//! name too, and two views can be looking differently — and
//! the whole memo is dropped the moment the document's revision moves — an edit
//! renames an unknown set of frames, and recomputing is exactly what the memo
//! must not guess about. A frame that cannot be named yet (footage still being
//! probed) is never remembered, so a probe finishing later is picked up on the
//! next ask.

use std::collections::HashMap;
use uuid::Uuid;

/// The most names held before the memo is emptied and started afresh. A name
/// is 16 bytes plus its key; the cap keeps a long session with many zoom
/// levels (each its own quality tag) bounded at a few megabytes. Emptying is
/// crude but correct — everything is recomputable — and at this size it is
/// effectively never hit inside one revision.
const MAX_NAMES: usize = 65_536;

pub(crate) type NameKey = (u64, u32, Uuid, u32);

pub(crate) fn tag(quality: lumit_render::plan::Quality) -> u32 {
    quality.tag() | u32::from(quality.shown_size) << 31
}

/// The memo. One per worker thread, owned by its state; never shared.
#[derive(Default)]
pub(crate) struct NameCache {
    revision: u64,
    map: HashMap<(u32, Uuid, u64, u32), u128>,
    pub(crate) ahead: Option<crate::name_ahead::NameAhead>,
}

impl NameCache {
    pub(crate) fn get(
        &self,
        revision: u64,
        view: u32,
        comp: Uuid,
        frame: u64,
        tag: u32,
    ) -> Option<u128> {
        (self.revision == revision)
            .then(|| self.map.get(&(view, comp, frame, tag)).copied())
            .flatten()
    }

    /// The name of `frame` of `comp` at the quality named by `tag`, remembered
    /// from an earlier ask or computed now by `compute`. `revision` is the
    /// document revision the caller read alongside its snapshot: a different
    /// revision empties the memo first, so a stale name can never be served.
    ///
    /// Forget everything, revision aside.
    ///
    /// For when the names themselves change meaning without the document
    /// moving: the Viewer's way of looking is folded into every name
    /// (`named_under_view` — exposure, tone map, the transparency grid, the
    /// region), so a look change renames every frame at the same revision. A
    /// memo keyed only by `(comp, frame, quality)` would go on serving the old
    /// look's names — which is how the cache bar read all-zero and the idle
    /// fill re-rendered for ever whenever the grid was up (its default).
    pub(crate) fn clear(&mut self) {
        self.map.clear();
        self.ahead = None;
    }

    /// Forget one view's names, for when only that view's way of looking has
    /// changed (its 3D view) or the view has closed.
    pub(crate) fn forget_view(&mut self, view: u32) {
        self.map.retain(|key, _| key.0 != view);
        self.ahead = None;
    }

    /// `compute` returning `None` (frame not nameable yet) is passed through
    /// and NOT remembered — the next ask tries again, which is what lets a
    /// finishing probe make a frame nameable mid-session.
    pub(crate) fn get_or_compute(
        &mut self,
        revision: u64,
        view: u32,
        comp: Uuid,
        frame: u64,
        tag: u32,
        compute: impl FnOnce() -> Option<u128>,
    ) -> Option<u128> {
        if let Some(name) = self.get(revision, view, comp, frame, tag) {
            return Some(name);
        }
        let timer = lumit_render::profile::viewer::Transfer::start();
        let name = compute()?;
        timer.record("cache_name", 0, frame);
        if revision != self.revision {
            self.map.clear();
            self.revision = revision;
        }
        if self.map.len() >= MAX_NAMES {
            self.map.clear();
        }
        self.map.insert((view, comp, frame, tag), name);
        Some(name)
    }

    pub(crate) fn learn(&mut self, (revision, view, comp, tag): NameKey, frame: u64, name: u128) {
        if revision != self.revision {
            self.map.clear();
            self.revision = revision;
        }
        if self.map.len() < MAX_NAMES {
            self.map.insert((view, comp, frame, tag), name);
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_computed_once_per_revision() {
        let mut names = NameCache::default();
        let comp = Uuid::now_v7();
        let computed = std::cell::Cell::new(0u32);
        let ask = |names: &mut NameCache, revision| {
            names.get_or_compute(revision, 0, comp, 7, 1000, || {
                computed.set(computed.get() + 1);
                Some(42)
            })
        };
        assert_eq!(ask(&mut names, 1), Some(42));
        assert_eq!(ask(&mut names, 1), Some(42));
        assert_eq!(computed.get(), 1, "the second ask is remembered");

        assert_eq!(ask(&mut names, 2), Some(42));
        assert_eq!(computed.get(), 2, "a new revision recomputes");
    }

    /// **Two views can be looking at one composition differently**, and a
    /// look is folded into a frame's name — so the memo is keyed by view too
    /// (docs/impl/multi-viewer.md §2.3). Without this, the second view was
    /// served the first view's name and the cache handed it a picture made
    /// under someone else's exposure.
    #[test]
    fn each_view_names_its_own_frames() {
        let mut names = NameCache::default();
        let comp = Uuid::now_v7();
        assert_eq!(
            names.get_or_compute(1, 0, comp, 4, 1000, || Some(1)),
            Some(1)
        );
        assert_eq!(
            names.get_or_compute(1, 1, comp, 4, 1000, || Some(2)),
            Some(2),
            "the second view must compute its own name, not be served the first's"
        );
        assert_eq!(names.get_or_compute(1, 0, comp, 4, 1000, || None), Some(1));
        assert_eq!(names.get_or_compute(1, 1, comp, 4, 1000, || None), Some(2));
    }

    #[test]
    fn the_cap_bounds_the_memo() {
        let mut names = NameCache::default();
        let comp = Uuid::now_v7();
        for frame in 0..(MAX_NAMES as u64 + 10) {
            names.get_or_compute(1, 0, comp, frame, 1000, || Some(u128::from(frame)));
        }
        assert!(names.map.len() <= MAX_NAMES);
        assert_eq!(
            names.get_or_compute(1, 0, comp, 3, 1000, || Some(77)),
            Some(77),
            "a cleared name is simply recomputed"
        );
    }
}
