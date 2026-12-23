use lumit_core::mask::BezierPath;
use lumit_core::model::Layer;
use lumit_core::shape::modifier::{Lowered, Morph, ShapeModifier};
use lumit_core::shape::morph::{lerped, Found};

use super::anim::{self, Clock, Ease, Seg, Value, LINEAR};
use super::paths::{numbers, PathValue};
use super::{Scope, Svg};
use crate::check::{arg, Place};
use crate::fit::tolerance;
use crate::keys::{self, Track};
use crate::lottie::morph::{self, Key};
use crate::LottieError;
use lumit_core::anim::Animation;

fn at_time(keys: &[Key], t: f64) -> Vec<BezierPath> {
    let i = keys.partition_point(|k| k.time <= t);
    match (i.checked_sub(1).and_then(|j| keys.get(j)), keys.get(i)) {
        (Some(a), Some(b)) if b.time > a.time => {
            let f = (t - a.time) / (b.time - a.time);
            let to = b.before.as_ref().unwrap_or(&b.paths);
            a.paths
                .iter()
                .zip(to)
                .map(|(p, q)| lerped(p, q, f))
                .collect()
        }
        (Some(a), _) => a.paths.clone(),
        (None, Some(b)) => b.before.clone().unwrap_or_else(|| b.paths.clone()),
        (None, None) => Vec::new(),
    }
}

fn closed_of(keys: &[Key]) -> bool {
    keys.first()
        .and_then(|k| k.paths.first())
        .is_some_and(|p| p.closed)
}

fn single(keys: &[Key]) -> bool {
    let closed = closed_of(keys);
    keys.iter().all(|k| {
        k.before
            .iter()
            .chain([&k.paths])
            .all(|list| list.len() == 1 && list.iter().all(|p| p.closed == closed))
    })
}

impl Svg<'_> {
    fn morph_path(&self, keys: &[Key], eases: Option<&Track>) -> PathValue {
        let closed = closed_of(keys);
        if single(keys) {
            let ease = |i: usize| {
                let Some(k) = eases.and_then(|t| t.keys.get(i)) else {
                    return Ease::Curve(vec![LINEAR]);
                };
                if k.hold {
                    return Ease::Hold;
                }
                let o = k.out.first().copied().unwrap_or([1.0 / 3.0; 2]);
                let n = k.inn.first().copied().unwrap_or([2.0 / 3.0; 2]);
                Ease::Curve(vec![[o[0], o[1], n[0], n[1]]])
            };
            let nums = |list: &[BezierPath]| list.first().map(numbers).unwrap_or_default();
            let segs: Vec<Seg> = keys
                .windows(2)
                .enumerate()
                .filter(|(_, w)| w[1].time > w[0].time)
                .map(|(i, w)| Seg {
                    t0: w[0].time,
                    t1: w[1].time,
                    v0: nums(&w[0].paths),
                    v1: nums(w[1].before.as_ref().unwrap_or(&w[1].paths)),
                    ease: ease(i),
                })
                .collect();
            let value = if segs.is_empty() {
                Value::Still(keys.first().map(|k| nums(&k.paths)).unwrap_or_default())
            } else {
                Value::Moving(segs)
            };
            return PathValue::Curves { value, closed };
        }
        let mut steps: Vec<(f64, String)> = Vec::new();
        for t in &self.span.grid {
            let d: String = at_time(keys, *t)
                .iter()
                .map(|p| self.d(&numbers(p), p.closed, false))
                .collect();
            if steps.last().is_none_or(|(_, last)| *last != d) {
                steps.push((*t, d));
            }
        }
        PathValue::Steps(steps)
    }

    fn morph_paint(
        &self,
        found: &Found<'_>,
        frames: &[(f64, f64, f64)],
        tag: &mut String,
        animations: &mut String,
    ) {
        let grid: Vec<f64> = frames.iter().map(|f| f.0).collect();
        let items: Vec<_> = found.shapes.iter().flatten().collect();
        let paints: Vec<_> = frames
            .iter()
            .map(|&(_, lt, mix)| (lt, morph::paint_at(found, mix, lt)))
            .collect();
        let opacity = |i: usize| {
            paints
                .get(i)
                .and_then(|(lt, p)| p.as_ref().map(|p| p.opacity.value_at(*lt)))
                .unwrap_or(100.0)
                .clamp(0.0, 100.0)
                / 100.0
        };
        let sampled = |f: &dyn Fn(usize, f64, &lumit_core::shape::ShapeItem) -> Vec<f64>,
                       empty: Vec<f64>,
                       tol: &[f64]| {
            let samples = paints
                .iter()
                .enumerate()
                .map(|(i, (lt, p))| p.as_ref().map_or_else(|| empty.clone(), |p| f(i, *lt, p)))
                .collect();
            Value::sampled(&grid, samples, tol)
        };
        let hex = |v: &[f64]| {
            crate::colour::hex([
                v.first().copied().unwrap_or(0.0),
                v.get(1).copied().unwrap_or(0.0),
                v.get(2).copied().unwrap_or(0.0),
            ])
        };
        let unit = |v: &[f64]| anim::num(v.first().copied().unwrap_or(1.0).clamp(0.0, 1.0), 4);
        let paint = |attr: &str, stroke: bool, tag: &mut String, animations: &mut String| {
            let colour = sampled(
                &|_, lt, p| {
                    let [r, g, b, _] = morph::rgba(found, p, stroke, lt);
                    self.host.display([r, g, b]).to_vec()
                },
                vec![0.0; 3],
                &[tolerance::CHANNEL; 3],
            );
            self.attr(tag, attr, &colour, &hex);
            self.animate(animations, attr, &colour, &[tolerance::CHANNEL; 3], &hex);
            let alpha = sampled(
                &|i, lt, p| vec![morph::rgba(found, p, stroke, lt)[3].clamp(0.0, 1.0) * opacity(i)],
                vec![0.0],
                &[1e-4],
            );
            let name = format!("{attr}-opacity");
            if !matches!(&alpha, Value::Still(v) if v.first().is_some_and(|o| *o >= 1.0)) {
                self.attr(tag, &name, &alpha, &unit);
                self.animate(animations, &name, &alpha, &[1e-4], &unit);
            }
        };
        if items.iter().any(|i| i.fill_shown().is_some()) {
            paint("fill", false, tag, animations);
        } else {
            tag.push_str(" fill=\"none\"");
        }
        if items.iter().any(|i| i.stroke_shown().is_some()) {
            paint("stroke", true, tag, animations);
            let width = sampled(
                &|_, lt, p| vec![p.stroke_width.value_at(lt).max(0.0)],
                vec![0.0],
                &[tolerance::PIXELS],
            );
            let px = |v: &[f64]| self.px(v.first().copied().unwrap_or(0.0).max(0.0));
            self.attr(tag, "stroke-width", &width, &px);
            self.animate(
                animations,
                "stroke-width",
                &width,
                &[tolerance::PIXELS],
                &px,
            );
            let ends = items.first().and_then(|i| i.stroke_ends.as_deref());
            tag.push_str(&super::shapes::line_ends(ends));
            if let Some(limit) = super::shapes::mitre_limit(ends) {
                let ratio = self.px(limit.value_at(0.0).max(1.0));
                tag.push_str(&format!(" stroke-miterlimit=\"{ratio}\""));
            }
        }
    }

    pub(super) fn morph_element(
        &mut self,
        scope: &Scope<'_>,
        layer: &Layer,
        found: &Found<'_>,
        m: &Morph,
        others: &[&ShapeModifier],
        place: &Place,
    ) -> Result<String, LottieError> {
        let clock = Svg::layer_clock(scope, layer);
        let driven = morph::driven(m);
        if driven {
            self.report.changed(
                place,
                "expression_baked",
                String::from("Expressions are baked into keys"),
                Vec::new(),
            );
        }
        let mut frames = Vec::with_capacity(self.span.grid.len());
        for (i, t) in self.span.grid.iter().enumerate() {
            self.check_cancelled()?;
            let lt = clock.at(i, *t);
            let mix = if driven {
                let context = self.context(scope, layer, scope.clock.at(i, *t));
                m.mix.value_at_with_context(lt, context)
            } else {
                m.mix.value_at(lt)
            };
            frames.push((*t, lt, mix));
        }
        morph::left_out(found, &mut self.report, place);
        let baked = if others.is_empty() {
            None
        } else {
            let members: Vec<Lowered<'_>> = found
                .shapes
                .iter()
                .flatten()
                .map(|item| Lowered {
                    item,
                    mods: Vec::new(),
                    joins: false,
                })
                .collect();
            let mut all = vec![found.morph];
            all.extend(others.iter().copied());
            let baked = self.baked(scope, layer, &members, &all)?;
            for o in others {
                let label = o.kind.label();
                if baked.is_some() {
                    self.report.changed(
                        place,
                        "baked_outline",
                        format!("{label} is baked into the path"),
                        vec![arg("label", label)],
                    );
                } else {
                    self.report.left_out(
                        place,
                        "modifier_animated",
                        format!("{label} is left out"),
                        vec![arg("label", label)],
                    );
                }
            }
            baked
        };
        let start = layer.start_offset.0.to_f64();
        let offset = |lt: f64| {
            if driven {
                m.offset
                    .value_at_with_context(lt, self.context(scope, layer, lt + start))
            } else {
                m.offset.value_at(lt)
            }
        };
        let eased = match (&clock, driven, &m.mix.animation) {
            (Clock::Shift(shift), false, Animation::Keyframed(k)) if !k.is_empty() => {
                let shift = *shift;
                keys::track(&[keys::curve(k)]).ok().and_then(|track| {
                    let layer_frames: Vec<(f64, f64, f64)> =
                        frames.iter().map(|f| (f.1, f.1, f.2)).collect();
                    let mut ks = morph::eased(found, m, &track, &layer_frames, &offset)?;
                    for k in &mut ks {
                        k.time += shift;
                    }
                    single(&ks).then_some((ks, track))
                })
            }
            _ => None,
        };
        let path = baked.unwrap_or_else(|| match &eased {
            Some((ks, track)) => self.morph_path(ks, Some(track)),
            None => self.morph_path(&morph::keys(found, m, &frames, &offset), None),
        });
        let mut animations = String::new();
        let mut tag = format!("<path d=\"{}\"", self.path_base(&path));
        self.path_animation(&mut animations, &path);
        if morph::holes(found) {
            tag.push_str(" fill-rule=\"evenodd\"");
        }
        self.morph_paint(found, &frames, &mut tag, &mut animations);
        if animations.is_empty() {
            tag.push_str("/>");
        } else {
            tag.push('>');
            tag.push_str(&animations);
            tag.push_str("</path>");
        }
        Ok(tag)
    }
}
