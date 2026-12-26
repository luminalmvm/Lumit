use super::{MediaSource, ReaderKey, VideoSources};
use crate::decode::{source::DecodedSource, CompJob, CompLayerPixels, Cut};
use lumit_core::fx::temporal::FlowWant;
use lumit_gpu::GpuContext;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

pub(super) type Key = (MediaSource, usize, Option<u32>);

pub(super) struct Cached(pub(super) wgpu::Texture);

impl lumit_cache::ByteSized for Cached {
    fn byte_size(&self) -> usize {
        lumit_gpu::texture_bytes(self.0.format(), self.0.width(), self.0.height()) as usize
    }
}

pub(super) const CACHE_BYTES: usize = 512 * 1024 * 1024;

pub(super) fn reads_window(job: &CompJob) -> bool {
    !job.shutter.is_empty()
        || !job.temporal.is_empty()
        || job
            .cuts
            .iter()
            .any(|cut| matches!(cut, Cut::Moment(at, _) if at.is_finite()))
}

pub(super) fn within_source(job: &CompJob) -> bool {
    job.cuts.iter().all(|cut| match cut {
        Cut::Moment(at, picture) if at.is_finite() => picture.as_ref().is_none_or(|other| {
            super::host_reason(other).is_none()
                && other.cuts.is_empty()
                && other.temporal.is_empty()
                && other.source == job.source
                && other.target_width == job.target_width
        }),
        _ => false,
    })
}

pub(super) fn frames(job: &CompJob) -> impl Iterator<Item = usize> + '_ {
    let pair = |frame, blend: Option<(usize, f32)>| {
        std::iter::once(frame).chain(blend.map(|(frame, _)| frame))
    };
    pair(job.source_frame, job.blend)
        .chain(job.shutter.iter().map(|sample| sample.source_frame))
        .chain(job.temporal.iter().map(|&(_, frame)| frame))
        .chain(job.cuts.iter().flat_map(move |cut| {
            let extra = match cut {
                Cut::Moment(at, Some(other)) if at.is_finite() => Some(other),
                _ => None,
            };
            extra
                .into_iter()
                .flat_map(move |other| pair(other.source_frame, other.blend))
        }))
}

impl VideoSources {
    pub(super) fn timed_picture(
        &mut self,
        ctx: &GpuContext,
        job: &CompJob,
        reader: ReaderKey,
        wanted: &HashMap<ReaderKey, &MediaSource>,
    ) -> Option<CompLayerPixels> {
        let wanted_frames: BTreeSet<_> = frames(job).collect();
        let mut frames = BTreeMap::new();
        for frame in wanted_frames {
            if crate::cancel::requested() {
                return None;
            }
            frames.insert(frame, self.texture(ctx, job, reader, frame, wanted)?);
        }
        let picture = |other: &CompJob| {
            let now = frames.get(&other.source_frame)?;
            match other.blend {
                Some((frame, weight)) => self.blend_frames(ctx, now, frames.get(&frame)?, weight),
                None => Some(now.clone()),
            }
        };
        let mut pixels = CompLayerPixels::resident(job, picture(job)?);
        for sample in &job.shutter {
            let other = job.moment(sample);
            let moment = CompLayerPixels::resident(&other, picture(&other)?);
            pixels.shutter.push((sample.offset, Some(Box::new(moment))));
        }
        for cut in &job.cuts {
            if let Cut::Moment(offset, other) = cut {
                let moment = match other {
                    Some(other) => {
                        Some(Box::new(CompLayerPixels::resident(other, picture(other)?)))
                    }
                    None => None,
                };
                pixels.shutter.push((*offset, moment));
            }
        }
        if let DecodedSource::Gpu {
            neighbours, motion, ..
        } = &mut pixels.source
        {
            neighbours.extend(
                job.temporal
                    .iter()
                    .filter_map(|(offset, frame)| frames.get(frame).map(|t| (*offset, t.clone()))),
            );
            motion.extend(
                job.flow_neighbours
                    .iter()
                    .filter_map(|(offset, want)| (*want == FlowWant::Full).then_some(*offset)),
            );
        }
        let mut seen: BTreeSet<_> = std::iter::once(job.source_frame)
            .chain(job.blend.map(|(frame, _)| frame))
            .collect();
        let mut offsets = job.flow_neighbours.clone();
        offsets.sort_by_key(|&(offset, _)| (offset.abs(), offset));
        if !offsets.is_empty() {
            let still = Arc::new(lumit_flow::chain::Leg::from_planes(
                &[0.0],
                &[0.0],
                &[1.0],
                1,
                1,
            ));
            pixels
                .flow_fields
                .extend(offsets.into_iter().filter_map(|(offset, want)| {
                    let &(_, frame) = job.temporal.iter().find(|(o, _)| *o == offset)?;
                    (seen.insert(frame) && want == FlowWant::Still).then(|| {
                        (
                            offset,
                            crate::decode::FlowFieldData::Measured(still.clone()),
                        )
                    })
                }));
        }
        Some(pixels)
    }
}
