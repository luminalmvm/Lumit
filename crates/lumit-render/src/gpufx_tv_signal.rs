use lumit_core::fx::effects::tv_signal::plan::Plan;
use lumit_core::fx::effects::tv_signal::tiles::Tiles;
use lumit_core::fx::effects::tv_signal::TvSignal;
use lumit_core::fx::params::Params;
use lumit_gpu::fx::tv_signal::{
    BlockBlurOp, GrainOp, JpegOp, Keeps, ShapeSetOp, ShapesOp, ShiftOp, SortOp, TilesOp, TvSignalOp,
};
use lumit_gpu::fx::FxEngine;
use lumit_gpu::GpuContext;

use crate::gpufx::{AuxSlot, GpuEffect};

pub(crate) struct TvSignalFx;

fn tiles(t: &Tiles) -> TilesOp {
    TilesOp {
        side: t.side,
        across: t.across,
        down: t.down,
        spans: t.spans.clone(),
        entries: t.entries.clone(),
    }
}

pub(crate) fn op(plan: &Plan) -> TvSignalOp {
    TvSignalOp {
        shift: plan.shift.as_ref().map(|s| ShiftOp {
            blocks: s.blocks.clone(),
            blend: s.blend,
            tiles: tiles(&s.tiles),
        }),
        sort: plan.sort.map(|s| {
            let on = s.stretches();
            SortOp {
                path: s.path,
                cos: s.cos,
                sin: s.sin,
                centre: s.centre,
                middle: s.middle,
                line_w: s.line_w,
                line_h: s.line_h,
                cell: s.cell,
                lines: s.lines,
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
                starts: on.starts,
                stretches: on
                    .list
                    .iter()
                    .map(|s| [s.line, s.first, s.count, s.at])
                    .collect(),
                cells: on.cells,
            }
        }),
        shapes: plan.shapes.as_ref().map(|s| ShapesOp {
            sets: s
                .layers
                .iter()
                .map(|l| ShapeSetOp {
                    shapes: l.shapes.clone(),
                    colour: l.colour,
                    blend: l.blend,
                })
                .collect(),
            tiles: tiles(&s.tiles),
        }),
        blur: plan.blur.as_ref().map(|b| BlockBlurOp {
            size: b.size,
            rects: b.rects.clone(),
            area: b.area,
            tiles: tiles(&b.tiles),
        }),
        jpeg: plan.jpeg.map(|j| JpegOp {
            size: j.size,
            key: j.key,
            step: j.step,
            damaged: j.damaged,
            detail: j.detail,
            levels: j.levels,
            lead: j.lead,
            skip: j.skip,
        }),
        grain: plan.grain.map(|g| GrainOp {
            seed: g.seed,
            scale: g.scale,
            layers: g.layers,
            roughness: g.roughness,
            colour: g.colour,
            depth: g.depth,
            origin: g.origin,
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

impl GpuEffect for TvSignalFx {
    fn match_name(&self) -> &'static str {
        "tv_signal"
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
        let plan = TvSignal::plan_of(p, w, h);
        if plan.is_identity() {
            return tex.clone();
        }
        fx.tv_signal(ctx, tex, w, h, &op(&plan))
    }
}
