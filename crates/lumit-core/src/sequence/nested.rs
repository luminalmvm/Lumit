use super::Clip;
use crate::model::{Composition, Layer};
use crate::template::time::Timing;
use crate::time::layer_time;
use crate::time::{CompTime, FrameRate, Rational};

pub(super) fn source_time(clip: &Clip, nested: &Composition, lt: f64) -> f64 {
    let last = nested.duration.0.to_f64() - 1.0 / nested.frame_rate.fps().max(1.0);
    if clip.retime.is_some() {
        return clip.held_source_time(lt).min(last).max(0.0);
    }
    if let Some(timing) = nested.template_timing() {
        return template_time(clip, timing, lt).min(last).max(0.0);
    }
    let Ok(offset) = clip.place_start.checked_sub(clip.source_in) else {
        return clip.held_source_time(lt);
    };
    let (a, b) = (clip.source_in.to_f64(), clip.source_out.to_f64());
    layer_time(lt, offset).max(a.min(b)).min(a.max(b))
}

fn template_time(clip: &Clip, timing: Timing, lt: f64) -> f64 {
    let ends = clip.inputs.as_ref().map_or(
        crate::template::time::Ends::BOTH,
        crate::fx::effects::template::ends,
    );
    let along = layer_time(lt, clip.place_start);
    crate::template::time::copy_time(timing, ends, clip.place_duration.to_f64(), along)
}

pub struct NestedClock {
    clip: Clip,
    offset: Rational,
    host: FrameRate,
    source: FrameRate,
    last: i64,
    template: Option<Timing>,
}

fn frame_before(rate: FrameRate, t: Rational) -> Option<i64> {
    let frame = rate.frame_at(CompTime(t));
    Some(if rate.time_of_frame(frame).ok()?.0 < t {
        frame
    } else {
        frame.saturating_sub(1)
    })
}

impl NestedClock {
    pub fn new(
        host: &Composition,
        layer: &Layer,
        clip: &Clip,
        source: &Composition,
    ) -> Option<Self> {
        let rate = source.frame_rate;
        let last = frame_before(rate, source.duration.0)?;
        Some(Self {
            clip: clip.clone(),
            offset: layer.start_offset.0,
            host: host.frame_rate,
            source: rate,
            last: last.max(0),
            template: source.template_timing().filter(|_| clip.retime.is_none()),
        })
    }

    pub fn source_frame(&self, frame: i64) -> Option<i64> {
        let clip = &self.clip;
        let at = self
            .host
            .time_of_frame(frame)
            .ok()?
            .0
            .checked_sub(self.offset)
            .ok()?;
        let at = if at >= clip.place_start && at < clip.place_end() {
            at
        } else {
            clip.place_start
        };
        let time = if let Some(timing) = self.template {
            Rational::from_f64_on_grid(
                template_time(clip, timing, at.to_f64()),
                Rational::FLICK_DEN,
            )
            .ok()?
        } else {
            clip.source_at(at)?
        };
        Some(self.source.frame_at(CompTime(time)).clamp(0, self.last))
    }

    pub fn programme_frame(&self, frame: i64, focus: i64) -> Option<i64> {
        let clip = &self.clip;
        let start = self.offset.checked_add(clip.place_start).ok()?;
        let end = start.checked_add(clip.place_duration).ok()?;
        let source = self.source.time_of_frame(frame).ok()?.0;
        let local = if clip.retime.is_some() {
            let now = self
                .host
                .time_of_frame(focus)
                .ok()?
                .0
                .checked_sub(start)
                .ok()?;
            let mut nearest = None;
            for visit in clip.source_visits(&[source])? {
                let mut t = now.clamp(visit.first, visit.last);
                if visit.end_exclusive && t == visit.last {
                    let prior = frame_before(self.host, start.checked_add(t).ok()?)?;
                    t = self
                        .host
                        .time_of_frame(prior)
                        .ok()?
                        .0
                        .checked_sub(start)
                        .ok()?;
                    if t < visit.first {
                        continue;
                    }
                }
                let distance = now.max(t).checked_sub(now.min(t)).ok()?;
                if nearest.is_none_or(|(best, _)| distance < best) {
                    nearest = Some((distance, t));
                }
            }
            nearest?.1
        } else if self.template.is_some() {
            return None;
        } else {
            source.checked_sub(clip.source_in).ok()?
        };
        let a = self.host.frame_at(CompTime(start));
        let b = frame_before(self.host, end)?.max(a);
        Some(
            self.host
                .frame_at(CompTime(start.checked_add(local).ok()?))
                .clamp(a, b),
        )
    }
}
