use super::Clip;
use crate::model::{Composition, Layer};
use crate::template::time::Timing;
use crate::time::layer_time;
use crate::time::{CompTime, FrameRate, Rational};

pub(super) fn source_time(clip: &Clip, nested: &Composition, lt: f64) -> f64 {
    let last = nested.duration.0.to_f64() - 1.0 / nested.frame_rate.fps().max(1.0);
    let last = crate::time::on_grid(last);
    if clip.retime.is_some() {
        let time = clip.held_source_time(lt);
        if super::placement::SourceSpan::composition(nested) == super::placement::SourceSpan::Open {
            return time;
        }
        return time.min(last).max(0.0);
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

pub(crate) fn placed<'a>(
    clip: &Clip,
    source: &'a Composition,
) -> std::borrow::Cow<'a, Composition> {
    use std::borrow::Cow;
    let Some(content) = super::ownership::artwork_layer(source) else {
        return Cow::Borrowed(source);
    };
    let (a, b) = if clip.retime.is_none() {
        (clip.source_in, clip.source_out)
    } else {
        let Some(span) = clip.source_bounds() else {
            return Cow::Borrowed(source);
        };
        span
    };
    let first = CompTime(a);
    let last = CompTime(b);
    let exact = crate::captions::titles::is_caption(clip) && clip.retime.is_none();
    if first >= last
        || (content.in_point == first && content.out_point == last)
        || (!exact && content.in_point <= first && content.out_point >= last)
    {
        return Cow::Borrowed(source);
    }
    let mut placed = source.clone();
    if let Some(layer) = placed.layers.iter_mut().find(|l| l.id == content.id) {
        layer.in_point = first;
        layer.out_point = last;
    }
    Cow::Owned(placed)
}

pub struct NestedClock {
    clip: Clip,
    offset: Rational,
    host: FrameRate,
    source: FrameRate,
    last: Option<i64>,
    template: Option<Timing>,
    groups: Vec<crate::anim::Property>,
    duration: Rational,
    table: std::sync::OnceLock<Vec<[f64; 2]>>,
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
        let last = super::placement::SourceSpan::composition(source)
            .duration()
            .and_then(|d| frame_before(rate, d));
        let clocks = crate::group::retime::GroupClocks::new(host);
        let groups = clocks.groups(layer.id);
        Some(Self {
            clip: clip.clone(),
            offset: layer.start_offset.0,
            host: host.frame_rate,
            source: rate,
            last,
            groups: groups.iter().filter_map(|g| g.retime.clone()).collect(),
            duration: host.duration.0,
            table: std::sync::OnceLock::new(),
            template: source.template_timing().filter(|_| clip.retime.is_none()),
        })
    }

    fn own(&self, frame: i64) -> Option<CompTime> {
        let at = self.host.time_of_frame(frame).ok()?;
        if self.groups.is_empty() {
            return Some(at);
        }
        let shown = self.groups.iter().fold(at.0.to_f64(), |t, curve| {
            crate::time::on_grid(curve.value_at(t))
        });
        crate::group::retime::on_frame_grid(self.host, shown)
    }

    fn outside(&self, frame: i64, focus: i64) -> Option<i64> {
        if self.groups.is_empty() {
            return Some(frame);
        }
        let table = self.table.get_or_init(|| {
            crate::group::clock_table::from_curves(
                self.groups.iter(),
                self.duration.to_f64(),
                1.0 / self.host.fps(),
            )
        });
        let own = self.host.time_of_frame(frame).ok()?.0.to_f64();
        let near = self.host.time_of_frame(focus).ok()?.0.to_f64();
        let mut best = None;
        for pair in table.windows(2) {
            let ([a, x], [b, y]) = (pair[0], pair[1]);
            if a >= b || own < x.min(y) - 1e-7 || own > x.max(y) + 1e-7 {
                continue;
            }
            let at = if (y - x).abs() < 1e-9 {
                near.clamp(a, b)
            } else {
                a + (b - a) * ((own - x) / (y - x)).clamp(0.0, 1.0)
            };
            let distance = (at - near).abs();
            if best.is_none_or(|(d, _)| distance < d) {
                best = Some((distance, at));
            }
        }
        let at = Rational::from_f64_on_grid(best?.1, Rational::FLICK_DEN).ok()?;
        Some(self.host.nearest_frame_at(CompTime(at)))
    }

    pub fn source_frame(&self, frame: i64) -> Option<i64> {
        self.source_at(self.own(frame)?)
    }

    fn source_at(&self, time: CompTime) -> Option<i64> {
        let clip = &self.clip;
        let at = time.0.checked_sub(self.offset).ok()?;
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
        let frame = self.source.frame_at(CompTime(time));
        Some(self.last.map_or(frame, |end| frame.clamp(0, end.max(0))))
    }

    pub fn programme_frame(&self, frame: i64, focus: i64) -> Option<i64> {
        let source = self.source.time_of_frame(frame).ok()?.0;
        let visits = if self.clip.retime.is_some() {
            self.clip.source_visits(&[source])?
        } else {
            Vec::new()
        };
        let own = self.host.frame_at(self.own(focus)?);
        self.outside(self.closest(source, own, visits)?, focus)
    }

    pub fn expression_window(
        &self,
        frame: i64,
        focus: i64,
        offset: u64,
        size: u32,
    ) -> Option<(Option<i64>, bool)> {
        let grid = super::clock::scan::Grid::new(&self.clip, self.host, self.offset)?;
        let own = self.host.frame_at(self.own(focus)?);
        let centre = own.clamp(grid.first, grid.end - 1);
        if offset == 0 && self.source_at(self.host.time_of_frame(centre).ok()?)? == frame {
            return Some((self.outside(centre, focus), true));
        }
        let offset = i64::try_from(offset).ok()?;
        let limit = offset.saturating_add(i64::from(size.max(1)));
        let source = self.source.time_of_frame(frame).ok()?.0;
        let first = centre.saturating_sub(limit).max(grid.first);
        let last = centre.saturating_add(limit).min(grid.end);
        let mut visits =
            grid.window(&self.clip, &[source], first, centre.saturating_sub(offset))?;
        visits.extend(grid.window(&self.clip, &[source], centre.saturating_add(offset), last)?);
        let found = self
            .closest(source, own, visits)
            .and_then(|at| self.outside(at, focus));
        let done = found.is_some() || (first == grid.first && last == grid.end);
        Some((found, done))
    }

    fn closest(
        &self,
        source: Rational,
        focus: i64,
        visits: Vec<super::clock::SourceVisit>,
    ) -> Option<i64> {
        let clip = &self.clip;
        let start = self.offset.checked_add(clip.place_start).ok()?;
        let end = start.checked_add(clip.place_duration).ok()?;
        let local = if clip.retime.is_some() {
            let now = self
                .host
                .time_of_frame(focus)
                .ok()?
                .0
                .checked_sub(start)
                .ok()?;
            let mut nearest = None;
            for visit in visits {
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
