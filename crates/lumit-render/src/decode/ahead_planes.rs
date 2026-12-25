use super::{CompJob, DecodePool, OpenDecoders};
use lumit_cache::ByteSized;
use lumit_media::decode::planes::YuvFrame;
use uuid::Uuid;

pub struct Planes(pub(super) YuvFrame);

#[derive(Debug, PartialEq, Eq)]
pub struct NoPlanes {
    pub whole_file: bool,
}

impl Planes {
    #[must_use]
    pub fn bytes(&self) -> usize {
        self.0.planes.iter().map(Vec::len).sum()
    }

    fn on_card(&self) -> usize {
        #[cfg(all(windows, feature = "vulkan-video"))]
        if let Some(video) = &self.0.video {
            return video.bytes();
        }
        0
    }
}

impl ByteSized for Planes {
    fn byte_size(&self) -> usize {
        self.bytes() + self.on_card() + 64
    }
}

impl OpenDecoders {
    pub fn planes_want(
        &mut self,
        want: &crate::headless::PrefetchWant,
        size: (u32, u32),
    ) -> Result<Planes, NoPlanes> {
        let none = |whole_file| NoPlanes { whole_file };
        if want.source.frame_stamp(want.frame).is_some() {
            return Err(none(true));
        }
        let dec = self.open(want.item, &want.source).map_err(|_| none(true))?;
        if dec.frame_count() <= 1 || want.frame >= dec.frame_count() {
            return Err(none(dec.frame_count() <= 1));
        }
        dec.frame_yuv(want.frame, want.target_width)
            .ok()
            .flatten()
            .filter(|p| p.natural == size && p.is_whole())
            .map(Planes)
            .ok_or(none(true))
    }
}

impl DecodePool {
    pub(super) fn file_planes(&mut self, key: (Uuid, usize, Option<u32>), planes: Planes) {
        self.share_out(true, planes.byte_size());
        self.planes.insert(key, planes);
        self.share_out(true, 0);
    }

    pub(super) fn share_out(&mut self, planes: bool, coming: usize) {
        while self.frame_cache.used_bytes() + self.planes.used_bytes() + coming > self.budget {
            let gone = if planes {
                self.frame_cache.evict_cold_half()
            } else {
                self.planes.evict_cold_half()
            };
            if !gone {
                break;
            }
        }
        let left = |used: usize| self.budget.saturating_sub(used);
        let (pictures, raw) = (
            left(self.planes.used_bytes()),
            left(self.frame_cache.used_bytes()),
        );
        self.frame_cache.set_budget(pictures);
        self.planes.set_budget(raw);
    }

    pub(super) fn planes_of(&mut self, job: &CompJob, frame: usize) -> bool {
        self.planes
            .get(&(job.item, frame, job.target_width))
            .is_some_and(|p| p.0.natural == (job.natural_w, job.natural_h))
    }

    #[must_use]
    pub fn holds_planes(&self, item: Uuid, frame: usize, target_width: Option<u32>) -> bool {
        self.planes.contains_key(&(item, frame, target_width))
    }
}
