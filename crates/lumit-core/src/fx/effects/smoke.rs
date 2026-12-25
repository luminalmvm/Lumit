//! Smoke and fire: gas in a box, worked out on the graphics card.
//!
//! The effect turns a 3D layer into a box of smoke. The layer's transform is the
//! box, so its gizmo, parents and keyframes all carry it. Each frame is the walk
//! from the layer's in point (`lumit-render`'s `sim::smoke`), and the comp's
//! volumetric walk draws the result, lit by the comp's lights, cut off by what is
//! in front of it. The layer's own picture never shows.

use crate::fx::params::Value;
use crate::fx::schema::{EnabledCond, EnabledWhen, ParamGroup};
use crate::fx::{
    params::ParamId, registry::EffectDef, registry::EffectMetadata, registry::ResolveCx,
    schema::EffectSchema,
};
use crate::model::{Composition, Document, EffectInstance, EffectValue, Layer, LayerKind};
use lumit_fx_macros::Effect;

pub mod numbers;
mod presets;

pub const MATCH_NAME: &str = "smoke";

/// The Resolution row's words, and the cells along the box's longest side each
/// one means.
const RESOLUTION_OPTIONS: &[&str] = &["64", "96", "128", "192", "256", "384"];
const RESOLUTIONS: [u32; 6] = [64, 96, 128, 192, 256, 384];

const EMIT_OPTIONS: &[&str] = &["Layer's box", "Particles from a layer", "Model layer"];

const SHAPE_OPTIONS: &[&str] = &["Disc", "Ring", "Line"];

const fn group(label: &'static str, params: &'static [&'static str]) -> ParamGroup {
    ParamGroup {
        label,
        params,
        collapsed: false,
        visible_when: None,
        visible_when_lens_elements: None,
    }
}

const GROUPS: &[ParamGroup] = &[
    group(
        "Simulation",
        &[
            "simulate",
            "sub_steps",
            "bake",
            "cancel",
            "resolution",
            "speed",
            "pre_run",
            "seed",
        ],
    ),
    group(
        "Emitter",
        &[
            "emit_from",
            "emit_layer",
            "emit_shape",
            "emit_size",
            "emit_height",
            "density",
            "temperature",
            "breakup",
            "breakup_size",
            "launch_speed",
            "launch_angle",
            "source_speed",
        ],
    ),
    group(
        "Burning",
        &["fuel", "flame_length", "burn_speed", "expansion", "soot"],
    ),
    group(
        "Motion",
        &[
            "buoyancy",
            "smoke_weight",
            "turbulence",
            "turbulence_size",
            "turbulence_speed",
            "swirls",
            "vorticity",
            "dissipation",
            "wind_across",
            "wind_vertical",
            "wind_depth",
            "gusts",
            "trail",
        ],
    ),
    ParamGroup {
        collapsed: true,
        ..group("Collision", &["collide_with", "collide_all"])
    },
    group(
        "Smoke look",
        &[
            "smoke_colour",
            "thickness",
            "detail",
            "detail_size",
            "shadow_strength",
            "forward_scatter",
            "light_bleed",
            "fill_light",
        ],
    ),
    group(
        "Fire look",
        &[
            "fire_brightness",
            "fire_colour",
            "fire_core",
            "flame_start",
            "flame_contrast",
            "white_hot",
            "fire_light",
            "base_glow",
            "base_colour",
        ],
    ),
    group(
        "Embers",
        &[
            "embers",
            "ember_life",
            "ember_size",
            "ember_brightness",
            "ember_flutter",
        ],
    ),
];

const fn when(param: &'static str, on: &'static str, cond: EnabledCond) -> EnabledWhen {
    EnabledWhen { param, on, cond }
}

/// A row only a walk reads, so it greys with Simulate off and on a volume file.
const fn walk_row(param: &'static str) -> EnabledWhen {
    when(param, "simulate", EnabledCond::BoolIs(true))
}

const ENABLED_WHEN: &[EnabledWhen] = &[
    when("emit_layer", "emit_from", EnabledCond::ChoiceIsNot(0)),
    when("emit_shape", "emit_from", EnabledCond::ChoiceIs(0)),
    when("emit_size", "emit_from", EnabledCond::ChoiceIs(0)),
    when("emit_height", "emit_from", EnabledCond::ChoiceIs(0)),
    when("source_speed", "emit_from", EnabledCond::ChoiceIs(1)),
    when("breakup_size", "breakup", EnabledCond::NotNought),
    when("launch_angle", "launch_speed", EnabledCond::NotNought),
    when("base_colour", "base_glow", EnabledCond::NotNought),
    when("ember_life", "embers", EnabledCond::NotNought),
    when("ember_size", "embers", EnabledCond::NotNought),
    when("ember_brightness", "embers", EnabledCond::NotNought),
    when("ember_flutter", "embers", EnabledCond::NotNought),
    walk_row("sub_steps"),
    walk_row("resolution"),
    walk_row("speed"),
    walk_row("pre_run"),
    walk_row("seed"),
    walk_row("emit_from"),
    walk_row("emit_layer"),
    walk_row("emit_shape"),
    walk_row("emit_size"),
    walk_row("emit_height"),
    walk_row("temperature"),
    walk_row("breakup"),
    walk_row("breakup_size"),
    walk_row("launch_speed"),
    walk_row("launch_angle"),
    walk_row("source_speed"),
    walk_row("fuel"),
    walk_row("flame_length"),
    walk_row("burn_speed"),
    walk_row("expansion"),
    walk_row("soot"),
    walk_row("buoyancy"),
    walk_row("smoke_weight"),
    walk_row("turbulence"),
    walk_row("turbulence_size"),
    walk_row("turbulence_speed"),
    walk_row("swirls"),
    walk_row("vorticity"),
    walk_row("dissipation"),
    walk_row("wind_across"),
    walk_row("wind_vertical"),
    walk_row("wind_depth"),
    walk_row("gusts"),
    walk_row("trail"),
    walk_row("embers"),
    walk_row("ember_life"),
    walk_row("ember_flutter"),
    walk_row("collide_with"),
    walk_row("collide_all"),
    walk_row("bake"),
    walk_row("cancel"),
];

#[derive(Debug, Clone, Copy, PartialEq, Effect)]
#[effect(
    match_name = "smoke",
    label = "Smoke and fire",
    version = 1,
    category = Generate,
    cost = Heavy,
    // It draws in the comp's scene, wherever its box is.
    roi = FullFrame,
    premultiplied = true,
    matte = false,
    // The layer's local time joins the frame's name, as every frame differs.
    seeded = true,
    groups = GROUPS,
    enabled_when = ENABLED_WHEN,
)]
pub struct Smoke {
    /// Works each frame out from the frame before. Off, only what a bake or the
    /// card already holds is shown.
    #[toggle(label = "Simulate", default = true)]
    pub simulate: bool,

    /// How many times a frame the gas moves. More keeps fast flames honest.
    #[counter(
        label = "Sub-steps",
        min = 1,
        max = 8,
        default = 1,
        hard_min = 1,
        hard_max = 8,
        unit = Raw
    )]
    pub sub_steps: i32,

    #[action(label = "Bake")]
    pub bake: (),

    #[action(label = "Cancel")]
    pub cancel: (),

    /// Cells along the box's longest side. More shows finer curls and takes
    /// memory and time by the cube.
    #[choice(label = "Resolution", options = RESOLUTION_OPTIONS, default = 3)]
    pub resolution: u32,

    #[slider(
        label = "Speed",
        min = 0.0,
        max = 200.0,
        default = 100.0,
        hard_min = 0.0,
        hard_max = 1000.0,
        unit = Percent
    )]
    pub speed: f32,

    #[slider(
        label = "Pre-run",
        min = 0.0,
        max = 5.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 30.0,
        unit = Seconds
    )]
    pub pre_run: f32,

    #[counter(label = "Seed", min = 0, max = 9999, default = 0, hard_min = 0, unit = Raw)]
    pub seed: i32,

    #[choice(label = "Emit from", options = EMIT_OPTIONS, default = 0)]
    pub emit_from: u32,

    /// The Particulate layer or Model layer that gas comes from.
    #[layer(label = "Emit layer", self_default = false)]
    pub emit_layer: bool,

    #[choice(label = "Emitter shape", options = SHAPE_OPTIONS, default = 0)]
    pub emit_shape: u32,

    /// How wide the patch on the box's floor is, as a share of the floor.
    #[slider(
        label = "Emitter size",
        min = 0.0,
        max = 100.0,
        default = 40.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub emit_size: f32,

    #[slider(
        label = "Emitter height",
        min = 0.0,
        max = 100.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub emit_height: f32,

    #[slider(
        label = "Density",
        min = 0.0,
        max = 300.0,
        default = 0.0,
        hard_min = 0.0,
        unit = Percent
    )]
    pub density: f32,

    #[slider(
        label = "Temperature",
        min = 0.0,
        max = 100.0,
        default = 90.0,
        hard_min = 0.0,
        unit = Percent
    )]
    pub temperature: f32,

    #[slider(
        label = "Breakup",
        min = 0.0,
        max = 100.0,
        default = 100.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub breakup: f32,

    #[slider(
        label = "Breakup size",
        min = 1.0,
        max = 50.0,
        default = 7.0,
        hard_min = 0.5,
        unit = Percent
    )]
    pub breakup_size: f32,

    #[slider(
        label = "Launch speed",
        min = 0.0,
        max = 10000.0,
        default = 0.0,
        unit = Raw
    )]
    pub launch_speed: f32,

    #[dial(label = "Launch angle", default = 0.0)]
    pub launch_angle: f32,

    #[slider(
        label = "Inherit speed",
        min = 0.0,
        max = 200.0,
        default = 100.0,
        hard_min = 0.0,
        unit = Percent
    )]
    pub source_speed: f32,

    /// How much there is to burn where the gas starts. Fuel that is hot burns,
    /// which heats the gas, swells it and gives off smoke.
    #[slider(
        label = "Fuel",
        min = 0.0,
        max = 400.0,
        default = 90.0,
        hard_min = 0.0,
        unit = Percent
    )]
    pub fuel: f32,

    #[slider(
        label = "Flame length",
        min = 5.0,
        max = 400.0,
        default = 70.0,
        hard_min = 0.0,
        unit = Percent
    )]
    pub flame_length: f32,

    #[slider(
        label = "Burn speed",
        min = 0.0,
        max = 300.0,
        default = 100.0,
        hard_min = 0.0,
        unit = Percent
    )]
    pub burn_speed: f32,

    #[slider(
        label = "Expansion",
        min = 0.0,
        max = 600.0,
        default = 60.0,
        hard_min = 0.0,
        unit = Percent
    )]
    pub expansion: f32,

    #[slider(
        label = "Soot",
        min = 0.0,
        max = 200.0,
        default = 2.0,
        hard_min = 0.0,
        unit = Percent
    )]
    pub soot: f32,

    /// How hard heat pushes the gas up. Below nought it sinks.
    #[slider(
        label = "Buoyancy",
        min = -100.0,
        max = 200.0,
        default = 130.0,
        unit = Percent
    )]
    pub buoyancy: f32,

    #[slider(
        label = "Smoke weight",
        min = -100.0,
        max = 400.0,
        default = 5.0,
        unit = Percent
    )]
    pub smoke_weight: f32,

    #[slider(
        label = "Turbulence",
        min = 0.0,
        max = 100.0,
        default = 45.0,
        hard_min = 0.0,
        unit = Percent
    )]
    pub turbulence: f32,

    #[slider(
        label = "Turbulence size",
        min = 2.0,
        max = 60.0,
        default = 14.0,
        hard_min = 1.0,
        unit = Percent
    )]
    pub turbulence_size: f32,

    #[slider(
        label = "Turbulence speed",
        min = 0.0,
        max = 300.0,
        default = 100.0,
        hard_min = 0.0,
        unit = Percent
    )]
    pub turbulence_speed: f32,

    #[slider(
        label = "Fine swirls",
        min = 0.0,
        max = 100.0,
        default = 35.0,
        hard_min = 0.0,
        unit = Percent
    )]
    pub swirls: f32,

    #[slider(
        label = "Vorticity",
        min = 0.0,
        max = 100.0,
        default = 35.0,
        hard_min = 0.0,
        unit = Percent
    )]
    pub vorticity: f32,

    #[slider(
        label = "Dissipation",
        min = 0.0,
        max = 100.0,
        default = 40.0,
        hard_min = 0.0,
        unit = Percent
    )]
    pub dissipation: f32,

    /// The speed the air moves at along the box's width, comp pixels a second.
    #[slider(label = "Wind x", min = -1000.0, max = 1000.0, default = 0.0, unit = Raw)]
    pub wind_across: f32,

    #[slider(label = "Wind y", min = -1000.0, max = 1000.0, default = 0.0, unit = Raw)]
    pub wind_vertical: f32,

    #[slider(label = "Wind z", min = -1000.0, max = 1000.0, default = 0.0, unit = Raw)]
    pub wind_depth: f32,

    #[slider(
        label = "Gusts",
        min = 0.0,
        max = 1000.0,
        default = 0.0,
        hard_min = 0.0,
        unit = Raw
    )]
    pub gusts: f32,

    /// Moving the box leaves the gas behind in the comp. Off, the gas rides in
    /// the box.
    #[toggle(label = "Trail", default = false)]
    pub trail: bool,

    /// A layer the gas goes round. Unset, nothing is in its way but the floor.
    #[layer(label = "Collide with", self_default = false)]
    pub collide_with: bool,

    #[toggle(label = "All 3D layers", default = false)]
    pub collide_all: bool,

    #[colour(label = "Smoke colour", default = [0.18, 0.18, 0.19, 1.0], max = 4.0)]
    pub smoke_colour: [f32; 4],

    #[slider(
        label = "Thickness",
        min = 0.0,
        max = 400.0,
        default = 100.0,
        hard_min = 0.0,
        unit = Percent
    )]
    pub thickness: f32,

    #[slider(
        label = "Detail",
        min = 0.0,
        max = 200.0,
        default = 100.0,
        hard_min = 0.0,
        unit = Percent
    )]
    pub detail: f32,

    #[slider(
        label = "Detail size",
        min = 20.0,
        max = 300.0,
        default = 100.0,
        hard_min = 5.0,
        unit = Percent
    )]
    pub detail_size: f32,

    #[slider(
        label = "Shadow strength",
        min = 0.0,
        max = 100.0,
        default = 100.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub shadow_strength: f32,

    #[slider(
        label = "Forward scatter",
        min = 0.0,
        max = 90.0,
        default = 55.0,
        hard_min = -90.0,
        hard_max = 90.0,
        unit = Percent
    )]
    pub forward_scatter: f32,

    #[slider(
        label = "Light bleed",
        min = 0.0,
        max = 100.0,
        default = 60.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub light_bleed: f32,

    #[slider(
        label = "Fill light",
        min = 0.0,
        max = 100.0,
        default = 15.0,
        hard_min = 0.0,
        unit = Percent
    )]
    pub fill_light: f32,

    /// How much light hot gas gives. Nought is no flames.
    #[slider(
        label = "Fire brightness",
        min = 0.0,
        max = 500.0,
        default = 100.0,
        hard_min = 0.0,
        unit = Percent
    )]
    pub fire_brightness: f32,

    #[colour(label = "Fire colour", default = [1.0, 0.13, 0.006, 1.0], max = 16.0)]
    pub fire_colour: [f32; 4],

    #[colour(label = "Fire core", default = [1.0, 0.3, 0.05, 1.0], max = 16.0)]
    pub fire_core: [f32; 4],

    #[slider(
        label = "Flame start",
        min = 0.0,
        max = 100.0,
        default = 30.0,
        hard_min = 0.0,
        unit = Percent
    )]
    pub flame_start: f32,

    #[slider(
        label = "Flame contrast",
        min = 20.0,
        max = 200.0,
        default = 100.0,
        hard_min = 10.0,
        hard_max = 400.0,
        unit = Percent
    )]
    pub flame_contrast: f32,

    #[slider(
        label = "White-hot cores",
        min = 0.0,
        max = 100.0,
        default = 100.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub white_hot: f32,

    #[slider(
        label = "Light from fire",
        min = 0.0,
        max = 400.0,
        default = 100.0,
        hard_min = 0.0,
        unit = Percent
    )]
    pub fire_light: f32,

    #[slider(
        label = "Base glow",
        min = 0.0,
        max = 200.0,
        default = 0.0,
        hard_min = 0.0,
        unit = Percent
    )]
    pub base_glow: f32,

    #[colour(label = "Base colour", default = [0.05, 0.2, 1.0, 1.0], max = 16.0)]
    pub base_colour: [f32; 4],

    /// How many embers a second fly off the hottest gas.
    #[slider(
        label = "Embers",
        min = 0.0,
        max = 1000.0,
        default = 70.0,
        hard_min = 0.0,
        hard_max = 5000.0,
        unit = Raw
    )]
    pub embers: f32,

    #[slider(
        label = "Ember life",
        min = 0.1,
        max = 6.0,
        default = 2.0,
        hard_min = 0.05,
        hard_max = 30.0,
        unit = Seconds
    )]
    pub ember_life: f32,

    #[slider(
        label = "Ember size",
        min = 1.0,
        max = 20.0,
        default = 4.0,
        hard_min = 0.0,
        unit = Px
    )]
    pub ember_size: f32,

    #[slider(
        label = "Ember brightness",
        min = 0.0,
        max = 400.0,
        default = 100.0,
        hard_min = 0.0,
        unit = Percent
    )]
    pub ember_brightness: f32,

    #[slider(
        label = "Ember flutter",
        min = 0.0,
        max = 200.0,
        default = 50.0,
        hard_min = 0.0,
        unit = Percent
    )]
    pub ember_flutter: f32,
}

/// Smoke's behaviour. What it draws needs the camera and the comp's lights, so
/// it has no CPU reference through the trait.
pub struct SmokeDef;

impl EffectDef for SmokeDef {
    fn schema(&self) -> &'static EffectSchema {
        &<Smoke as EffectMetadata>::SCHEMA
    }

    fn presets(&self) -> &'static [crate::fx::presets::EffectPreset] {
        presets::PRESETS
    }

    /// It draws no picture of its own: the comp's volumetric walk does.
    fn is_image_op(&self) -> bool {
        false
    }

    /// These rows are read for where those layers are, never for a picture.
    fn shape_inputs(&self) -> &'static [&'static str] {
        &["emit_layer", "collide_with"]
    }

    fn resolve_derived(&self, _cx: &ResolveCx<'_>, _push: &mut dyn FnMut(ParamId, Value)) {}
}

/// Rows that only change how smoke is drawn, so a change to them keeps every
/// state and bake. A row not named here renames the walk, which is the safe way
/// round for a new one.
pub const LOOK_ROWS: &[&str] = &[
    "smoke_colour",
    "thickness",
    "detail",
    "detail_size",
    "shadow_strength",
    "forward_scatter",
    "light_bleed",
    "fill_light",
    "fire_brightness",
    "fire_colour",
    "fire_core",
    "flame_start",
    "flame_contrast",
    "white_hot",
    "fire_light",
    "base_glow",
    "base_colour",
    "ember_size",
    "ember_brightness",
    "simulate",
];

#[must_use]
pub fn bakes_a_walk(match_name: &str) -> bool {
    matches!(match_name, "bake_points" | "particulate" | MATCH_NAME)
}

#[must_use]
pub fn is_smoke(e: &EffectInstance) -> bool {
    e.enabled && e.effect.match_name == MATCH_NAME
}

#[must_use]
pub fn on_layer(layer: &Layer) -> Option<&EffectInstance> {
    if !layer.switches.three_d || !layer.switches.fx {
        return None;
    }
    layer.effects.iter().find(|e| is_smoke(e))
}

/// Whether `l` stops the comp it's in being spliced into its parent: an adjustment
/// layer works on the comp beneath it, and a box of smoke draws in its comp's walk.
#[must_use]
pub fn keeps_own_comp(l: &Layer) -> bool {
    (l.is_adjustment()
        && (l.blend != crate::model::BlendMode::Normal
            || (l.switches.fx && l.effects.iter().any(|e| e.enabled))))
        || on_layer(l).is_some()
        || crate::fx::effects::cloud::on_layer(l).is_some()
}

#[must_use]
pub fn for_volume() -> Option<EffectInstance> {
    let mut e = crate::fx::builtins::instantiate(MATCH_NAME)?;
    let simulate = e.params.iter_mut().find(|p| p.id == "simulate")?;
    simulate.value = EffectValue::Bool(false);
    // A file's gas fills more of its box than a walk's, and its flames too.
    for (id, v) in [("density", 7.5), ("fire_brightness", 10.0)] {
        let row = e.params.iter_mut().find(|p| p.id == id)?;
        row.value = EffectValue::Float(crate::anim::Property::fixed(v));
    }
    Some(e)
}

/// A layer's box before its Scale: its picture's width and height, or the comp's
/// where it has none, and as deep as the shorter of the two.
#[must_use]
pub fn box_size(doc: &Document, comp: &Composition, layer: &Layer) -> [f32; 3] {
    let (w, h) = match &layer.kind {
        LayerKind::Solid { def } => doc
            .solid(*def)
            .map_or((comp.width, comp.height), |s| (s.width, s.height)),
        _ => (comp.width, comp.height),
    };
    let (w, h) = (w as f32, h as f32);
    [w, h, w.min(h)]
}

/// A box's grid: how many cells each way, and how wide a cell is in comp pixels
/// at the layer's first frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Grid {
    pub cells: [u32; 3],
    pub cell_px: f32,
}

const FEWEST_CELLS: u32 = 4;

/// `e`'s grid on `layer`. Scale after the first frame stretches the box and
/// leaves the grid alone.
#[must_use]
pub fn grid(doc: &Document, comp: &Composition, layer: &Layer, e: &EffectInstance) -> Grid {
    let t = &layer.transform;
    let size = box_size(doc, comp, layer);
    let scale =
        [&t.scale_x, &t.scale_y, &t.scale_z].map(|p| (p.value_at(0.0).abs() as f32) / 100.0);
    let px = [0, 1, 2].map(|k| (size[k] * scale[k]).max(1.0));
    let longest = px[0].max(px[1]).max(px[2]);
    let code = match e.param("resolution") {
        Some(EffectValue::Choice(c)) => *c as usize,
        _ => 3,
    };
    let res = RESOLUTIONS[code.min(RESOLUTIONS.len() - 1)];
    let air = res as f32 * 0.5;
    Grid {
        cells: px.map(|v| ((v / longest * air).round() as u32).max(FEWEST_CELLS) * 2),
        cell_px: longest / res as f32,
    }
}

/// What `inst` on layer `owner` goes round: what its Collision rows name, but
/// never another box of smoke, which is only gas.
pub fn solid_layers<'a>(
    comp: &'a Composition,
    inst: &EffectInstance,
    owner: uuid::Uuid,
) -> impl Iterator<Item = &'a Layer> {
    crate::fx::points::stepped::sim::hit_layers(comp, inst, owner).filter(|l| on_layer(l).is_none())
}

#[must_use]
pub fn emit_layer<'a>(comp: &'a Composition, e: &EffectInstance) -> Option<&'a Layer> {
    if !matches!(e.param("emit_from"), Some(EffectValue::Choice(1 | 2))) {
        return None;
    }
    let named = e.layer_ref("emit_layer")?;
    comp.layers.iter().find(|l| l.id == named)
}

/// Everything a walk reads, as one name: its kept states and its bake are found
/// by it. What only changes how it looks is left out, and so is the box's place,
/// since the gas lives in the box, so moving a box draws again rather than walks
/// again. What it emits from is what ties it to the rest of the comp.
#[must_use]
pub fn definition(
    doc: &Document,
    comp: &Composition,
    layer: &Layer,
    inst: &EffectInstance,
) -> [u8; 32] {
    use crate::fx::points::stepped::sim::{feed_expressed, feed_place, feed_shape};
    let mut h = blake3::Hasher::new_derive_key("lumit smoke walk 6");
    crate::feed_json::feed_json(&mut h, &comp.frame_rate);
    let g = grid(doc, comp, layer, inst);
    for c in g.cells {
        h.update(&c.to_le_bytes());
    }
    h.update(&g.cell_px.to_le_bytes());
    // A Fit to comp model an emitter or solid reads goes by the comp's size.
    h.update(&comp.width.to_le_bytes());
    h.update(&comp.height.to_le_bytes());
    for p in inst
        .params
        .iter()
        .filter(|p| !LOOK_ROWS.contains(&p.id.as_str()))
    {
        crate::feed_json::feed_json(&mut h, p);
    }
    crate::feed_json::feed_json(&mut h, &layer.start_offset);
    // A wire into any of its rows, and what feeds it.
    crate::feed_json::feed_json(&mut h, &layer.graph);
    let mut placed = feed_shape(doc, layer, &mut h);
    let mut hits = solid_layers(comp, inst, layer.id).peekable();
    let trails = matches!(inst.param("trail"), Some(EffectValue::Bool(true)));
    if hits.peek().is_some() || trails {
        placed |= feed_place(comp, layer, &mut h);
    }
    for l in hits {
        placed |= feed_shape(doc, l, &mut h);
        placed |= feed_place(comp, l, &mut h);
    }
    if let Some(source) = emit_layer(comp, inst) {
        placed |= feed_place(comp, layer, &mut h);
        placed |= feed_shape(doc, source, &mut h);
        placed |= feed_place(comp, source, &mut h);
        for e in source
            .effects
            .iter()
            .filter(|e| e.enabled && e.effect.match_name == "particulate")
        {
            h.update(&crate::fx::points::stepped::sim::definition(
                doc, comp, source, e,
            ));
        }
    }
    feed_expressed((doc, comp), layer, inst, (LOOK_ROWS, placed), &mut h);
    *h.finalize().as_bytes()
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests;
