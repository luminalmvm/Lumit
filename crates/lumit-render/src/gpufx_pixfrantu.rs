use lumit_core::fx::effects::pixfrantu::{Pixfrantu, Plan};
use lumit_core::fx::params::Params;
use lumit_core::fx::registry::EffectMetadata;
use lumit_gpu::fx::pixfrantu::{
    BlockBlurOp, GrainOp, JpegOp, Keeps, PixfrantuOp, ShapeSetOp, ShapesOp, SortOp,
};
use lumit_gpu::fx::FxEngine;
use lumit_gpu::GpuContext;

use crate::gpufx::{AuxSlot, GpuEffect};

pub(crate) struct PixfrantuFx;

/// The CPU's plan in the shape the card reads.
pub(crate) fn op(plan: &Plan) -> PixfrantuOp {
    PixfrantuOp {
        blocks: plan.blocks.as_ref().map(|(b, blend)| {
            (
                b.iter()
                    .map(|b| [b.x, b.y, b.w, b.h, b.dx, b.dy, 0, 0])
                    .collect(),
                *blend,
            )
        }),
        sort: plan.sort.map(|s| SortOp {
            path: s.path,
            cos: s.cos,
            sin: s.sin,
            centre: s.centre,
            line_w: s.line_w,
            line_h: s.line_h,
            cell: s.cell,
            cells_w: s.cells_w,
            cells_h: s.cells_h,
            trigger: s.trigger,
            key: s.key,
            tie: s.tie,
            edge: s.edge,
            lower: s.lower,
            upper: s.upper,
            shortest: s.shortest,
            longest: s.longest,
            falling: s.falling,
            show: s.show,
            turn: s.turn,
            progress: s.progress,
            starts: s.line_starts(),
        }),
        shapes: plan.shapes.as_ref().map(|sh| ShapesOp {
            sets: sh
                .layers
                .iter()
                .map(|l| ShapeSetOp {
                    shapes: l.shapes.clone(),
                    colour: l.colour,
                    blend: l.blend,
                })
                .collect(),
            tile: sh.tile,
            tiles_x: sh.tiles_x,
            tiles_y: sh.tiles_y,
            spans: sh.spans.clone(),
            entries: sh.entries.clone(),
        }),
        blur: plan.blur.as_ref().map(|b| BlockBlurOp {
            size: b.size,
            rects: b.rects.clone(),
            area: b.area,
        }),
        jpeg: plan.jpeg.map(|j| JpegOp {
            size: j.size,
            key: j.key,
            step: j.step,
            damaged: j.damaged,
            detail: j.detail,
            levels: j.levels,
        }),
        grain: plan.grain.map(|g| GrainOp {
            seed: g.seed,
            scale: g.scale,
            layers: g.layers,
            roughness: g.roughness,
            colour: g.colour,
            depth: g.depth,
        }),
        warp: plan.warp.clone(),
        split: plan.split.map(|c| c.map(|c| [c.dx, c.dy, c.flags()])),
        keep: Keeps {
            shift: plan.keep.shift,
            sort: plan.keep.sort,
            blur: plan.keep.blur,
            jpeg: plan.keep.jpeg,
            warp: plan.keep.warp,
            split: plan.keep.split,
        },
    }
}

impl GpuEffect for PixfrantuFx {
    fn match_name(&self) -> &'static str {
        "pixfrantu"
    }

    fn run(
        &self,
        fx: &FxEngine,
        ctx: &GpuContext,
        tex: &wgpu::Texture,
        w: u32,
        h: u32,
        p: Params<'_>,
        _aux: AuxSlot<'_>,
    ) -> wgpu::Texture {
        let plan = Pixfrantu::read(p).plan(w, h, Pixfrantu::moment(p));
        if plan.is_identity() {
            return tex.clone();
        }
        fx.pixfrantu(ctx, tex, w, h, &op(&plan))
    }
}
