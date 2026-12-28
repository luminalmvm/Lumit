mod lettering;

use lumit_core::fx::effects::film_strip::bend::{Bend, ENTRIES};
use lumit_core::fx::effects::film_strip::film::Track;
use lumit_core::fx::effects::film_strip::reel::{Reel, MOST_FRAMES};
use lumit_core::fx::effects::film_strip::{FilmStrip, MATCH_NAME};
use lumit_core::fx::params::Params;
use lumit_core::fx::registry::EffectMetadata;
use lumit_gpu::fx::film_strip::{Lettering, StripParams};
use lumit_gpu::fx::FxEngine;
use lumit_gpu::GpuContext;

use crate::gpufx::{AuxKind, AuxSlot, GpuEffect};

const DETAIL: f32 = 1.5;

pub(crate) struct FilmStripFx;

fn laid_out(strip: &FilmStrip, reel: &Reel, (w, h): (u32, u32), slots: &[i32]) -> StripParams {
    let shape = strip.shape();
    let film = shape.film;
    let (kind, track) = match shape.track {
        Track::None => (0, [0.0; 2]),
        Track::Light(track) => (1, track),
        Track::Stripes => (2, [0.0; 2]),
    };
    let table = Bend::of(strip.curl).table;
    let view = strip.view.clamp(0.25, 12.0);
    let share = |v: f32, most: f32| (v / 100.0).clamp(0.0, most);
    let run = |at: f32| (at - reel.at) * shape.pitch;
    StripParams {
        size: [w as f32, h as f32],
        view: view * shape.pitch,
        run: (reel.at + 0.5) * shape.pitch,
        open: run(reel.open),
        close: run(reel.close),
        base: reel.base,
        low: reel.low,
        film: [
            film.width,
            shape.pitch,
            film.hole_pitch,
            film.hole_phase * film.hole_pitch,
        ],
        hole: film.hole,
        gate: shape.gate,
        band: [
            film.band[0],
            film.band[1],
            shape.right_band.unwrap_or(-1.0),
            0.0,
        ],
        track: [track[0], track[1], 0.0, 0.0],
        look: [
            share(strip.weave, 1.0),
            share(strip.wear, 1.0),
            share(strip.backlight, 1.5),
            0.0,
        ],
        kind: [
            i32::from(strip.across()),
            strip.stock.min(2) as i32,
            kind,
            i32::from(shape.both_sides),
        ],
        count: [i32::from(strip.edge_printing), reel.count as i32, 1, 0],
        cell: [1.0; 4],
        slots: std::array::from_fn(|n| slots.get(n).copied().unwrap_or(0)),
        bend: std::array::from_fn(|i| {
            let bent = table.get(i).map(|e| [e[0] * view, e[1], e[2], 0.0]);
            let [along, near, slope, _] = bent.unwrap_or([0.0, 1.0, 0.0, 0.0]);
            [along * shape.pitch, near, slope, 0.0]
        }),
    }
}

const _: () = assert!(ENTRIES == lumit_gpu::fx::film_strip::BEND_ENTRIES);
const _: () = assert!(MOST_FRAMES as usize == lumit_gpu::fx::film_strip::MOST_FRAMES);

impl GpuEffect for FilmStripFx {
    fn match_name(&self) -> &'static str {
        MATCH_NAME
    }

    fn aux(&self) -> AuxKind {
        AuxKind::Neighbours
    }

    fn run(
        &self,
        fx: &FxEngine,
        ctx: &GpuContext,
        tex: &wgpu::Texture,
        w: u32,
        h: u32,
        p: Params<'_>,
        aux: AuxSlot<'_>,
    ) -> wgpu::Texture {
        let strip = FilmStrip::read(p);
        let reel = Reel::read(p);
        let (offsets, others) = (reel.offsets(), reel.other_offsets());
        let built = aux.layer_inputs();
        let handed = |offset: i32| {
            let at = others.binary_search(&offset).ok();
            let own = at.and_then(|at| built.get(at)?.as_ref());
            match own {
                Some(own) => Some(own.tex.clone()),
                None => aux.neighbour(offset),
            }
        };
        let picture = |offset: i32| {
            handed(offset)
                .or_else(|| {
                    let mut near = others.clone();
                    near.sort_by_key(|o| o.abs_diff(offset));
                    near.into_iter()
                        .take_while(|o| o.abs_diff(offset) < offset.unsigned_abs())
                        .find_map(handed)
                })
                .unwrap_or_else(|| tex.clone())
        };
        let slots: Vec<i32> = (0..reel.count)
            .map(|n| offsets.binary_search(&reel.offset(n)).unwrap_or(0) as i32)
            .collect();
        let params = laid_out(&strip, &reel, (w, h), &slots);
        let long = if strip.across() { w } else { h } as f32;
        let detail = long / params.view * DETAIL;
        let shape = strip.shape();
        let gate = shape.gate_upright(strip.across());
        let crop = strip.crop(gate[0] / gate[1], w as f32 / h.max(1) as f32);
        let cell = [
            (gate[0] * detail).min(w as f32 * crop[0]),
            (gate[1] * detail).min(h as f32 * crop[1]),
        ]
        .map(f32::ceil);
        let most = ctx.device.limits().max_texture_dimension_2d;
        let letters = match strip.edge_printing {
            true => lettering::sheet(&strip, &reel, detail, most),
            false => std::sync::Arc::new(Lettering::default()),
        };
        let pictures = offsets.iter().map(|&offset| picture(offset));
        fx.film_strip(ctx, params, (cell, crop), pictures, &letters)
    }
}
