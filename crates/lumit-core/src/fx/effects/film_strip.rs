pub mod bed;
pub mod bend;
pub mod film;
mod presets;
pub mod reel;
#[cfg(test)]
mod tests;
pub mod ways;

use self::film::{Shape, FORMATS};
use self::reel::Reel;
use crate::anim::Animation;
use crate::fx::{
    params::ParamId, params::Params, params::ShortText, params::Value, presets::EffectPreset,
    registry::EffectDef, registry::EffectMetadata, registry::ResolveCx, registry::RowState,
    schema::EffectSchema, schema::EnabledCond, schema::EnabledWhen, schema::ParamGroup,
};
use crate::model::{EffectInstance, EffectNamespace, EffectValue, Layer};
use lumit_fx_macros::Effect;

pub const MATCH_NAME: &str = "film_strip";

pub const DEEPEST: u8 = 2;

pub const STOCKS: &[&str] = &["Print", "Slide", "Negative"];
pub const DIRECTIONS: &[&str] = &["Vertical", "Horizontal"];
pub const MOVEMENTS: &[&str] = &["Smooth", "Frame by frame"];
pub const SHOWS: &[&str] = &["Its own moment", "Plays the clip"];
pub const FITS: &[&str] = &["Fill", "Whole picture"];
pub const FOLLOWS: &[&str] = &["Off", "Motion path"];
pub const LAYS: &[&str] = &["Whole path", "Flies along"];

pub const HORIZONTAL: u32 = 1;
pub const MOTION_PATH: u32 = 1;
const FLIES: u32 = 1;

const fn group(label: &'static str, params: &'static [&'static str]) -> ParamGroup {
    ParamGroup {
        label,
        params,
        collapsed: false,
        visible_when: None,
        visible_when_lens_elements: None,
    }
}

const PATH_ROWS: &[&str] = &[
    "follow", "new_path", "width", "lay", "length", "twist", "turned",
];

const FILM_STRIP_GROUPS: &[ParamGroup] = &[
    group("Path", PATH_ROWS),
    group("Run", &["position", "speed", "movement"]),
    group("Frames", &["shows", "step", "fit"]),
    group("Edges", &["edge_printing", "text", "soundtrack"]),
    group("Look", &["curl", "backlight", "wear", "weave"]),
];

const FILM_STRIP_ENABLED_WHEN: &[EnabledWhen] = &[
    EnabledWhen {
        param: "lay",
        on: "follow",
        cond: EnabledCond::ChoiceIs(MOTION_PATH),
    },
    EnabledWhen {
        param: "twist",
        on: "follow",
        cond: EnabledCond::ChoiceIs(MOTION_PATH),
    },
    EnabledWhen {
        param: "turned",
        on: "follow",
        cond: EnabledCond::ChoiceIs(MOTION_PATH),
    },
    EnabledWhen {
        param: "length",
        on: "follow",
        cond: EnabledCond::ChoiceIs(MOTION_PATH),
    },
    EnabledWhen {
        param: "length",
        on: "lay",
        cond: EnabledCond::ChoiceIs(FLIES),
    },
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

    #[choice(options = *FOLLOWS, default = 0)]
    pub follow: u32,

    #[action(label = "New path")]
    pub new_path: (),

    #[slider(
        min = 20.0,
        max = 2000.0,
        default = 300.0,
        hard_min = 1.0,
        hard_max = 20000.0,
        unit = Px
    )]
    pub width: f32,

    #[choice(label = "Film", options = *LAYS, default = 0)]
    pub lay: u32,

    #[slider(
        min = 0.5,
        max = 32.0,
        default = 9.0,
        hard_min = 0.5,
        hard_max = 200.0,
        unit = Frames
    )]
    pub length: f32,

    #[slider(
        min = -6.0,
        max = 6.0,
        default = 0.0,
        hard_min = -6.0,
        hard_max = 6.0,
        unit = Raw
    )]
    pub twist: f32,

    #[toggle(label = "Turn over", default = false)]
    pub turned: bool,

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
    pub const DERIVED_LAPS: ParamId = ParamId::new("derived.laps");

    fn at(inst: &EffectInstance, lt: f64) -> Self {
        let held = Self::read(Params::new(&[]));
        let row = |id: &str, or: f32| inst.float_at(id, lt).map_or(or, |v| v as f32);
        let pick = |id: &str, or: u32| match inst.param(id) {
            Some(EffectValue::Choice(v)) => *v,
            _ => or,
        };
        let on = |id: &str, or: bool| match inst.param(id) {
            Some(EffectValue::Bool(on)) => *on,
            _ => or,
        };
        Self {
            format: pick("format", held.format),
            direction: pick("direction", held.direction),
            movement: pick("movement", held.movement),
            shows: pick("shows", held.shows),
            fit: pick("fit", held.fit),
            soundtrack: on("soundtrack", held.soundtrack),
            follow: pick("follow", held.follow),
            width: row("width", held.width).clamp(1.0, 20000.0),
            lay: pick("lay", held.lay),
            length: row("length", held.length).clamp(0.5, 200.0),
            twist: row("twist", held.twist).clamp(-6.0, 6.0),
            turned: on("turned", held.turned),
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
    pub fn flies(&self) -> bool {
        self.lay == FLIES
    }

    #[must_use]
    pub fn shape(&self) -> Shape {
        Shape::of(self.format, self.across(), self.soundtrack)
    }

    fn view_in_frame(&self, turned: bool, (width, height): (f64, f64)) -> f64 {
        let (start, along) = match self.across() {
            true => (1.95, width / height),
            false => (1.7, height / width),
        };
        let view = if turned { start } else { f64::from(self.view) };
        let shape = self.shape();
        let least = f64::from(shape.film.width * 1.1 / shape.pitch) * along;
        view.max((least * 20.0).ceil() / 20.0).min(12.0)
    }

    #[must_use]
    pub fn whole_picture(&self) -> bool {
        self.fit == 1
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

#[must_use]
pub fn live(e: &EffectInstance) -> bool {
    e.enabled && e.effect.namespace == EffectNamespace::Builtin && e.effect.match_name == MATCH_NAME
}

#[must_use]
pub fn on(layer: &Layer) -> bool {
    layer.switches.fx && layer.effects.iter().any(live)
}

#[must_use]
pub fn prints(layer: &Layer, upto: uuid::Uuid) -> bool {
    let ends = |e: &EffectInstance| e.id == upto && !e.enabled;
    on(layer) || layer.effects.iter().any(ends)
}

pub struct FilmStripDef;

impl EffectDef for FilmStripDef {
    fn schema(&self) -> &'static EffectSchema {
        &<FilmStrip as EffectMetadata>::SCHEMA
    }

    fn presets(&self) -> &'static [EffectPreset] {
        presets::PRESETS
    }

    fn fit_to_frame(&self, fresh: &mut EffectInstance, width: f64, height: f64) {
        self.fit_after(None, fresh, &|| (width, height));
    }

    fn fit_after(
        &self,
        before: Option<&EffectInstance>,
        after: &mut EffectInstance,
        frame: &dyn Fn() -> (f64, f64),
    ) {
        let now = FilmStrip::at(after, 0.0);
        let was = before.map_or(now, |e| FilmStrip::at(e, 0.0));
        let turned = was.direction != now.direction;
        if before.is_some() && !turned && was.format == now.format {
            return;
        }
        let view = after.params.iter_mut().find(|p| p.id == "view");
        if let Some(EffectValue::Float(view)) = view.map(|p| &mut p.value) {
            if let Animation::Static(held) = view.animation.base_mut() {
                let frame = frame();
                let fitted = now.view_in_frame(turned, frame);
                if fitted != f64::from(now.view) {
                    *held = fitted;
                }
            }
        }
    }

    fn row_state_on(&self, inst: &EffectInstance, picture: bool) -> RowState {
        let hidden = match (picture, bed::follows(inst)) {
            (false, _) => PATH_ROWS.to_vec(),
            (true, true) => vec!["view"],
            (true, false) => vec!["width"],
        };
        RowState {
            hidden,
            ..RowState::default()
        }
    }

    fn moves_with_time(&self, _inst: &EffectInstance) -> bool {
        true
    }

    fn own_moments(
        &self,
        e: &EffectInstance,
        lt: f64,
        markers: &crate::fx::markers::MarkerContext,
    ) -> Option<crate::fx::moments::OwnMoments> {
        let mut times = reel::times(e, lt, markers.fps).into_iter();
        Some(crate::fx::moments::OwnMoments {
            a: times.next()?,
            b: None,
            more: times.collect(),
        })
    }

    fn shows_own_moments(&self) -> bool {
        true
    }

    fn resolve_derived(&self, cx: &ResolveCx<'_>, push: &mut dyn FnMut(ParamId, Value)) {
        Reel::of(cx.inst, cx.lt, cx.markers.fps).push(push);
    }
}
