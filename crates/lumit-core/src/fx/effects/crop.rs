use crate::fx::schema::ParamGroup;
use crate::fx::{
    params::Params, registry::EffectDef, registry::EffectMetadata, schema::EffectSchema,
};
use lumit_fx_macros::Effect;

const CORNERS: &[ParamGroup] = &[ParamGroup {
    label: "Round corners",
    params: &[
        "radius",
        "top_left",
        "top_right",
        "bottom_left",
        "bottom_right",
    ],
    collapsed: false,
    visible_when: None,
    visible_when_lens_elements: None,
}];

#[derive(Debug, Clone, Copy, PartialEq, Effect)]
#[effect(
    match_name = "crop",
    label = "Crop",
    version = 1,
    category = Utility,
    cost = Trivial,
    groups = CORNERS,
    roi = Exact,
    // The picture is scaled by a coverage, the premultiplied form of "less of
    // this pixel", as Linear wipe's is.
    premultiplied = true,
)]
pub struct Crop {
    #[bounded(min = 0.0, max = 100.0, default = 0.0, unit = Percent)]
    pub left: f32,

    #[bounded(min = 0.0, max = 100.0, default = 0.0, unit = Percent)]
    pub top: f32,

    #[bounded(min = 0.0, max = 100.0, default = 0.0, unit = Percent)]
    pub right: f32,

    #[bounded(min = 0.0, max = 100.0, default = 0.0, unit = Percent)]
    pub bottom: f32,

    /// How soft the edges are, px@comp.
    #[slider(min = 0.0, max = 500.0, default = 0.0, hard_min = 0.0, unit = Px)]
    pub feather: f32,

    #[slider(min = 0.0, max = 500.0, default = 0.0, hard_min = 0.0, unit = Px)]
    pub radius: f32,

    #[toggle(label = "Top left", default = true)]
    pub top_left: bool,
    #[toggle(label = "Top right", default = true)]
    pub top_right: bool,
    #[toggle(label = "Bottom left", default = true)]
    pub bottom_left: bool,
    #[toggle(label = "Bottom right", default = true)]
    pub bottom_right: bool,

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

/// What both render paths draw from: the edges as fractions of the frame, the
/// feather in raster pixels and the mix.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CropParams {
    /// Left, top, right and bottom, each 0..1 from its own side.
    pub edges: [f32; 4],
    /// The edge's width in raster pixels, one or more.
    pub band: f32,
    pub radius: f32,
    pub corners: u32,
    /// 0..1, blended against the unprocessed input.
    pub mix: f32,
}

impl Crop {
    #[must_use]
    pub fn packed(self) -> CropParams {
        let edge = |v: f32| (v / 100.0).clamp(0.0, 1.0);
        CropParams {
            edges: [
                edge(self.left),
                edge(self.top),
                edge(self.right),
                edge(self.bottom),
            ],
            // One pixel is the finest edge: a slanted or moving one is still smooth.
            band: self.feather.max(1.0),
            radius: self.radius.max(0.0),
            corners: u32::from(self.top_left)
                | (u32::from(self.top_right) << 1)
                | (u32::from(self.bottom_left) << 2)
                | (u32::from(self.bottom_right) << 3),
            mix: (self.mix / 100.0).clamp(0.0, 1.0),
        }
    }

    #[must_use]
    pub fn packed_in(p: Params<'_>, w: u32, h: u32) -> CropParams {
        let mut packed = Self::read(p).packed();
        if let Some([x, y, fw, fh]) = crate::fx::schema::frame_rect(p) {
            let [w, h] = [w as f32, h as f32];
            let before = [x, y, w - x - fw, h - y - fh];
            for (i, edge) in packed.edges.iter_mut().enumerate() {
                let (size, whole) = if i % 2 == 0 { (fw, w) } else { (fh, h) };
                if *edge > 0.0 {
                    *edge = (before[i] + *edge * size) / whole;
                }
            }
        }
        packed
    }
}

/// How much of the pixel centred at (`x`, `y`) the crop keeps, 0 to 1, on a
/// `w` by `h` raster. The WGSL twin is the same expression.
#[must_use]
pub fn crop_keep(x: f32, y: f32, w: f32, h: f32, p: &CropParams) -> f32 {
    let [left, top, right, bottom] = p.edges;
    let (l, t, r, b) = (
        x - left * w,
        y - top * h,
        w - right * w - x,
        h - bottom * h - y,
    );
    let (dx, dy) = (l.min(r), t.min(b));
    let mut inside = dx.min(dy);
    let mut band = p.band;
    if p.radius > 0.0 && p.corners != 0 {
        let radius = p.radius.min(0.5 * (l + r).min(t + b));
        let corner = u32::from(l > r) + 2 * u32::from(t > b);
        if radius > 0.0 && p.corners & (1 << corner) != 0 && dx < radius && dy < radius {
            let (qx, qy) = (radius - dx, radius - dy);
            inside = radius - (qx * qx + qy * qy).sqrt();
        }
        band = band.max(1.0);
    }
    (inside / band + 0.5).clamp(0.0, 1.0)
}

pub fn crop(rgba: &mut [f32], w: u32, h: u32, p: &CropParams) {
    let (fw, fh) = (w as f32, h as f32);
    for (i, px) in rgba.chunks_exact_mut(4).enumerate() {
        let x = (i as u32 % w.max(1)) as f32 + 0.5;
        let y = (i as u32 / w.max(1)) as f32 + 0.5;
        let keep = crop_keep(x, y, fw, fh, p);
        // `1 − mix·(1 − keep)`, so a kept pixel scales by exactly 1.
        let k = 1.0 - p.mix * (1.0 - keep);
        for c in px.iter_mut() {
            *c *= k;
        }
    }
}

pub struct CropDef;

impl EffectDef for CropDef {
    fn schema(&self) -> &'static EffectSchema {
        &<Crop as EffectMetadata>::SCHEMA
    }

    fn apply_cpu(&self, rgba: &mut [f32], w: u32, h: u32, p: Params<'_>) {
        crop(rgba, w, h, &Crop::packed_in(p, w, h));
    }
}
