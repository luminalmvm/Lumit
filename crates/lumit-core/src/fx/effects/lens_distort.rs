//! Lens distort (docs/08 §3.42): barrel and pincushion, described by the
//! frame's field of view — AE's Optics Compensation (docs/11 seed table).
//!
//! **In plain terms.** A wide lens bends straight lines. This adds that bend, or
//! takes it away. Field of view is the number a lens actually has: at
//! Orientation Horizontal, 40° means "this frame's width sees 40° of the world",
//! and the wider you say it is, the harder the picture bows. Reverse runs the
//! same maths backwards, so a distort and a reversed distort at the same
//! settings give the picture back.

use crate::fx::{
    cpu, optics::warp, params::Params, registry::EffectDef, registry::EffectMetadata,
    schema::EdgesMode, schema::EffectSchema, schema::EnabledCond, schema::EnabledWhen,
    schema::ParamGroup,
};
use lumit_fx_macros::Effect;

#[derive(Debug, Clone, Copy, PartialEq, Effect)]
#[effect(
    match_name = "lens_distort",
    label = "Lens distort",
    version = 1,
    category = Distortion,
    groups = LENS_DISTORT_GROUPS,
    enabled_when = LENS_DISTORT_ENABLED_WHEN,
    // One tangent (or arc tangent) and one bilinear tap a pixel. §1.6 usually
    // forbids per-pixel trigonometry; §3.42 records why it cannot be lifted out
    // here and what the oracle does about it.
    cost = Moderate,
    // A strong bend pulls the corners in from well outside the frame.
    roi = FullFrame,
    premultiplied = true,
    // The matte scales the displacement, inside the kernel (the owner's rule
    // for mattes); the generic strength dissolve does not also run.
    matte = (
        "matte",
        "scales the distortion per pixel, read where the pixel lands: white \
         bends at the full Field of view, grey less, black not at all",
    ),
)]
pub struct LensDistort {
    #[choice(label = "Model", options = ["Field of view", "Coefficients"], default = 0)]
    pub model: u32,

    #[toggle(label = "Ignore camera lens", default = false)]
    pub ignore_camera: bool,

    /// Degrees: the frame's rectilinear field of view, spanning the half-extent
    /// [`orientation`](Self::orientation) picks. 0 is the exact identity (the
    /// kernel short-circuits rather than dividing by a zero tangent); the
    /// default bends visibly, per §1.2.
    #[slider(
        label = "Field of view",
        min = 0.0,
        max = 160.0,
        default = 40.0,
        hard_min = 0.0,
        hard_max = 179.0,
        unit = Degrees
    )]
    pub fov: f32,

    /// Which half-extent the field of view spans, and so how much bend a given
    /// angle produces on a wide frame. Horizontal is AE's default and the one a
    /// lens specification means.
    #[choice(
        label = "Orientation",
        options = ["Horizontal", "Vertical", "Diagonal"],
        default = 0
    )]
    pub orientation: u32,

    /// Off adds the fisheye (barrel — straight lines bow outward); on removes it
    /// (pincushion). The two are exact inverses of one another, not a sign flip
    /// (§3.42).
    #[toggle(label = "Reverse", default = false)]
    pub reverse: bool,

    /// px@comp: the optical centre the bend is about (point parameters are
    /// pixels). The schema default is nominal 1080p centre;
    /// `instantiate_for_raster` centres a fresh instance on the actual comp.
    #[slider(label = "Centre X", min = 0.0, max = 3840.0, default = 960.0, unit = Px)]
    pub centre_x: f32,

    /// px@comp; see [`centre_x`](Self::centre_x).
    #[slider(label = "Centre Y", min = 0.0, max = 2160.0, default = 540.0, unit = Px)]
    pub centre_y: f32,

    /// The reusable Edges control (P3): what a sample that lands outside
    /// the frame reads. None by default — a bend that reaches past the
    /// border has genuinely nothing there, and repeating the border pixel into a
    /// fan reads as a fault.
    #[choice(
        label = "Edges",
        options = *crate::fx::builtins::EDGE_OPTIONS,
        default = 0
    )]
    pub edge: u32,

    #[slider(
        label = "Distortion",
        min = -0.5,
        max = 0.5,
        default = 0.0,
        hard_min = -2.0,
        hard_max = 2.0,
        unit = Raw
    )]
    pub k1: f32,

    #[slider(
        label = "Quartic",
        min = -0.2,
        max = 0.2,
        default = 0.0,
        hard_min = -2.0,
        hard_max = 2.0,
        unit = Raw
    )]
    pub k2: f32,

    #[slider(
        label = "Sixth order",
        min = -0.1,
        max = 0.1,
        default = 0.0,
        hard_min = -2.0,
        hard_max = 2.0,
        unit = Raw
    )]
    pub k3: f32,

    #[slider(
        label = "Decentring 1",
        min = -0.02,
        max = 0.02,
        default = 0.0,
        hard_min = -1.0,
        hard_max = 1.0,
        unit = Raw
    )]
    pub p1: f32,

    #[slider(
        label = "Decentring 2",
        min = -0.02,
        max = 0.02,
        default = 0.0,
        hard_min = -1.0,
        hard_max = 1.0,
        unit = Raw
    )]
    pub p2: f32,

    #[choice(label = "Normalise by", options = ["Half width", "Half diagonal"], default = 0)]
    pub normalise: u32,

    #[slider(min = 1.0, max = 2.0, default = 1.0, hard_min = 1.0, hard_max = 4.0, unit = Raw)]
    pub squeeze: f32,

    #[toggle(label = "Independent vertical", default = false)]
    pub independent_vertical: bool,

    #[slider(
        label = "Vertical distortion",
        min = -0.5,
        max = 0.5,
        default = 0.0,
        hard_min = -2.0,
        hard_max = 2.0,
        unit = Raw
    )]
    pub k1_vertical: f32,

    #[toggle(label = "Fill frame", default = false)]
    pub fill_frame: bool,

    #[slider(
        label = "Fill trim",
        min = 0.5,
        max = 2.0,
        default = 1.0,
        hard_min = 0.1,
        hard_max = 10.0,
        unit = Raw
    )]
    pub fill_trim: f32,

    #[slider(
        label = "Breathing",
        min = -1.0,
        max = 1.0,
        default = 0.0,
        hard_min = -10.0,
        hard_max = 10.0,
        unit = Raw
    )]
    pub breathing: f32,

    #[slider(
        label = "Focus distance (m)",
        min = 0.3,
        max = 100.0,
        default = 3.0,
        hard_min = 0.05,
        unit = Raw
    )]
    pub focus_m: f32,

    #[slider(
        label = "Reference focus (m)",
        min = 0.3,
        max = 100.0,
        default = 3.0,
        hard_min = 0.05,
        unit = Raw
    )]
    pub reference_m: f32,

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

    #[toggle(label = "Stabilise", default = false)]
    pub stabilise: bool,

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

pub const LENS_DISTORT_GROUPS: &[ParamGroup] = &[
    ParamGroup {
        label: "",
        params: &["fov", "orientation"],
        collapsed: false,
        visible_when: Some(("model", &[0])),
        visible_when_lens_elements: None,
    },
    ParamGroup {
        label: "",
        params: &[
            "k1",
            "k2",
            "k3",
            "p1",
            "p2",
            "normalise",
            "squeeze",
            "independent_vertical",
            "k1_vertical",
            "fill_frame",
            "fill_trim",
        ],
        collapsed: false,
        visible_when: Some(("model", &[1])),
        visible_when_lens_elements: None,
    },
    ParamGroup {
        label: "Breathing",
        params: &[
            "breathing",
            "focus_m",
            "reference_m",
            "focal_mm",
            "stabilise",
        ],
        collapsed: true,
        visible_when: Some(("model", &[1])),
        visible_when_lens_elements: None,
    },
];

pub const LENS_DISTORT_ENABLED_WHEN: &[EnabledWhen] = &[
    EnabledWhen {
        param: "k1_vertical",
        on: "independent_vertical",
        cond: EnabledCond::BoolIs(true),
    },
    EnabledWhen {
        param: "fill_trim",
        on: "fill_frame",
        cond: EnabledCond::BoolIs(true),
    },
];

impl LensDistort {
    #[must_use]
    pub fn warp(self, fw: f32, fh: f32) -> warp::WarpParams {
        let aspect = self.squeeze.clamp(1.0, 2.0);
        let breathe = |focus_m| {
            warp::breathing(
                focus_m,
                self.reference_m,
                self.focal_mm,
                self.breathing,
                aspect,
                self.stabilise,
            )
        };
        let [cx, cy] = [self.centre_x, self.centre_y];
        let mut p = warp::WarpParams {
            lens: warp::Coefficients {
                k1: self.k1,
                k1_vertical: if self.independent_vertical {
                    self.k1_vertical
                } else {
                    self.k1
                },
                k2: self.k2,
                k3: self.k3,
                p1: self.p1,
                p2: self.p2,
                squeeze: self.squeeze,
            },
            centre: [cx, cy],
            norm: if self.normalise == 1 {
                fw.hypot(fh) * 0.5
            } else {
                fw * 0.5
            }
            .max(1.0),
            zoom: 1.0,
            breathe: breathe(self.focus_m),
            reverse: self.reverse,
            edge: EdgesMode::from_code(self.edge.min(2))
                .unwrap_or(EdgesMode::Transparent)
                .code(),
            mix: (self.mix / 100.0).clamp(0.0, 1.0),
        };
        if self.fill_frame {
            let far = warp::breathing_at_far(
                self.reference_m,
                self.focal_mm,
                self.breathing,
                aspect,
                self.stabilise,
            );
            let steady = warp::WarpParams {
                breathe: [p.breathe[0].min(far[0]), p.breathe[1].min(far[1])],
                ..p
            };
            p.zoom = steady.cover(fw, fh) / self.fill_trim.max(0.1);
        }
        p
    }

    #[must_use]
    pub fn warp_in(p: Params<'_>, w: u32, h: u32) -> Option<warp::WarpParams> {
        let l = Self::read(p);
        if l.model != 1 {
            return None;
        }
        let [fw, fh] = match crate::fx::schema::frame_rect(p) {
            Some([_, _, fw, fh]) => [fw, fh],
            None => [w as f32, h as f32],
        };
        Some(l.warp(fw, fh))
    }

    /// Below this the effect is the exact identity: the focal length would be a
    /// division by (very nearly) zero, and the bend would be invisible anyway.
    pub const MIN_FOV_DEG: f32 = 0.01;

    /// The bundle both kernels consume (docs/impl/effect-registry.md §2.4).
    ///
    /// `half_kind` says which half-extent the focal length is built from; it
    /// stays a code rather than a length because the kernel already knows the
    /// raster and the host does not (the same reasoning Tile's per cents get).
    /// `tan_half_fov` is the one trig call that can be lifted out of the pixel
    /// loop, and it is (§1.6).
    #[must_use]
    pub fn packed(self) -> cpu::LensDistortParams {
        let fov = self.fov.clamp(0.0, 179.0);
        let active = fov >= Self::MIN_FOV_DEG;
        cpu::LensDistortParams {
            active,
            tan_half_fov: if active {
                (fov * 0.5).to_radians().tan()
            } else {
                0.0
            },
            reverse: self.reverse,
            half_kind: self.orientation.min(2),
            centre: [self.centre_x, self.centre_y],
            edge: EdgesMode::from_code(self.edge.min(2))
                .unwrap_or(EdgesMode::Transparent)
                .code(),
            mix: (self.mix / 100.0).clamp(0.0, 1.0),
            frame: [0.0, 0.0],
        }
    }

    /// [`Self::packed`] for the op whose parameters are `p`, told the frame's
    /// size when a node graph box has set its picture down on a bigger raster.
    #[must_use]
    pub fn packed_in(p: Params<'_>) -> cpu::LensDistortParams {
        let mut packed = Self::read(p).packed();
        if let Some([_, _, w, h]) = crate::fx::schema::frame_rect(p) {
            packed.frame = [w, h];
        }
        packed
    }
}

pub struct LensDistortDef;

impl EffectDef for LensDistortDef {
    fn follows_lens(
        &self,
        _: &crate::model::EffectInstance,
    ) -> &'static [(&'static str, crate::fx::optics::state::LensRole)] {
        use crate::fx::optics::state::LensRole as R;
        &[
            ("focus_m", R::FocusM),
            ("focal_mm", R::FocalMm),
            ("model", R::When(1.0)),
            ("normalise", R::When(0.0)),
            ("k1", R::K1),
            ("k2", R::K2),
            ("k3", R::K3),
            ("k1_vertical", R::K1Vertical),
            ("independent_vertical", R::Independent),
            ("squeeze", R::Squeeze),
            ("breathing", R::Breathing),
        ]
    }

    fn schema(&self) -> &'static EffectSchema {
        &<LensDistort as EffectMetadata>::SCHEMA
    }

    fn apply_cpu(&self, rgba: &mut [f32], w: u32, h: u32, p: Params<'_>) {
        match LensDistort::warp_in(p, w, h) {
            Some(warp) => warp::apply_cpu(rgba, w, h, &warp, &[]),
            None => cpu::lens_distort(rgba, w, h, &LensDistort::packed_in(p)),
        }
    }

    /// Taking the bend away pushes the picture outward, so it can reach well
    /// past where it was. Adding it pulls the picture in, and a matte or a Mix
    /// can leave it where it was, so the rectangle it was handed is always
    /// kept as well.
    fn bounds(&self, p: Params<'_>, rect: [f32; 4]) -> [f32; 4] {
        let l = LensDistort::packed_in(p);
        let warp = LensDistort::warp_in(p, 0, 0);
        if l.frame == [0.0, 0.0] || (warp.is_none() && (!l.active || !l.reverse)) {
            return rect;
        }
        let [fw, fh] = l.frame;
        let half = match l.half_kind {
            1 => fh * 0.5,
            2 => (fw * fw + fh * fh).sqrt() * 0.5,
            _ => fw * 0.5,
        };
        let f = half / l.tan_half_fov.max(1e-6);
        // Where a point of the picture lands: the kernel reads it through
        // `atan`, so it lands where `tan` puts it.
        let lands = |x: f32, y: f32| {
            if let Some(warp) = warp {
                let [lx, ly] = warp.lands(x, y);
                return (lx, ly);
            }
            let (dx, dy) = (x - l.centre[0], y - l.centre[1]);
            let r = (dx * dx + dy * dy).sqrt();
            if r <= 0.0 {
                return (x, y);
            }
            let radius = f * (r / f).min(cpu::LENS_MAX_THETA).tan();
            (l.centre[0] + dx * radius / r, l.centre[1] + dy * radius / r)
        };
        const STEPS: usize = 32;
        let [x0, y0, x1, y1] = [rect[0] - 0.5, rect[1] - 0.5, rect[2] + 0.5, rect[3] + 0.5];
        let mut out = rect;
        for i in 0..=STEPS {
            let t = i as f32 / STEPS as f32;
            let (x, y) = (x0 + (x1 - x0) * t, y0 + (y1 - y0) * t);
            for (px, py) in [lands(x, y0), lands(x, y1), lands(x0, y), lands(x1, y)] {
                out = [
                    out[0].min(px),
                    out[1].min(py),
                    out[2].max(px),
                    out[3].max(py),
                ];
            }
        }
        [out[0] - 1.0, out[1] - 1.0, out[2] + 1.0, out[3] + 1.0]
    }
}
