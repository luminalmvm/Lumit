use lumit_core::fx::effects::film_strip::{FilmStrip, FilmStripDef, MATCH_NAME};
use lumit_core::fx::params::Params;
use lumit_core::fx::registry::{EffectDef, EffectMetadata};
use lumit_gpu::fx::film_strip::StripCell;
use lumit_gpu::fx::FxEngine;
use lumit_gpu::GpuContext;

use crate::gpufx::{AuxKind, AuxSlot, GpuEffect};

pub(crate) struct FilmStripFx;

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
        let [gw, gh] = FilmStripDef.grows(p, w, h);
        let (inset, height) = (gw as f32 / 2.0, strip.cell_height(w, h));
        let top = ((h + gh) as f32 - height) / 2.0;
        let cells = strip.cells(f64::from(p.float(FilmStrip::DERIVED_FRAME, 0.0)));
        let cells = cells.into_iter().map(|cell| {
            let place = StripCell {
                left: inset + cell.left,
                top,
                width: strip.cell_width,
                height,
                end: inset + strip.width,
            };
            let picture = aux.neighbour(cell.offset);
            (place, picture.unwrap_or_else(|| tex.clone()))
        });
        fx.film_strip(ctx, (w + gw, h + gh), cells)
    }
}
