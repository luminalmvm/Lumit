pub mod bend;
pub mod film;
mod presets;
pub mod reel;
#[cfg(test)]
mod tests;

use self::film::{Shape, FORMATS};
use self::reel::Reel;
use crate::fx::{
    params::ParamId, params::Params, params::ShortText, params::Value, presets::EffectPreset,
    registry::EffectDef, registry::EffectMetadata, registry::ResolveCx, schema::EffectSchema,
    schema::EnabledCond, schema::EnabledWhen, schema::ParamGroup,
};
use crate::model::{EffectInstance, EffectNamespace, Layer, LayerKind};
use lumit_fx_macros::Effect;

pub const MATCH_NAME: &str = "film_strip";

pub const STOCKS: &[&str] = &["Print", "Slide", "Negative"];
pub const DIRECTIONS: &[&str] = &["Vertical", "Horizontal"];
pub const MOVEMENTS: &[&str] = &["Smooth", "Frame by frame"];
pub const SHOWS: &[&str] = &["Its own moment", "Plays the clip"];
pub const FITS: &[&str] = &["Fill", "Whole picture"];

const HORIZONTAL: u32 = 1;

const fn group(label: &'static str, params: &'static [&'static str]) -> ParamGroup {
    ParamGroup {
        label,
        params,
        collapsed: false,
        visible_when: None,
        visible_when_lens_elements: None,
    }
}

const FILM_STRIP_GROUPS: &[ParamGroup] = &[
    group("Run", &["position", "speed", "movement"]),
    group("Frames", &["shows", "step", "fit"]),
    group("Edges", &["edge_printing", "text", "soundtrack"]),
    group("Look", &["curl", "backlight", "wear", "weave"]),
];

const FILM_STRIP_ENABLED_WHEN: &[EnabledWhen] = &[
    EnabledWhen {
        param: "text",
        on: "edge_printing",
        cond: EnabledCond::BoolIs(true),
    },
    EnabledWhen {
        param: "soundtrack",
        on: "direction",
        cond: EnabledCond::ChoiceIsNot(HORIZONTAL),
    },
    EnabledWhen {
        param: "soundtrack",
        on: "format",
        cond: EnabledCond::ChoiceIsNot(film::SUPER_8),
    },
];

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
    groups = FILM_STRIP_GROUPS,
    enabled_when = FILM_STRIP_ENABLED_WHEN,
)]
pub struct FilmStrip {
    #[choice(options = *FORMATS, default = 2)]
    pub format: u32,

    #[choice(options = *STOCKS, default = 0)]
    pub stock: u32,

    #[choice(options = *DIRECTIONS, default = 0)]
    pub direction: u32,

    #[slider(
        label = "Frames in view",
        min = 0.25,
        max = 4.0,
        default = 1.9,
        hard_min = 0.25,
        hard_max = 12.0,
        unit = Raw
    )]
    pub view: f32,

    #[slider(
        min = -2.0,
        max = 2.0,
        default = 0.0,
        hard_min = -9999.0,
        hard_max = 9999.0,
        unit = Frames
    )]
    pub position: f32,

    #[slider(
        min = -5.0,
        max = 5.0,
        default = 0.8,
        hard_min = -48.0,
        hard_max = 48.0,
        unit = PerSecond
    )]
    pub speed: f32,

    #[choice(options = *MOVEMENTS, default = 0)]
    pub movement: u32,

    #[choice(label = "Each frame", options = *SHOWS, default = 0)]
    pub shows: u32,

    #[counter(min = 0, max = 24, default = 3, hard_min = 0, hard_max = 24, unit = Frames)]
    pub step: i32,

    #[choice(options = *FITS, default = 0)]
    pub fit: u32,

    #[toggle(label = "Edge printing", default = true)]
    pub edge_printing: bool,

    #[text(default = "LUMIT SAFETY FILM")]
    pub text: ShortText,

    #[toggle(default = true)]
    pub soundtrack: bool,

    #[slider(
        min = 0.0,
        max = 100.0,
        default = 55.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub curl: f32,

    #[slider(
        min = 0.0,
        max = 150.0,
        default = 100.0,
        hard_min = 0.0,
        hard_max = 150.0,
        unit = Percent
    )]
    pub backlight: f32,

    #[slider(
        min = 0.0,
        max = 100.0,
        default = 22.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub wear: f32,

    #[slider(
        min = 0.0,
        max = 100.0,
        default = 10.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub weave: f32,
}

impl FilmStrip {
    pub const DERIVED_BASE: ParamId = ParamId::new("derived.base");
    pub const DERIVED_AT: ParamId = ParamId::new("derived.at");
    pub const DERIVED_OPEN: ParamId = ParamId::new("derived.open");
    pub const DERIVED_CLOSE: ParamId = ParamId::new("derived.close");
    pub const DERIVED_LOW: ParamId = ParamId::new("derived.low");
    pub const DERIVED_COUNT: ParamId = ParamId::new("derived.count");
    pub const DERIVED_NOW: ParamId = ParamId::new("derived.now");
    pub const DERIVED_FIRST: ParamId = ParamId::new("derived.first");
    pub const DERIVED_LAST: ParamId = ParamId::new("derived.last");

    fn at(inst: &EffectInstance, lt: f64) -> Self {
        let held = Self::read(Params::new(&[]));
        let row = |id: &str, or: f32| inst.float_at(id, lt).map_or(or, |v| v as f32);
        let pick = |id: &str, or: u32| match inst.param(id) {
            Some(crate::model::EffectValue::Choice(v)) => *v,
            _ => or,
        };
        Self {
            format: pick("format", held.format),
            direction: pick("direction", held.direction),
            movement: pick("movement", held.movement),
            shows: pick("shows", held.shows),
            fit: pick("fit", held.fit),
            soundtrack: match inst.param("soundtrack") {
                Some(crate::model::EffectValue::Bool(on)) => *on,
                _ => held.soundtrack,
            },
            view: row("view", held.view).clamp(0.25, 12.0),
            step: row("step", held.step as f32).round().clamp(0.0, 24.0) as i32,
            curl: row("curl", held.curl).clamp(0.0, 100.0),
            ..held
        }
    }

    #[must_use]
    pub fn across(&self) -> bool {
        self.direction == HORIZONTAL
    }

    #[must_use]
    pub fn shape(&self) -> Shape {
        Shape::of(self.format, self.across(), self.soundtrack)
    }

    #[must_use]
    pub fn whole_picture(&self) -> bool {
        self.fit == 1
    }

    #[must_use]
    pub fn picture_size(&self, w: f32, h: f32) -> [f32; 2] {
        let shape = self.shape();
        let along = if self.across() { w } else { h };
        let mm = along / (self.view.max(0.01) * shape.pitch);
        let [gw, gh] = shape.gate_upright(self.across()).map(|side| side * mm);
        let [sx, sy] = self.crop(gw / gh.max(1e-6), w / h.max(1e-6));
        [gw / sx, gh / sy]
    }

    #[must_use]
    pub fn crop(&self, gate: f32, picture: f32) -> [f32; 2] {
        let k = gate / picture.max(1e-6);
        match self.whole_picture() {
            true => [k.max(1.0), (1.0 / k).max(1.0)],
            false => [k.min(1.0), (1.0 / k).min(1.0)],
        }
    }
}

pub(crate) fn live(e: &EffectInstance) -> bool {
    e.enabled && e.effect.namespace == EffectNamespace::Builtin && e.effect.match_name == MATCH_NAME
}

#[must_use]
pub fn picture_width_of(
    effects: &[EffectInstance],
    fx_on: bool,
    lt: f64,
    (w, h): (f32, f32),
) -> Option<f32> {
    use crate::fx::temporal::{reads_neighbours, stack_is_temporal};
    let reads = |i: usize, e: &EffectInstance| {
        stack_is_temporal(std::slice::from_ref(e), fx_on) && reads_neighbours(effects, i)
    };
    let mut widest: Option<f32> = None;
    for (_, e) in effects.iter().enumerate().filter(|(i, e)| reads(*i, e)) {
        if !live(e) {
            return None;
        }
        let [across, _] = FilmStrip::at(e, lt).picture_size(w, h);
        widest = Some(across.max(widest.unwrap_or(0.0)));
    }
    widest
}

pub(crate) fn rebuilds(layer: &Layer, effects: &[EffectInstance], i: usize) -> bool {
    let handed = matches!(
        layer.kind,
        LayerKind::Footage { .. }
            | LayerKind::Sequence { .. }
            | LayerKind::Precomp { .. }
            | LayerKind::Adjustment
    );
    !handed || !crate::fx::temporal::reads_neighbours(effects, i)
}

pub struct FilmStripDef;

impl EffectDef for FilmStripDef {
    fn schema(&self) -> &'static EffectSchema {
        &<FilmStrip as EffectMetadata>::SCHEMA
    }

    fn presets(&self) -> &'static [EffectPreset] {
        presets::PRESETS
    }

    fn moves_with_time(&self, _inst: &EffectInstance) -> bool {
        true
    }

    fn frames_needed_at(&self, inst: &EffectInstance, frame: f64, fps: f64) -> Option<Vec<i32>> {
        Some(Reel::of(inst, frame / fps, fps).offsets())
    }

    fn own_moments(
        &self,
        e: &EffectInstance,
        lt: f64,
        markers: &crate::fx::markers::MarkerContext,
    ) -> Option<crate::fx::moments::OwnMoments> {
        let fps = markers.fps.max(1.0);
        let others = Reel::of(e, lt, fps).other_offsets();
        let mut times = others.into_iter().map(|o| lt + f64::from(o) / fps);
        Some(crate::fx::moments::OwnMoments {
            a: times.next()?,
            b: None,
            more: times.collect(),
        })
    }

    fn shows_own_moments(&self) -> bool {
        true
    }

    fn wants_own_moments(&self, _e: &EffectInstance, _owner: uuid::Uuid) -> bool {
        false
    }

    fn resolve_derived(&self, cx: &ResolveCx<'_>, push: &mut dyn FnMut(ParamId, Value)) {
        Reel::of(cx.inst, cx.lt, cx.markers.fps).push(push);
    }
}
