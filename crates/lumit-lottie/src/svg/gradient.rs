//! A gradient fill: the art's own pixels, with stops in between Lumit's own
//! so the browser's mix in display colour follows Lumit's in linear light.
//!
//! Runs on the export's thread.

use std::fmt::Write;

use lumit_core::anim::Animation;
use lumit_core::model::Layer;

use super::anim::{self, Value};
use super::shapes::{pick, still};
use super::{Scope, Svg};
use crate::colour::Mixed;
use crate::fit::tolerance;
use crate::ramp::{Point, Ramp};

impl Svg<'_> {
    pub(super) fn gradient(&mut self, scope: &Scope<'_>, layer: &Layer, ramp: &Ramp<'_>) -> String {
        let id = self.id("g");
        let radial = ramp.radial;
        let geometry = self.value(
            scope,
            layer,
            &[ramp.start[0], ramp.start[1], ramp.end[0], ramp.end[1]],
            &[tolerance::PIXELS; 4],
        );
        let mut tag = String::new();
        let mut animations = String::new();
        if radial {
            let _ = write!(
                tag,
                "<radialGradient id=\"{id}\" gradientUnits=\"userSpaceOnUse\""
            );
            let xy = pick(&geometry, 0..2);
            let r = match &geometry {
                Value::Still(v) => Value::Still(vec![radius(v)]),
                moving => {
                    let samples = self
                        .span
                        .grid
                        .iter()
                        .map(|t| vec![radius(&moving.at(*t))])
                        .collect();
                    Value::sampled(&self.span.grid, samples, &[tolerance::PIXELS])
                }
            };
            for (attr, value, d) in [("cx", &xy, 0usize), ("cy", &xy, 1), ("r", &r, 0)] {
                let f = |v: &[f64]| self.px(v.get(d).copied().unwrap_or(0.0));
                self.attr(&mut tag, attr, value, &f);
                let n = if attr == "r" { 1 } else { 2 };
                self.animate(
                    &mut animations,
                    attr,
                    value,
                    &vec![tolerance::PIXELS; n],
                    &f,
                );
            }
            let focal = self.focal(scope, layer, ramp, &geometry);
            for (attr, d) in [("fx", 0usize), ("fy", 1)] {
                let Some(focal) = &focal else { continue };
                let f = |v: &[f64]| self.px(v.get(d).copied().unwrap_or(0.0));
                self.attr(&mut tag, attr, focal, &f);
                let tol = [tolerance::PIXELS; 2];
                self.animate(&mut animations, attr, focal, &tol, &f);
            }
        } else {
            let _ = write!(
                tag,
                "<linearGradient id=\"{id}\" gradientUnits=\"userSpaceOnUse\""
            );
            for (attr, d) in [("x1", 0usize), ("y1", 1), ("x2", 2), ("y2", 3)] {
                let f = |v: &[f64]| self.px(v.get(d).copied().unwrap_or(0.0));
                self.attr(&mut tag, attr, &geometry, &f);
                self.animate(
                    &mut animations,
                    attr,
                    &geometry,
                    &[tolerance::PIXELS; 4],
                    &f,
                );
            }
        }
        tag.push('>');
        tag.push_str(&animations);

        // The stops: every one of them, at every frame when any moves, so
        // stops that pass each other stay in order.
        let driven = ramp
            .colours()
            .any(|p| matches!(p.animation, Animation::Expression(_)));
        let still = ramp.colours().all(still);
        let clock = Svg::layer_clock(scope, layer);
        let display = |c: [f64; 3]| self.host.display(c);
        let mixed = |pair: [[f64; 3]; 2], u: f64| ramp.shown(pair, u, &display);
        if still {
            let points = ramp.points(0.0, &|p| p.value_at(0.0));
            let splits = crate::colour::splits(std::slice::from_ref(&points), &mixed);
            for s in stops(&points, &splits, &mixed) {
                write_stop(self, &mut tag, &s, "");
            }
        } else {
            // One set of stops for every frame, placed for all of them.
            let moments: Vec<Vec<Point>> = self
                .span
                .grid
                .iter()
                .enumerate()
                .map(|(i, t)| {
                    let lt = clock.at(i, *t);
                    if !driven {
                        return ramp.points(lt, &|p| p.value_at(lt));
                    }
                    let context = self.context(scope, layer, scope.clock.at(i, *t));
                    ramp.points(lt, &|p| p.value_at_with_context(lt, context.clone()))
                })
                .collect();
            let splits = crate::colour::splits(&moments, &mixed);
            let frames: Vec<Vec<[f64; 5]>> =
                moments.iter().map(|p| stops(p, &splits, &mixed)).collect();
            let count = frames.iter().map(Vec::len).min().unwrap_or(0);
            for k in 0..count {
                let samples: Vec<Vec<f64>> = frames
                    .iter()
                    .map(|f| f.get(k).map(|s| s.to_vec()).unwrap_or_default())
                    .collect();
                let value = Value::sampled(
                    &self.span.grid,
                    samples,
                    &[
                        1e-4,
                        tolerance::CHANNEL,
                        tolerance::CHANNEL,
                        tolerance::CHANNEL,
                        1e-4,
                    ],
                );
                let mut animations = String::new();
                let tol = [
                    1e-4,
                    tolerance::CHANNEL,
                    tolerance::CHANNEL,
                    tolerance::CHANNEL,
                    1e-4,
                ];
                let offset = |v: &[f64]| anim::num(v.first().copied().unwrap_or(0.0), 4);
                let colour = |v: &[f64]| {
                    crate::colour::hex([
                        v.get(1).copied().unwrap_or(0.0),
                        v.get(2).copied().unwrap_or(0.0),
                        v.get(3).copied().unwrap_or(0.0),
                    ])
                };
                let alpha = |v: &[f64]| anim::num(v.get(4).copied().unwrap_or(1.0), 4);
                self.animate(&mut animations, "offset", &value, &tol, &offset);
                self.animate(&mut animations, "stop-color", &value, &tol, &colour);
                self.animate(&mut animations, "stop-opacity", &value, &tol, &alpha);
                let first: [f64; 5] = frames
                    .first()
                    .and_then(|f| f.get(k))
                    .copied()
                    .unwrap_or([0.0, 0.0, 0.0, 0.0, 1.0]);
                write_stop(self, &mut tag, &first, &animations);
            }
        }
        tag.push_str(if radial {
            "</radialGradient>"
        } else {
            "</linearGradient>"
        });
        self.defs.push_str(&tag);
        id
    }

    fn focal(
        &mut self,
        scope: &Scope<'_>,
        layer: &Layer,
        ramp: &Ramp<'_>,
        geometry: &Value,
    ) -> Option<Value> {
        if matches!(ramp.highlight[0].animation, Animation::Static(v) if v == 0.0) {
            return None;
        }
        let tol = [tolerance::PERCENT, tolerance::DEGREES];
        let lit = self.value(scope, layer, &ramp.highlight, &tol);
        let at = |t: f64| {
            let (g, h) = (geometry.at(t), lit.at(t));
            let get = |v: &[f64], i: usize| v.get(i).copied().unwrap_or(0.0);
            let turn = (get(&g, 3) - get(&g, 1)).atan2(get(&g, 2) - get(&g, 0));
            let turn = turn + get(&h, 1).to_radians();
            let off = (get(&h, 0) / 100.0).clamp(-0.99, 0.99) * radius(&g);
            vec![get(&g, 0) + turn.cos() * off, get(&g, 1) + turn.sin() * off]
        };
        if geometry.is_still() && lit.is_still() {
            return Some(Value::Still(at(0.0)));
        }
        let samples = self.span.grid.iter().map(|t| at(*t)).collect();
        Some(Value::sampled(
            &self.span.grid,
            samples,
            &[tolerance::PIXELS; 2],
        ))
    }
}

/// A gradient stop: `[offset, r, g, b, alpha]`, with its animations inside.
fn write_stop(svg: &Svg<'_>, out: &mut String, s: &[f64; 5], animations: &str) {
    let _ = write!(
        out,
        "<stop offset=\"{}\" stop-color=\"{}\"",
        anim::num(s[0], 4),
        crate::colour::hex([s[1], s[2], s[3]])
    );
    if s[4] < 1.0 || !animations.is_empty() {
        let _ = write!(out, " stop-opacity=\"{}\"", svg.unit(s[4].clamp(0.0, 1.0)));
    }
    if animations.is_empty() {
        out.push_str("/>");
    } else {
        out.push('>');
        out.push_str(animations);
        out.push_str("</stop>");
    }
}

/// `points` as `[offset, r, g, b, alpha]` in display colour, with stops
/// mixed in linear light at `splits` between each two, as Lumit's ramp
/// mixes them.
fn stops(points: &[Point], splits: &[Vec<f64>], mixed: Mixed<'_>) -> Vec<[f64; 5]> {
    let shown = |at: f64, [r, g, b]: [f64; 3], alpha: f64| [at, r, g, b, alpha.clamp(0.0, 1.0)];
    let mut out = Vec::new();
    for (i, pair) in points.windows(2).enumerate() {
        let [(a_at, a, a_alpha), (b_at, b, b_alpha)] = pair else {
            continue;
        };
        if i == 0 {
            out.push(shown(*a_at, mixed([*a, *b], 0.0), *a_alpha));
        }
        for u in splits.get(i).into_iter().flatten() {
            let alpha = a_alpha + (b_alpha - a_alpha) * u;
            out.push(shown(a_at + (b_at - a_at) * u, mixed([*a, *b], *u), alpha));
        }
        out.push(shown(*b_at, mixed([*a, *b], 1.0), *b_alpha));
    }
    out
}

fn radius(v: &[f64]) -> f64 {
    let g = |i: usize| v.get(i).copied().unwrap_or(0.0);
    (g(2) - g(0)).hypot(g(3) - g(1))
}
