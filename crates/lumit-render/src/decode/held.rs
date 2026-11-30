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
        self.frame_cache
            .keys()
            .filter(|(i, _, w, c)| *i == item && *w == target_width && c == channels)
            .map(|(_, f, _, _)| *f)
            .filter(|f| f.abs_diff(frame) <= REACH)
            .min_by_key(|f| (f.abs_diff(frame), *f))
    }
}
