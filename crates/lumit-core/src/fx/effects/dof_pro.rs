//! Depth of field pro: depth of field from a real lens.
//!
//! The lens is one of the bundled prescriptions, or one kept in the effect
//! (see [`crate::fx::lens`]). [`crate::fx::lens_blur`] traces it into a table
//! of out-of-focus shapes. The frame reads a distance from the Depth row, turns
//! it into how far that point's image lands from the sensor, and blurs each
//! pixel with the shape the lens gives there.
//!
//! The Depth row reads metres from a precomp with 3D layers in it (its Scene
//! depth) or a Depth wire, and any other layer as a grey depth pass placed
//! between Nearest and Farthest. Unset, every pixel sits at the far distance,
//! so the effect can be dropped on footage to defocus it with a lens's
//! character. The Matte is the ordinary one, a mask for the whole effect.
//!
//! In a node graph the Depth view hands on the metres it used, and Focus
//! distance, F-stop and Glass curvature hand out how it is set, so the other
//! lens effects can follow it.

use crate::fx::optics::aperture::Aperture;
use crate::fx::presets::{EffectPreset, PresetValue};
use crate::fx::{
    builtins::CHANNEL_OPTIONS, lens_blur, params::Value, registry::DriverCx, registry::EffectDef,
    registry::EffectMetadata, registry::Signature, schema::EffectSchema, schema::EnabledCond,
    schema::EnabledWhen, schema::ParamGroup, schema::Port, schema::PortType,
};
use lumit_fx_macros::Effect;

pub const DOF_PRO_GROUPS: &[ParamGroup] = &[
    ParamGroup {
        label: "Iris",
        params: &[
            "blades",
            "roundness",
            "round_stops",
            "rotation",
            "shape",
            "aperture",
            "wear",
            "obstruction",
            "rim",
            "onion_strength",
            "onion_count",
            "interior_dust",
            "fibres",
            "cats_eye",
            "squeeze",
            "hood",
        ],
        collapsed: true,
        visible_when: None,
        visible_when_lens_elements: None,
    },
    ParamGroup {
        label: "Highlights",
        params: &["threshold", "boost"],
        collapsed: true,
        visible_when: None,
        visible_when_lens_elements: None,
    },
    ParamGroup {
        label: "Depth map",
        params: &["near_m", "far_m", "depth_from_point"],
        collapsed: true,
        visible_when: None,
        visible_when_lens_elements: None,
    },
    ParamGroup {
        label: "Depth repair",
        params: &["edge_fix", "edge_mode", "despeckle"],
        collapsed: true,
        visible_when: None,
        visible_when_lens_elements: None,
    },
];

pub const DOF_PRO_ENABLED_WHEN: &[EnabledWhen] = &[
    EnabledWhen {
        param: "focus_m",
        on: "use_focus_point",
        cond: EnabledCond::BoolIs(false),
    },
    EnabledWhen {
        param: "focus_point_x",
        on: "use_focus_point",
        cond: EnabledCond::BoolIs(true),
    },
    EnabledWhen {
        param: "focus_point_y",
        on: "use_focus_point",
        cond: EnabledCond::BoolIs(true),
    },
    EnabledWhen {
        param: "use_focus_point",
        on: "depth",
        cond: EnabledCond::Or("use_focus_point", &EnabledCond::LayerSet),
    },
    EnabledWhen {
        param: "depth_channel",
        on: "depth",
        cond: EnabledCond::LayerSet,
    },
    EnabledWhen {
        param: "near_m",
        on: "depth",
        cond: EnabledCond::LayerSet,
    },
    EnabledWhen {
        param: "depth_is",
        on: "depth",
        cond: EnabledCond::LayerSet,
    },
    EnabledWhen {
        param: "depth_invert",
        on: "depth_is",
        cond: EnabledCond::ChoiceIs(DEPTH_AUTO),
    },
    EnabledWhen {
        param: "depth_from_point",
        on: "depth",
        cond: EnabledCond::LayerSet,
    },
    EnabledWhen {
        param: "edge_fix",
        on: "depth",
        cond: EnabledCond::LayerSet,
    },
    EnabledWhen {
        param: "edge_mode",
        on: "depth",
        cond: EnabledCond::LayerSet,
    },
    EnabledWhen {
        param: "despeckle",
        on: "depth",
        cond: EnabledCond::LayerSet,
    },
    EnabledWhen {
        param: "focus_range",
        on: "method",
        cond: EnabledCond::ChoiceIs(METHOD_SHAPES),
    },
    EnabledWhen {
        param: "near_blur",
        on: "method",
        cond: EnabledCond::ChoiceIs(METHOD_SHAPES),
    },
    EnabledWhen {
        param: "far_blur",
        on: "method",
        cond: EnabledCond::ChoiceIs(METHOD_SHAPES),
    },
    EnabledWhen {
        param: "max_blur",
        on: "method",
        cond: EnabledCond::ChoiceIs(METHOD_SHAPES),
    },
    EnabledWhen {
        param: "field_curvature",
        on: "method",
        cond: EnabledCond::ChoiceIs(METHOD_SHAPES),
    },
    EnabledWhen {
        param: "range_edge",
        on: "method",
        cond: EnabledCond::ChoiceIs(METHOD_SHAPES),
    },
    EnabledWhen {
        param: "flat_middle",
        on: "method",
        cond: EnabledCond::ChoiceIs(METHOD_SHAPES),
    },
    EnabledWhen {
        param: "tilt",
        on: "method",
        cond: EnabledCond::ChoiceIs(METHOD_SHAPES),
    },
    EnabledWhen {
        param: "swing",
        on: "method",
        cond: EnabledCond::ChoiceIs(METHOD_SHAPES),
    },
    EnabledWhen {
        param: "focal_mm",
        on: "at_focal",
        cond: EnabledCond::BoolIs(true),
    },
    EnabledWhen {
        param: "miniature",
        on: "method",
        cond: EnabledCond::ChoiceIs(METHOD_SHAPES),
    },
    EnabledWhen {
        param: "rays",
        on: "method",
        cond: EnabledCond::ChoiceIs(METHOD_RAYS),
    },
    // Rays meet the depth where the lens sends them, so there is no blur to
    // scale after the optics.
    EnabledWhen {
        param: "size",
        on: "method",
        cond: EnabledCond::ChoiceIs(METHOD_SHAPES),
    },
    EnabledWhen {
        param: "quality",
        on: "method",
        cond: EnabledCond::ChoiceIs(METHOD_SHAPES),
    },
    shapes("shape"),
    shapes("aperture"),
    shapes("wear"),
    shapes("obstruction"),
    shapes("rim"),
    shapes("onion_strength"),
    shapes("onion_count"),
    shapes("interior_dust"),
    shapes("fibres"),
    shapes("cats_eye"),
    shapes("squeeze"),
    shapes("hood"),
];

const fn shapes(param: &'static str) -> EnabledWhen {
    EnabledWhen {
        param,
        on: "method",
        cond: EnabledCond::ChoiceIs(METHOD_SHAPES),
    }
}

pub const METHOD_SHAPES: u32 = 0;
pub const METHOD_RAYS: u32 = 1;
pub const DEPTH_AUTO: u32 = 0;

#[derive(Debug, Clone, Copy, PartialEq, Effect)]
#[effect(
    match_name = "dof_pro",
    label = "Depth of field pro",
    version = 3,
    category = BlurSharpen,
    cost = Heavy,
    roi = PaddedPx(1024.0), // lens_blur::MAX_SPAN_PX
    premultiplied = true,
    groups = DOF_PRO_GROUPS,
    enabled_when = DOF_PRO_ENABLED_WHEN,
)]
pub struct DofPro {
    /// How far away each pixel is: metres from a 3D precomp or a Depth wire,
    /// otherwise a grey depth pass, 0 the nearest and 1 the farthest. Decided
    /// by the render, so always `false` here.
    #[layer(label = "Depth", self_default = false)]
    pub depth: bool,

    #[choice(
        options = ["Auto", "Metres", "White far", "White near", "1 over distance"],
        default = 0
    )]
    pub depth_is: u32,

    /// Which channel of a depth pass is read. Metres ignore it.
    #[choice(options = *CHANNEL_OPTIONS, default = 0)]
    pub depth_channel: u32,

    /// Reads a depth pass the other way up. Metres ignore it.
    #[toggle(label = "Invert", default = false)]
    pub depth_invert: bool,

    /// Lens shapes spreads each pixel by the shape the lens traces for it.
    /// Ray traced follows rays from each pixel back through the lens to
    /// whatever the depth puts in their way.
    #[choice(options = ["Lens shapes", "Ray traced"], default = 0)]
    pub method: u32,

    /// Rays per pixel for Ray traced, shared out over red, green and blue.
    /// The same count draws the Viewer and the export.
    #[counter(min = 3, max = 1024, default = 96, hard_min = 3, hard_max = 16384, unit = Raw)]
    pub rays: i32,

    #[choice(options = ["Full", "Half", "Draft"], default = 0)]
    pub quality: u32,

    #[toggle(label = "Ignore camera lens", default = false)]
    pub ignore_camera: bool,

    /// The bundled lens. A lens kept in the effect wins over it.
    #[choice(
        label = "Lens",
        options = crate::fx::lens_library::LENS_OPTIONS,
        default = 17
    )]
    pub lens_model: u32,

    #[action(label = "Edit lens…")]
    pub edit_lens: (),

    #[toggle(label = "Scale to focal length", default = false)]
    pub at_focal: bool,

    #[slider(
        label = "Focal length (mm)",
        min = 8.0,
        max = 300.0,
        default = 50.0,
        hard_min = 1.0,
        hard_max = 2000.0,
        unit = Raw
    )]
    pub focal_mm: f32,

    /// The working f-stop. It cannot open wider than the lens does.
    #[slider(
        label = "F-stop",
        min = 0.95,
        max = 22.0,
        default = 1.4,
        hard_min = 0.7,
        hard_max = 32.0,
        unit = Raw
    )]
    pub fstop: f32,

    /// Where the lens is focused, metres.
    #[slider(
        label = "Focus distance (m)",
        min = 0.3,
        max = 100.0,
        default = 3.0,
        hard_min = 0.05,
        unit = Raw
    )]
    pub focus_m: f32,

    #[toggle(default = false)]
    pub use_focus_point: bool,

    #[slider(min = 0.0, max = 3840.0, default = 960.0, unit = Px)]
    pub focus_point_x: f32,

    #[slider(min = 0.0, max = 2160.0, default = 540.0, unit = Px)]
    pub focus_point_y: f32,

    #[slider(
        label = "Focus range (m)",
        min = 0.0,
        max = 10.0,
        default = 0.0,
        hard_min = 0.0,
        unit = Raw
    )]
    pub focus_range: f32,

    #[toggle(label = "Blur from range edge", default = false)]
    pub range_edge: bool,

    /// The sensor the frame was shot on. A smaller one sees less of the lens,
    /// so the frame's edge has less of its edge character, and blurs less.
    #[choice(
        options = ["Full frame", "Super 35", "APS-C", "Micro Four Thirds"],
        default = 0
    )]
    pub sensor: u32,

    /// Scales every blur after the optics, 1 being the lens as it is.
    #[slider(
        label = "Blur size",
        min = 0.0,
        max = 4.0,
        default = 1.0,
        hard_min = 0.0,
        hard_max = 16.0,
        unit = Raw
    )]
    pub size: f32,

    #[slider(min = 0.0, max = 4.0, default = 1.0, hard_min = 0.0, hard_max = 16.0, unit = Raw)]
    pub near_blur: f32,

    #[slider(min = 0.0, max = 4.0, default = 1.0, hard_min = 0.0, hard_max = 16.0, unit = Raw)]
    pub far_blur: f32,

    #[slider(
        label = "Max blur radius",
        min = 1.0,
        max = 1024.0,
        default = 256.0,
        hard_min = 0.0,
        hard_max = 1024.0,
        unit = Px
    )]
    pub max_blur: f32,

    #[slider(min = -1.0, max = 1.0, default = 0.0, hard_min = -4.0, hard_max = 4.0, unit = Raw)]
    pub field_curvature: f32,

    #[slider(min = 0.0, max = 90.0, default = 0.0, hard_min = 0.0, hard_max = 95.0, unit = Percent)]
    pub flat_middle: f32,

    #[slider(min = -10.0, max = 10.0, default = 0.0, hard_min = -60.0, hard_max = 60.0, unit = Degrees)]
    pub tilt: f32,

    #[slider(min = -10.0, max = 10.0, default = 0.0, hard_min = -60.0, hard_max = 60.0, unit = Degrees)]
    pub swing: f32,

    #[slider(
        label = "Miniature scale",
        min = 1.0,
        max = 50.0,
        default = 1.0,
        hard_min = 0.01,
        hard_max = 1000.0,
        unit = Raw
    )]
    pub miniature: f32,

    /// How much the glass splits colour: 0 none, 1 as designed.
    #[slider(
        label = "Colour fringing",
        min = 0.0,
        max = 3.0,
        default = 1.0,
        hard_min = 0.0,
        hard_max = 10.0,
        unit = Raw
    )]
    pub fringing: f32,

    /// Smears and specks on the front glass, seen inside the out-of-focus
    /// highlights.
    #[slider(min = 0.0, max = 1.0, default = 0.0, hard_min = 0.0, hard_max = 1.0, unit = Raw)]
    pub glass_dirt: f32,

    #[counter(min = 3, max = 16, default = 9, hard_min = 3, hard_max = 16, unit = Raw)]
    pub blades: i32,

    /// 0 is the blade polygon, 1 a circle.
    #[slider(min = 0.0, max = 1.0, default = 0.6, hard_min = 0.0, hard_max = 1.0, unit = Raw)]
    pub roundness: f32,

    #[slider(
        label = "Round for (stops)",
        min = 0.0,
        max = 8.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 16.0,
        unit = Raw
    )]
    pub round_stops: f32,

    #[dial(default = 0.0, step = 15.0)]
    pub rotation: f32,

    #[choice(options = ["Iris", "Round", "Star"], default = 0)]
    pub shape: u32,

    #[layer(label = "Aperture", self_default = false)]
    pub aperture: bool,

    #[slider(min = 0.0, max = 1.0, default = 0.0, hard_min = 0.0, hard_max = 1.0, unit = Raw)]
    pub wear: f32,

    #[slider(min = 0.0, max = 0.9, default = 0.0, hard_min = 0.0, hard_max = 0.95, unit = Raw)]
    pub obstruction: f32,

    #[slider(min = -1.0, max = 1.0, default = 0.0, hard_min = -1.0, hard_max = 1.0, unit = Raw)]
    pub rim: f32,

    #[slider(min = 0.0, max = 1.0, default = 0.0, hard_min = 0.0, hard_max = 2.0, unit = Raw)]
    pub onion_strength: f32,

    #[counter(min = 1, max = 24, default = 8, hard_min = 1, hard_max = 64, unit = Raw)]
    pub onion_count: i32,

    #[slider(min = 0.0, max = 1.0, default = 0.0, hard_min = 0.0, hard_max = 1.0, unit = Raw)]
    pub interior_dust: f32,

    #[slider(min = 0.0, max = 1.0, default = 0.0, hard_min = 0.0, hard_max = 1.0, unit = Raw)]
    pub fibres: f32,

    #[slider(label = "Cat's eye", min = 0.0, max = 2.0, default = 1.0, hard_min = 0.0, hard_max = 4.0, unit = Raw)]
    pub cats_eye: f32,

    #[slider(min = 1.0, max = 2.0, default = 1.0, hard_min = 1.0, hard_max = 4.0, unit = Raw)]
    pub squeeze: f32,

    #[slider(min = 0.0, max = 1.0, default = 0.0, hard_min = 0.0, hard_max = 2.0, unit = Raw)]
    pub hood: f32,

    // ---- Highlights ----
    /// Brightness above which a pixel is drawn as its own bokeh shape.
    #[slider(
        label = "Highlight threshold",
        min = 0.0,
        max = 4.0,
        default = 0.9,
        hard_min = 0.0,
        unit = Raw
    )]
    pub threshold: f32,

    /// Multiplies what is above the threshold before the blur. 1 adds nothing.
    #[slider(
        label = "Highlight boost",
        min = 1.0,
        max = 8.0,
        default = 1.0,
        hard_min = 1.0,
        hard_max = 64.0,
        unit = Raw
    )]
    pub boost: f32,

    // ---- Depth map ----
    /// The distance a depth of 0 means, metres.
    #[slider(
        label = "Nearest (m)",
        min = 0.1,
        max = 20.0,
        default = 0.5,
        hard_min = 0.01,
        unit = Raw
    )]
    pub near_m: f32,

    /// The distance a depth of 1 means, metres, and where everything sits
    /// with no depth.
    #[slider(
        label = "Farthest (m)",
        min = 1.0,
        max = 1000.0,
        default = 30.0,
        hard_min = 0.02,
        unit = Raw
    )]
    pub far_m: f32,

    #[toggle(label = "Measured from the camera point", default = false)]
    pub depth_from_point: bool,

    #[slider(min = 0.0, max = 32.0, default = 0.0, hard_min = 0.0, hard_max = 32.0, unit = Px)]
    pub edge_fix: f32,

    #[choice(options = ["Depth and colour", "Depth only", "Grow"], default = 0)]
    pub edge_mode: u32,

    #[toggle(default = false)]
    pub despeckle: bool,

    /// Final draws the blur. Depth draws the metres the blur used.
    #[choice(options = ["Final", "Depth"], default = 0)]
    pub display: u32,

    /// Stripes over what blurs less than a pixel, as Depth of field's are.
    #[toggle(default = false)]
    pub zebra: bool,

    #[slider(
        min = 0.0,
        max = 100.0,
        default = 100.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub mix: f32,
}

/// Where the lens is focused, in metres, and its f-stop, for the other lens
/// effects to follow.
pub const LENS_OUT: &[Port] = &[
    Port::new("focus_out", "Focus distance (m)", PortType::Number),
    Port::new("fstop_out", "F-stop", PortType::Number),
    Port::new("curvature_out", "Glass curvature", PortType::Number),
];

impl DofPro {
    pub fn bake_inputs(&self, w: u32, h: u32) -> lens_blur::BokehLens {
        lens_blur::BokehLens {
            lens: self.lens_model,
            fstop: self.fstop.max(0.5),
            blades: self.blades.clamp(3, 16) as u32,
            roundness: self.roundness.clamp(0.0, 1.0),
            fringing: self.fringing.max(0.0),
            glass_dirt: self.glass_dirt.clamp(0.0, 1.0),
            sensor_w_mm: self.sensor_w_mm(),
            aspect: h as f32 / w.max(1) as f32,
            focal_mm: if self.at_focal {
                self.focal_mm.clamp(1.0, 2000.0)
            } else {
                0.0
            },
            aperture: Aperture {
                shape: self.shape.min(2),
                wear: self.wear.clamp(0.0, 1.0),
                obstruction: self.obstruction.clamp(0.0, 0.95),
                onion_count: self.onion_count.clamp(1, 64) as f32,
                onion_strength: self.onion_strength.clamp(0.0, 2.0),
                rim: self.rim.clamp(-1.0, 1.0),
                interior_dust: self.interior_dust.clamp(0.0, 1.0),
                fibres: self.fibres.clamp(0.0, 1.0),
                hood: self.hood.clamp(0.0, 2.0),
                round_stops: self.round_stops.clamp(0.0, 16.0),
            },
        }
    }

    pub const DERIVED_SENSOR_MM: crate::fx::params::ParamId =
        crate::fx::params::ParamId::new("derived.sensor_mm");

    pub fn sensor_in(p: crate::fx::params::Params<'_>) -> f32 {
        p.float(Self::DERIVED_SENSOR_MM, Self::read(p).sensor_w_mm())
    }

    pub fn sensor_w_mm(&self) -> f32 {
        lens_blur::SENSOR_WIDTHS_MM
            [(self.sensor as usize).min(lens_blur::SENSOR_WIDTHS_MM.len() - 1)]
    }
}

pub struct DofProDef;

impl EffectDef for DofProDef {
    fn follows_lens(
        &self,
        _: &crate::model::EffectInstance,
    ) -> &'static [(&'static str, crate::fx::optics::state::LensRole)] {
        use crate::fx::optics::state::LensRole as R;
        &[
            ("lens_model", R::Lens),
            ("fstop", R::FStop),
            ("focus_m", R::FocusM),
            ("focal_mm", R::FocalMm),
            ("sensor", R::Sensor(&lens_blur::SENSOR_WIDTHS_MM)),
            ("squeeze", R::BokehSqueeze),
            ("blades", R::Blades),
            ("roundness", R::Roundness),
            ("round_stops", R::RoundStops),
            ("rotation", R::IrisRotation),
            ("wear", R::Wear),
        ]
    }

    fn schema(&self) -> &'static EffectSchema {
        &<DofPro as EffectMetadata>::SCHEMA
    }

    fn presets(&self) -> &'static [EffectPreset] {
        use PresetValue::{Float, Keys};
        &[
            EffectPreset {
                name: "Pull into focus",
                values: &[
                    ("focus_m", Float(0.5)),
                    ("far_blur", Keys(&[(0.0, 1.0), (1.0, 0.0)])),
                ],
                scope: None,
            },
            EffectPreset {
                name: "Pull out of focus",
                values: &[
                    ("focus_m", Float(0.5)),
                    ("far_blur", Keys(&[(0.0, 0.0), (1.0, 1.0)])),
                ],
                scope: None,
            },
        ]
    }

    fn view(&self) -> Option<&'static str> {
        Some("display")
    }

    fn view_types(&self) -> &'static [PortType] {
        &[PortType::Image, PortType::Depth]
    }

    fn depth_inputs(&self) -> &'static [&'static str] {
        &["depth"]
    }

    fn rows_without_socket(&self) -> &'static [&'static str] {
        &["aperture"]
    }

    fn depth_takes_a_pass(&self) -> bool {
        true
    }

    fn traces_scene(&self, inst: &crate::model::EffectInstance) -> bool {
        matches!(
            inst.param("method"),
            Some(crate::model::EffectValue::Choice(METHOD_RAYS))
        )
    }

    fn signature(&self) -> Signature {
        Signature::Image {
            inputs: &[],
            extra: LENS_OUT,
        }
    }

    fn resolve_derived(
        &self,
        cx: &crate::fx::registry::ResolveCx<'_>,
        push: &mut dyn FnMut(crate::fx::params::ParamId, Value),
    ) {
        if let Some(mm) = crate::fx::optics::state::sensor_mm(cx.inst, &cx.context) {
            push(DofPro::DERIVED_SENSOR_MM, Value::Float(mm));
        }
    }

    fn eval_driver(&self, cx: &DriverCx<'_>, push: &mut dyn FnMut(&'static str, Value)) {
        let e = DofPro::read(cx.params);
        push("focus_out", Value::Float(e.focus_m));
        push("fstop_out", Value::Float(e.fstop));
        let comp = cx.context.comp.and_then(|id| cx.context.document.comp(id));
        let camera =
            comp.and_then(|c| crate::fx::optics::state::camera_lens_text(c, cx.context.comp_time));
        let text = match crate::fx::lens::source_at(cx.inst, cx.lt, camera) {
            Some(crate::fx::lens::LensSource::Text(text)) => text,
            _ => crate::fx::lens_flare::coating::lens_entry(e.lens_model)
                .text
                .to_owned(),
        };
        push(
            "curvature_out",
            Value::Float(crate::fx::lens::front_curvature(&text)),
        );
    }
}
