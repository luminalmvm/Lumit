use crate::fx::{
    params::ParamId, params::Params, params::Value, registry::EffectDef, registry::EffectMetadata,
    registry::ResolveCx, schema::EffectSchema,
};
use crate::model::{EffectInstance, EffectNamespace};
use lumit_fx_macros::Effect;

pub const MATCH_NAME: &str = "film_strip";
pub const MOST_CELLS: usize = 256;

#[derive(Debug, Clone, Copy, PartialEq, Effect)]
#[effect(
    match_name = "film_strip",
    label = "Film strip",
    version = 1,
    category = Temporal,
    cost = Moderate,
    roi = FullFrame,
    temporal = &[0, -1, 1],
    premultiplied = true,
)]
pub struct FilmStrip {
    #[slider(label = "Width", min = 1.0, max = 3840.0, default = 1920.0, hard_min = 0.0, unit = Px)]
    pub width: f32,

    #[slider(
        label = "Cell width",
        min = 16.0,
        max = 960.0,
        default = 240.0,
        hard_min = 8.0,
        unit = Px
    )]
    pub cell_width: f32,

    #[slider(min = 0.0, max = 100.0, default = 0.0, hard_min = 0.0, unit = Px)]
    pub gap: f32,

    #[slider(label = "First frame", min = 0.0, max = 1000.0, default = 0.0, unit = Frames)]
    pub first_frame: f32,

    #[slider(min = 0.0, max = 120.0, default = 12.0, unit = Frames)]
    pub step: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cell {
    pub left: f32,
    pub offset: i32,
}

#[must_use]
pub fn whole(frame: f64) -> f64 {
    (frame + 0.5 + 1e-4).floor()
}

impl FilmStrip {
    pub const DERIVED_FRAME: ParamId = ParamId::new("derived.frame");

    fn at(inst: &EffectInstance, lt: f64) -> Self {
        let held = Self::read(Params::new(&[]));
        let row = |id: &str, or: f32| inst.float_at(id, lt).map_or(or, |v| v as f32);
        Self {
            width: row("width", held.width),
            cell_width: row("cell_width", held.cell_width),
            gap: row("gap", held.gap),
            first_frame: row("first_frame", held.first_frame),
            step: row("step", held.step),
        }
    }

    #[must_use]
    pub fn cells(self, frame: f64) -> Vec<Cell> {
        let pitch = self.cell_width + self.gap.max(0.0);
        if self.cell_width <= 0.0 || !pitch.is_finite() {
            return Vec::new();
        }
        let now = whole(frame);
        (0..MOST_CELLS)
            .map(|n| n as f32 * pitch)
            .take_while(|left| *left < self.width - 1e-3)
            .enumerate()
            .map(|(n, left)| {
                let shown = f64::from(self.first_frame) + n as f64 * f64::from(self.step);
                Cell {
                    left,
                    offset: (whole(shown) - now) as i32,
                }
            })
            .collect()
    }

    #[must_use]
    pub fn cell_height(self, w: u32, h: u32) -> f32 {
        self.cell_width * h as f32 / w.max(1) as f32
    }
}

fn live(e: &EffectInstance) -> bool {
    e.enabled && e.effect.namespace == EffectNamespace::Builtin && e.effect.match_name == MATCH_NAME
}

#[must_use]
pub fn cell_width_of(effects: &[EffectInstance], fx_on: bool, lt: f64) -> Option<f32> {
    let reads = |e: &&EffectInstance| {
        crate::fx::temporal::stack_is_temporal(std::slice::from_ref(*e), fx_on)
    };
    let mut widest = None;
    for e in effects.iter().filter(reads) {
        if !live(e) {
            return None;
        }
        widest = Some(FilmStrip::at(e, lt).cell_width.max(widest.unwrap_or(0.0)));
    }
    widest
}

pub struct FilmStripDef;

impl EffectDef for FilmStripDef {
    fn schema(&self) -> &'static EffectSchema {
        &<FilmStrip as EffectMetadata>::SCHEMA
    }

    fn frames_needed_at(&self, inst: &EffectInstance, frame: f64, fps: f64) -> Option<Vec<i32>> {
        let cells = FilmStrip::at(inst, frame / fps).cells(frame);
        Some(cells.into_iter().map(|cell| cell.offset).collect())
    }

    fn resolve_derived(&self, cx: &ResolveCx<'_>, push: &mut dyn FnMut(ParamId, Value)) {
        let frame = whole(cx.lt * cx.markers.fps.max(1.0));
        push(FilmStrip::DERIVED_FRAME, Value::Float(frame as f32));
    }

    fn grows(&self, p: Params<'_>, w: u32, h: u32) -> [u32; 2] {
        let strip = FilmStrip::read(p);
        let grow = |side: u32, over: f32| {
            let want = side.saturating_add((over.max(0.0).ceil() as u32).saturating_mul(2));
            (crate::largest_picture::fit(want).max(side) - side) / 2 * 2
        };
        let over_down = (strip.cell_height(w, h) - h as f32) * 0.5;
        [grow(w, strip.width - w as f32), grow(h, over_down)]
    }
}
