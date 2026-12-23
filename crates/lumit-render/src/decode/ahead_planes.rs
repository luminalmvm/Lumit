use super::{CompJob, DecodePool, OpenDecoders};
use lumit_media::decode::planes::YuvFrame;
use uuid::Uuid;

pub struct Planes(pub(super) YuvFrame);

impl Planes {
    #[must_use]
    pub fn bytes(&self) -> usize {
        self.0.planes.iter().map(Vec::len).sum()
    }
}

impl lumit_cache::ByteSized for Planes {
    fn byte_size(&self) -> usize {
        self.bytes() + 64
    }
}

impl OpenDecoders {
    pub fn planes_want(
        &mut self,
        want: &crate::headless::PrefetchWant,
        size: (u32, u32),
    ) -> Option<Planes> {
        let dec = self.open(want.item, &want.source).ok()?;
        if dec.frame_count() <= 1 || want.frame >= dec.frame_count() {
            return None;
        }
        dec.frame_yuv(want.frame)
            .ok()?
            .filter(|p| (p.width, p.height) == size && !p.planes[0].is_empty())
            .map(Planes)
    }
}

impl DecodePool {
    pub(super) fn file_planes(&mut self, item: Uuid, frame: usize, planes: Planes) {
        self.share_out(true, planes.bytes());
        self.planes.insert((item, frame), planes);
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

    pub(super) fn planes_of(&mut self, job: &CompJob) -> bool {
        self.planes
            .get(&(job.item, job.source_frame))
            .is_some_and(|p| (p.0.width, p.0.height) == (job.natural_w, job.natural_h))
    }

    #[must_use]
    pub fn holds_planes(&self, item: Uuid, frame: usize) -> bool {
        self.planes.contains_key(&(item, frame))
    }
}
