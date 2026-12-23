use crate::sim::Source;
use lumit_budget::Tier;
use lumit_core::fx::effects::particulate::rows_strands::Strands;
use lumit_core::fx::phys::settings::Settings;
use lumit_core::oklab;
use lumit_gpu::fx::phys_draw::{DrawCamera, DrawLight, DrawPipelines, LightBatch, LightSum};
use lumit_gpu::GpuContext;
use std::f32::consts::TAU;

type V = [f32; 3];

fn sub(a: V, b: V) -> V {
    std::array::from_fn(|i| a[i] - b[i])
}
fn along(a: V, b: V, t: f32) -> V {
    std::array::from_fn(|i| a[i] + t * b[i])
}
fn dot(a: V, b: V) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross([x, y, z]: V, [a, b, c]: V) -> V {
    [y * c - z * b, z * a - x * c, x * b - y * a]
}
fn unit(a: V) -> V {
    let len = dot(a, a).sqrt().max(1e-12);
    a.map(|x| x / len)
}

struct Frame {
    p: V,
    side: V,
    up: V,
}

fn frames(path: &[[f32; 4]], steps: usize, closed: bool) -> Vec<Frame> {
    let len = path[path.len() - 1][3];
    let mut index = 1;
    let points: Vec<V> = (0..=steps)
        .map(|i| {
            let at = i as f32 / steps as f32 * len;
            while index + 1 < path.len() && path[index][3] < at {
                index += 1
            }
            let a = path[index - 1];
            let b = path[index];
            let u = ((at - a[3]) / (b[3] - a[3]).max(1e-10)).clamp(0., 1.);
            std::array::from_fn(|j| a[j] + u * (b[j] - a[j]))
        })
        .collect();
    let mut side = [0.; 3];
    let mut result = Vec::with_capacity(points.len());
    for (i, &p) in points.iter().enumerate() {
        let a = if i == 0 && closed {
            steps - 1
        } else {
            i.saturating_sub(1)
        };
        let b = if i == steps && closed {
            1
        } else {
            (i + 1).min(steps)
        };
        let mut t = unit(sub(points[b], points[a]));
        if dot(t, t) < 0.5 {
            t = unit(sub(points[b], p))
        }
        side = along(side, t, -dot(side, t));
        if dot(side, side) < 1e-8 {
            side = cross(
                t,
                if t[1].abs() < 0.95 {
                    [0., 1., 0.]
                } else {
                    [1., 0., 0.]
                },
            );
        }
        side = unit(side);
        result.push(Frame {
            p,
            side,
            up: cross(t, side),
        });
    }
    result
}

fn random(seed: u32) -> f32 {
    (lumit_core::fx::phys::twin::mix32(seed) >> 8) as f32 / 16777216.
}

fn position(f: &Frame, angle: f32, radius: f32) -> V {
    let (s, c) = angle.sin_cos();
    along(along(f.p, f.side, radius * c), f.up, radius * s)
}

fn taper(at: f32, length: f32) -> f32 {
    if length > 0. {
        (at * 100. / length).clamp(0., 1.)
    } else {
        1.
    }
}

fn bundle(
    s: &Strands,
    path: &[[f32; 4]],
    steps: usize,
    time: f32,
    ppm: f32,
    mixing: u32,
) -> Vec<LightBatch> {
    let count = s.strand_count as usize;
    let closed = path[0][..3] == path[path.len() - 1][..3];
    let frames = frames(path, steps, closed);
    let last = &frames[steps];
    let twist = if closed {
        TAU * s.strand_twist.round()
            + dot(frames[0].side, last.up).atan2(dot(frames[0].side, last.side))
    } else {
        TAU * s.strand_twist
    };
    let [r, g, b, a] = s.strand_start_colour;
    let [x, y, z, w] = s.strand_end_colour;
    let mut jobs = Vec::with_capacity((steps + 1) * count);
    let dt = 1. / steps as f32;
    for i in 0..count {
        if crate::cancel::requested() {
            return Vec::new();
        }
        let seed = (s.strand_seed as u32)
            .wrapping_mul(65537)
            .wrapping_add(i as u32 * 3);
        let radius = if count == 1 {
            0.
        } else {
            s.strand_radius / ppm * (1. - s.strand_spread * 0.01 * (1. - random(seed).sqrt()))
        };
        let phase = TAU * (random(seed.wrapping_add(1)) + s.strand_turn * time);
        let offset = (s.strand_offset + random(seed.wrapping_add(2)) * s.strand_stagger) * 0.01;
        let start = s.strand_start * 0.01 + offset;
        let span = (s.strand_end - s.strand_start) * 0.01;
        let mut p = position(&frames[0], phase, radius);
        for (j, f) in frames.iter().enumerate().skip(1) {
            let u = j as f32 * dt;
            let q = position(f, phase + twist * u, radius);
            let back = (j - 1) as f32 * dt - start;
            let back = if closed { back.rem_euclid(1.) } else { back };
            let wrap = closed && back + dt > 1.;
            for back in std::iter::once(back).chain(wrap.then_some(back - 1.)) {
                let lo = (-back / dt).max(0.);
                let hi = ((span - back) / dt).min(1.);
                if lo < hi {
                    let at = back + dt * (lo + hi) * 0.5;
                    let width = s.strand_width / ppm
                        * taper(at, s.strand_taper_in)
                        * taper(span - at, s.strand_taper_out);
                    let k = (at / span).clamp(0., 1.);
                    let colour = oklab::mix([r, g, b], [x, y, z], k, mixing);
                    let ab = sub(q, p);
                    let mut job = LightBatch::moving(
                        along(p, ab, lo),
                        along(p, ab, hi),
                        colour,
                        width,
                        (a + (w - a) * k)
                            * s.strand_brightness
                            * dot(ab, ab).sqrt()
                            * (hi - lo)
                            * ppm,
                    );
                    job.u0 = 0.5;
                    job.u1 = 0.5;
                    jobs.push(job);
                }
            }
            p = q;
        }
    }
    jobs
}

#[allow(clippy::too_many_arguments)]
pub(super) fn lay(
    ctx: &GpuContext,
    src: &Source<'_>,
    (pipes, sum): (&DrawPipelines, &LightSum),
    camera: &DrawCamera,
    light: &DrawLight,
    occluder: Option<&wgpu::Texture>,
    t: f64,
    held: &Settings,
) -> Option<()> {
    let ppm = crate::sim::maps::ppm_at(src, t) as f32;
    let inputs = src.inputs(t)?;
    let s = &inputs.rows.strands;
    let count = s.strand_count as usize;
    if count == 0
        || s.strand_width <= 0.
        || s.strand_brightness <= 0.
        || s.strand_start >= s.strand_end
    {
        return Some(());
    }
    let path = crate::sim::maps::path_trace(src, t, f64::from(ppm));
    if path.len() < 2 || path[path.len() - 1][3] <= 0. {
        return Some(());
    }
    let path = held.carried_line(&path).unwrap_or(path);
    let steps = (path.len() * 2)
        .clamp(1024, 8192)
        .next_power_of_two()
        .min((1_048_576 / count).next_power_of_two() / 2);
    let bytes = ((steps + 1) * count * std::mem::size_of::<LightBatch>()) as u64;
    let ledger = ctx.ledger();
    let reserve = |tier| {
        crate::sim::phys::with_room(
            ctx,
            || ledger.try_reserve(tier, bytes),
            || (bytes, ledger.free(tier)),
        )
    };
    let _ram = reserve(Tier::Ram)?;
    let mixing = oklab::chosen(inputs.rows.particle.colour_mixing, src.doc.colour_mixing);
    let jobs = bundle(s, &path, steps, t as f32, ppm, mixing);
    if crate::cancel::requested() {
        return None;
    }
    if !jobs.is_empty() {
        let _vram = reserve(Tier::Vram)?;
        let buffer = pipes.jobs(ctx, &jobs);
        pipes.lay_in_scene(
            ctx,
            sum,
            camera,
            light,
            &buffer,
            jobs.len() as u32,
            occluder,
        );
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trimming_across_the_join_keeps_both_ends_and_the_same_light() {
        use lumit_core::fx::registry::EffectMetadata;
        let mut s = super::super::P::read(lumit_core::fx::params::Params::EMPTY).strands;
        s.strand_count = 1;
        s.strand_width = 2.;
        s.strand_brightness = 1.;
        s.strand_start_colour = [1.; 4];
        s.strand_end_colour = [1.; 4];
        s.strand_end = 25.;
        s.strand_offset = 90.;
        let path = [
            [0., 0., 0., 0.],
            [2., 0., 0., 2.],
            [2., 0., 2., 4.],
            [0., 0., 2., 6.],
            [0., 0., 0., 8.],
        ];
        for steps in [64, 1024] {
            let jobs = bundle(&s, &path, steps, 0., 1., oklab::OKLAB);
            let energy: f32 = jobs.iter().map(|j| j.weight).sum();
            assert!((energy - 2.).abs() < 1e-4);
            assert!(jobs.iter().any(|j| j.p0[2] > 0.75));
            assert!(jobs.iter().any(|j| j.p1[0] > 1.15));
        }
    }
}
