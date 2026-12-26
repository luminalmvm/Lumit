use uuid::Uuid;

use super::DecodePool;

const REACH: usize = 30;

impl DecodePool {
    #[must_use]
    pub fn nearest_held(
        &self,
        item: Uuid,
        frame: usize,
        target_width: Option<u32>,
        channels: &Option<[Option<String>; 4]>,
    ) -> Option<usize> {
        let pictures = self.frame_cache.keys().filter_map(|k| match k {
            super::FrameCacheKey::Footage(i, f, w, c)
                if *i == item && *w == target_width && c == channels =>
            {
                Some(*f)
            }
            _ => None,
        });
        #[cfg(not(target_arch = "wasm32"))]
        let pictures = pictures.chain(
            self.planes
                .keys()
                .filter(|(i, _, w)| *i == item && *w == target_width && channels.is_none())
                .map(|(_, f, _)| *f),
        );
        pictures
            .filter(|f| f.abs_diff(frame) <= REACH)
            .min_by_key(|f| (f.abs_diff(frame), *f))
    }
}

impl super::CompJob {
    pub(super) fn last_read(&self, rest: &[impl std::borrow::Borrow<Self>]) -> bool {
        !rest.iter().any(|j| {
            let j = j.borrow();
            !j.slate
                && j.item == self.item
                && j.source_frame == self.source_frame
                && j.target_width == self.target_width
                && j.channels == self.channels
        })
    }
}
