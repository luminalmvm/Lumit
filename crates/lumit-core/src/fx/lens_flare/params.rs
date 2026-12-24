use super::coating::MAX_COATING_ELEMENTS;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LensFlareParams {
    /// Light position in RASTER PIXELS (px@comp converted through the §2.3
    /// preview factor at resolve, the Transform-anchor convention;
    /// point parameters are pixels, never % of frame). May leave the frame —
    /// an off-frame light keeps flaring.
    pub light: [f32; 2],
    /// Master gain on everything the effect adds; 0 is the neutral point
    /// (bit-exact passthrough, pinned by test).
    pub intensity: f32,
    /// Index into [`LENS_LIBRARY`] (clamped by the resolve step).
    pub lens: u32,
    /// The working f-stop: stops the iris down from the lens's native
    /// f-number (scales the stop and the pupil mask together).
    pub fstop: f32,
    /// Focus distance, metres: shifts the sensor plane by the
    /// thin-lens image shift `f²/(1000·d − f)` mm. Real flares change shape
    /// dramatically with focus. Frame-time (animatable, no rebake); large
    /// values are infinity.
    pub focus_m: f32,
    /// Iris blade count, 3..=16 (host-rounded).
    pub blades: u32,
    /// Iris rotation, degrees.
    pub aperture_rotation_deg: f32,
    /// 0..1: blends the blade polygon toward a circle.
    pub roundness: f32,
    /// 0..1: softens the iris edge (feathers the pupil mask and with it
    /// every ghost's rim).
    pub aperture_softness: f32,
    pub ghost_intensity: f32,
    /// Softens the rendered ghosts: a box-blur radius in raster
    /// pixels (3 passes approximate a Gaussian), px@comp.
    /// A touch of out-of-focus softness
    /// that also hides the point-splat grain at lower qualities.
    pub ghost_softness: f32,
    /// How many of the brightest-ranked ghost pairs render, 0..=200.
    pub max_ghosts: u32,
    /// Scales each traced wavelength's offset from the spectrum midpoint:
    /// 0 = monochrome trace (no fringing), 1 = physical, 2 = doubled.
    pub dispersion: f32,
    /// 0..1: blends every reflection from plain Fresnel (uncoated, bright
    /// neutral ghosts) toward each surface's anti-reflective coating
    /// (per-surface layer counts from the lens file, or the palette entry
    /// that element was set to).
    pub coating: f32,
    /// The coating on each glass element, by [`coating_design`] palette index;
    /// [`COATING_AS_FILE`] leaves the prescription's own column alone, which
    /// is what every element defaults to.
    ///
    /// Element 0 is the front piece of glass. Entries past the lens's own
    /// element count are ignored, and a lens with more elements than
    /// [`MAX_COATING_ELEMENTS`] keeps its file's coating on the rest.
    pub coating_elements: [u32; MAX_COATING_ELEMENTS],
    pub starburst_intensity: f32,
    /// Scale of the WHOLE flare about the optical centre (ghost train and
    /// starburst together); 1 is natural size.
    pub scale: f32,
    /// Where the light comes from: 0 Manual (the light point above),
    /// 1 Matte (bright sources detected in a referenced layer), 2 Lights
    /// (prepared for light layers; resolves as Manual until they land).
    pub source: u32,
    /// Manual mode: the half-width and half-height of the emitting area, in
    /// raster pixels (px@comp). Zero — the default — is the point source the
    /// effect has always had; anything larger is an AREA source, whose
    /// emitting rectangle every ray integrates a different point of, so its
    /// ghosts take the shape of the source rather than of a point and cost no
    /// extra rays. Matte mode measures this from the detected source instead
    /// and ignores the dial.
    pub source_size: [f32; 2],
    /// **Lights mode** (`source == 2`): the comp's own Light layers,
    /// resolved at this frame and already in raster fractions. Filled by the
    /// draw builder, which is the only place that can see the rest of the
    /// composition; empty in every other mode, and an empty list in Lights
    /// mode is the labelled no-op — a comp with no lights flares with nothing
    /// rather than falling back to the Manual point, which would put a flare
    /// somewhere nobody asked for.
    ///
    /// A fixed array rather than a `Vec` so these params stay `Copy`, which
    /// the bake cache and the frame-key hash both rely on.
    pub lights: [FlareLight; MAX_SOURCES],
    pub light_count: u32,
    /// Matte mode: linear luma at/above which a detected source flares fully
    /// (open above; a soft gate, see `threshold_softness`).
    pub threshold: f32,
    pub threshold_softness: f32,
    /// Scene-linear RGB multiplying every light's colour, in every source
    /// mode: in Manual it *is* the flare's colour (the light is
    /// otherwise white); in Matte it tints what the sources contribute.
    pub light_tint: [f32; 3],
    /// Matte/Lights: whether a detected source's own colour tints its flare.
    /// Off, every source flares white through [`Self::light_tint`] alone —
    /// what a matte used purely as a position mask wants. Ignored in Manual
    /// (there is no source colour to take).
    pub use_source_colour: bool,
    /// Matte mode: read the matte inverted (`1 − rgb`), so its DARK parts are
    /// the lights — the uniform matte row's Invert. Off is every flare
    /// saved before the switch existed.
    pub matte_invert: bool,
    /// Horizontal stretch of the whole flare about the frame centre
    /// (1 = spherical, 1.33/2 = anamorphic looks).
    pub anamorphic: f32,
    /// 0 Draft, 1 Normal, 2 High, 3 Ultra (pupil sample density and
    /// wavelength count; Draft renders the flare buffer at half resolution).
    pub quality: u32,
    /// Ray-budget multiplier on the Quality tier's pupil grid, 0.25..4
    /// (owner-asked): the tiers pick a sensible base, and this dial
    /// hands the trade to the user when a lens needs more (or a preview
    /// less) without changing wavelength count or buffer resolution.
    /// Frame-time — never rebakes.
    pub detail: f32,
    /// How the flare element combines with the layer under it — an index
    /// into [`BLEND_OPTIONS`] (replacing the old Transparent/Black
    /// Background choice). Default [`BLEND_ADD`], the old Transparent
    /// behaviour exactly; [`BLEND_NORMAL`] shows the flare alone on its own
    /// opaque black background, which is what the old Black option was for.
    /// Applies only while the effect is live: the Intensity-0 / Mix-0
    /// passthroughs stay bit-exact whatever this holds.
    pub blend: u32,
    /// 0..1.
    pub mix: f32,
    pub extras: FlareExtras,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FlareExtras {
    pub max_lights: u32,
    pub hood: f32,
    pub matte_hides: bool,
    pub glare: f32,
    pub rings: f32,
    pub ring_size_deg: f32,
    pub edge_bloom: f32,
    pub barrel: f32,
    pub barrel_type: u32,
    pub sensor_edges: [bool; 4],
    pub ghost_tint: [f32; 3],
    pub body: u32,
    pub sensor_ghosts: f32,
    pub shape: u32,
    pub wear: f32,
    pub interior_dust: f32,
    pub fibres: f32,
    pub sensor_dust: f32,
    pub dust_strength: f32,
    pub sensor_w_mm: f32,
    pub aperture_key: u64,
    pub round_stops: f32,
}

impl FlareExtras {
    pub const OFF: Self = Self {
        max_lights: MAX_SOURCES as u32,
        hood: 0.0,
        matte_hides: false,
        glare: 0.0,
        rings: 0.0,
        ring_size_deg: 2.0,
        edge_bloom: 0.0,
        barrel: 0.0,
        barrel_type: 0,
        sensor_edges: [true; 4],
        ghost_tint: [1.0; 3],
        body: 0,
        sensor_ghosts: 1.0,
        shape: 0,
        wear: 0.0,
        interior_dust: 0.0,
        fibres: 0.0,
        sensor_dust: 0.0,
        dust_strength: 1.0,
        sensor_w_mm: SENSOR_MM[0],
        aperture_key: 0,
        round_stops: 0.0,
    };

    pub fn edge_mask(&self) -> u32 {
        self.sensor_edges
            .iter()
            .enumerate()
            .fold(0, |m, (i, &on)| m | (u32::from(on) << i))
    }
}

pub const HOOD_REACH: f32 = 0.25;

pub fn hood_transmission(pos: [f32; 2], w: u32, h: u32, hood: f32) -> f32 {
    if hood <= 0.0 {
        return 1.0;
    }
    let (fw, fh) = (w.max(1) as f32, h.max(1) as f32);
    let dx = (-pos[0]).max(pos[0] - 1.0).max(0.0) * fw;
    let dy = (-pos[1]).max(pos[1] - 1.0).max(0.0) * fh;
    let t = ((dx * dx + dy * dy).sqrt() / (fw * fw + fh * fh).sqrt() / HOOD_REACH).clamp(0.0, 1.0);
    1.0 - hood.min(1.0) * t * t * (3.0 - 2.0 * t)
}

/// The Blend menu's options, in code order (docs/08 §3.27). The
/// flare is a black-backed light *element*: everything the effect renders
/// lands on a frame that is pure black where there is no flare, and this
/// menu says how that element combines with the layer beneath it — the same
/// question a layer's own Mode dropdown asks, and the same curated set Echo
/// offers for the same reason (T21: the HSL / burn / dodge modes are
/// ill-defined on a premultiplied light overlay, so they are not listed).
///
/// [`BLEND_NORMAL`] heads the list because it is the odd one out: the flare
/// element *replaces* the layer, black background and all, which is exactly
/// the "flare over black" the old Background = Black option existed to
/// export. Everything from Add down leaves the layer visible.
pub const BLEND_OPTIONS: &[&str] = &[
    "Normal",
    "Add",
    "Screen",
    "Multiply",
    "Overlay",
    "Soft light",
    "Hard light",
    "Lighten",
    "Darken",
    "Difference",
    "Exclusion",
    "Subtract",
    "Divide",
];

/// The flare element alone on its opaque black background — index 0 of
/// [`BLEND_OPTIONS`].
pub const BLEND_NORMAL: u32 = 0;
/// Light addition — index 1 of [`BLEND_OPTIONS`], and the default a fresh
/// effect carries (the behaviour every flare had before the menu existed).
pub const BLEND_ADD: u32 = 1;

/// Combine the flare element `e` with the layer under it `d` by
/// [`BLEND_OPTIONS`] index `mode` — the CPU twin of
/// `fx_lens_flare_combine.wgsl`'s `flare_blend`, written in the same
/// arithmetic order so the two agree bit-for-bit (§1.6).
///
/// Both sides are **premultiplied linear RGBA** and every mode runs per
/// channel on all four, exactly as Echo's combine does and for the
/// same reason: this is light being added to light, not a perceptual
/// re-encode of a finished picture. `e` is the flare element — its RGB is
/// what the trace and starburst put on the frame, its alpha the coverage
/// that light implies — and `d` is the layer.
///
/// [`BLEND_NORMAL`] ignores `d` entirely and returns the element on opaque
/// black; the alpha clamp at the end is the caller's, not this function's.
pub fn flare_blend(mode: u32, d: [f32; 4], e: [f32; 4]) -> [f32; 4] {
    match mode {
        BLEND_NORMAL => [e[0], e[1], e[2], 1.0],
        // 1..: the light-combine table Echo's combine shares, the
        // layer as backdrop. Index 1 (Add) is bit-identical to the pre-menu
        // behaviour, so a project that never touched this renders the same.
        m => crate::fx::cpu::light_blend(m - 1, d, e),
    }
}

/// Per-quality pupil grid side, traced wavelength count, and flare-buffer
/// scale divisor (docs/08 §3.27's Quality ladder). The pupil grid is the
/// Halton candidate count's square root — the accepted sample count is a
/// little under `side²` after the aperture mask.
pub fn quality_ladder(quality: u32) -> (u32, u32, u32) {
    match quality {
        0 => (32, 3, 2),
        2 => (96, 16, 1),
        3 => (144, 32, 1),
        // Normal must stand on its own as the working tier: the
        // adaptive per-pair budget spends most of this on the big
        // defocused ghosts, where the cell facets used to show.
        _ => (64, 12, 1),
    }
}

/// The full-frame sensor the trace projects onto, mm, unless a camera's
/// film width drives it; the height keeps this 3:2 shape.
pub const SENSOR_MM: [f32; 2] = [36.0, 24.0];

pub fn sensor_diag_mm(sensor_w_mm: f32) -> f32 {
    let h = sensor_w_mm * SENSOR_MM[1] / SENSOR_MM[0];
    (sensor_w_mm * sensor_w_mm + h * h).sqrt()
}

/// Baked starburst sprite side (power of two — the FFT needs it).
pub const STARBURST_RES: u32 = 256;
pub const STARBURST_SAMPLES: u32 = 100;
pub const APERTURE_RES: u32 = 256;

/// The iris radius as a fraction of the aperture image's half-extent: the
/// polygon sits at 0.75, leaving rim room for the diffraction spread. It is
/// also the conversion between the aperture image's own frame and the
/// **pupil** coordinates [`pupil_mask`] takes — pupil `u = 1` is aperture
/// ndc 0.75.
pub const APERTURE_SIZE: f32 = 0.75;

/// The wavelength the ghost-edge ringing is scaled at, µm.
///
/// The rim fringes are a single achromatic profile rather than one per
/// wavelength: their spacing goes as `√λ`, so across the visible band it
/// varies by ±15% about the middle — far less than the blur that
/// [`ghost_mask`] already averages them under, and not worth six times the
/// arithmetic per ray.
pub const RING_LAMBDA_UM: f32 = 0.55;

/// Field-angle slices the starburst is baked at.
///
/// Off-axis the diffracting hole is not the iris alone: the front and rear
/// mechanical stops clip it into a **cat's-eye**, so the starburst squashes
/// and leans as the light moves out towards the frame corner. The bake
/// therefore renders the aperture at `STARBURST_FIELDS` field angles —
/// slice 0 on-axis (the picture the effect drew before these slices
/// existed), slice `STARBURST_FIELDS − 1` at the sensor-corner field angle —
/// and the combine blends the two slices bracketing each light's own field
/// fraction. Eight is the point where doubling the count stops changing the
/// blended sprite (the vignette varies smoothly in the field) while the
/// bake still parallelises one slice per core.
pub const STARBURST_FIELDS: usize = 8;

/// Distinct sources a frame detects (Matte mode's top-K cap; Manual is one),
/// and the light slots the trace carries, because the two are the same
/// number: one source is one light, whatever its size. 16 because area
/// sources anchor on one slot each, and eight anchors starved scenes with
/// several practicals plus an area source.
///
/// An earlier version briefly split this into a separate `MAX_LIGHTS` of 64,
/// because an area source was then rendered by REPLICATING itself into up to
/// 5×5 point lights. The trace integrates the source inside the ray loop
/// instead, so the replication is gone, and with it the four-times-larger
/// slot table that existed only to hold the copies.
pub const MAX_SOURCES: usize = 16;

/// Detection tile side, raster pixels (impl note §6). Sixteen, so each edge
/// of a tile fits one 16-bit mask of which of its pixels are lit — see
/// [`detect_lights`].
pub const DETECT_TILE: u32 = 16;

/// Ghost pairs dimmer than this on the on-axis probe are dropped at
/// bake time.
pub const PAIR_MIN_INTENSITY: f32 = 1e-7;

/// The empty bounce slot: a ghost path is `[a, b, c, d]` and a
/// two-bounce path — every ghost the effect traced before four-bounce paths
/// were added — is `[a, b, NO_BOUNCE, NO_BOUNCE]`.
///
/// **The path model.** Slot 0 and slot 1 keep their original meaning: the
/// ray runs forward to `b` and reflects there, back to `a` and reflects
/// there, then forward to the sensor, so `a < b` always. A four-bounce path
/// adds the same figure once more: forward from `a` to `c` and reflect, back
/// to `d` and reflect, then forward to the sensor. Hence `a < c` (the third
/// bounce is past the second) and `d < c`, while `c` may sit anywhere
/// relative to `b` and `d` may be `a` itself.
pub const NO_BOUNCE: u32 = u32::MAX;

/// Four-bounce candidates the bake ray-probes.
///
/// There are about N⁴/4 four-bounce paths on an N-interface prescription —
/// a hundred thousand on a normal lens, a couple of million on a zoom — and
/// probing them all would cost more than the whole rest of the bake. They
/// are ranked instead by a cheap upper bound (the product of the four
/// surfaces' normal-incidence reflectances, which no angle can exceed) and
/// only the best this many are probed. The bound decides only what is
/// *probed*; what survives to render is still decided by the same on-axis
/// ray probe every two-bounce pair faces.
pub const FOUR_BOUNCE_PROBE_CAP: usize = 1500;

/// Ranked pairs a frame can ever render — the Max ghosts parameter's own
/// ceiling (docs/08 §3.27), and so the number of pairs the bake measures an
/// image spread for. A pair past it keeps the neutral spread of 1.0
/// and would render at the Quality ladder's base grid, which is what an
/// unmeasurable pair has always done.
pub const MAX_RENDERED_PAIRS: usize = 200;
pub const START_Z_BACKOFF_MM: f32 = 20.0;

/// One flare source: where it sits (raster fraction) and its colour already
/// multiplied by its gate weight. Manual mode is one white light at the
/// parameter position; Matte mode is the detected top-K.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FlareLight {
    /// Position as a fraction of the raster (x right, y down).
    pub pos: [f32; 2],
    /// Source colour times gate weight; all-zero entries are dead slots.
    pub rgb: [f32; 3],
    /// Half-extent of the emitting area, as a fraction of the raster.
    /// Zero is a point source and behaves exactly as it always did; anything
    /// larger is an AREA source, whose emitting rectangle each ray integrates
    /// a different point of — see [`source_jitter`].
    pub extent: [f32; 2],
}

/// Irrational rotations for the two source-integration axes, driven by the
/// ray's own pupil-grid indices.
///
/// **Two different irrationals, one per axis.** A single constant would put
/// every ray's offset on one diagonal of the source rectangle, sampling a
/// line rather than an area; an irrational RATIO between the two makes the
/// (u, v) pairs cover the rectangle evenly and stay uncorrelated however many
/// rays the grid has.
///
/// **Each must also be a good rotation ALONE**, because each drives its own
/// axis by its own index. An earlier version took the plastic constant's 2D
/// pair (1/ρ, 1/ρ²), whose second number is what a low-discrepancy POINT SET
/// wants — but 1/ρ² = 0.5698 is within 0.002 of 4/7, so as a 1D rotation it
/// lays its samples into seven combs that drift too slowly to wash out
/// across a pupil grid, and every area source wore them as stripes. The
/// replacement is the supergolden ratio's reciprocal (1/ψ, ψ³ = ψ² + 1) —
/// the same family of cubic Pisot units as the plastic constant, rationally
/// independent of it, and measured cleanest of a scanned battery on the
/// stripe metric the regression test now pins.
///
/// Written at the digits an `f32` can actually hold, rounded by hand rather
/// than by the compiler, because the shader's copy of each literal is
/// compared against this one bit for bit by test.
pub const PHI_U: f32 = 0.754_877_7;
pub const PHI_V: f32 = 0.682_327_8;

/// Phase step between wavelength bands in the source rectangle: band
/// `b` samples the source shifted by `b` golden-ratio turns. Bands trace and
/// splat independently and their pictures sum, so giving each its own phase
/// multiplies the effective source sampling by the band count for free and
/// averages each band's residual reconstruction ripple toward the mean —
/// which is what buried the stripes that remained. A point source
/// shifts a zero extent by any phase and stays exactly zero.
pub const PHI_BAND: f32 = 0.618_034;

/// A triangle wave of `x`, uniform on [−1, 1] — `2·|2·(fract(x) − ½)| − 1`.
///
/// **Why a triangle wave rather than plain `fract`.** `fract` is the usual
/// low-discrepancy trick, but it JUMPS the whole range each time it wraps,
/// and two rays adjacent in the pupil grid can land either side of a wrap.
/// The splat footprints are central differences over exactly those
/// neighbours, so a jump there inflates one splat by the entire width of the
/// source and stamps a bright bar across the ghost. A triangle wave is
/// continuous at every wrap, still uniform, and just as deterministic.
fn tri(x: f32) -> f32 {
    2.0 * (2.0 * (x - x.floor() - 0.5)).abs() - 1.0
}

/// Where in its source's emitting rectangle the ray at pupil-grid `(i, j)`,
/// tracing band `band`, takes its light from, as an offset from the source
/// centre in the same raster fractions [`FlareLight::pos`] uses.
///
/// This is what replaced the old replication. An area source used to be split
/// into up to 5×5 point lights and the whole ray pipeline run once per
/// sample: 25× the rays, and — wherever a ghost was smaller than the sample
/// spacing — N visibly separate copies of the aperture instead of one smeared
/// shape. Now the source integral is absorbed into the pupil quadrature the
/// trace already performs: same ray count as a point source, and the
/// per-ray footprints inflate by the local source-to-sensor stretch, which is
/// precisely what fills the gaps between neighbouring samples. Replicas
/// cannot form, because no two rays share a source position.
///
/// The offsets hop by more than the whole source between neighbouring rays —
/// that is what equidistributes them — so the reconstruction leans on two
/// properties: [`ray_axes`] covers the WIDER of each ray's two gaps, and each
/// band re-samples the source at its own [`PHI_BAND`] phase so the bands'
/// summed ripple averages out.
///
/// A zero extent gives a zero offset for every `(i, j)` at every band, so a
/// point source is bit-identical to what it rendered before this existed.
pub(crate) fn source_jitter(i: usize, j: usize, band: usize, extent: [f32; 2]) -> [f32; 2] {
    let p = band as f32 * PHI_BAND;
    [
        tri((i as f32 + 0.5) * PHI_U + p) * extent[0],
        tri((j as f32 + 0.5) * PHI_V + p) * extent[1],
    ]
}

/// The fraction of the raster below which a source's starburst is a single
/// stamp — that is, below which the source is a point of light.
pub const SB_MIN_EXTENT: f32 = 0.004;
pub const SB_STAMPS: u32 = 3;

/// How many starburst stamps a source spends on each axis.
///
/// The ghosts integrate the source per ray, but the **starburst** cannot: it
/// is a baked sprite, not a traced path. It is also *shift-invariant* — the
/// diffraction pattern of a hole does not change shape as the source moves,
/// only where it is centred — so the starburst of an extended source is
/// exactly the point starburst convolved with the source. This is that
/// convolution in quadrature form: a fixed 3×3 grid spanning ±extent, each
/// stamp carrying `1/(nx·ny)` of the light, which is what the old per-sample
/// stamping did as a side effect and what the per-ray integration would
/// otherwise have thrown away. A softbox's spike smears across the softbox;
/// a point's does not move, and stamps once at full strength — bit-identical
/// to a single stamp, which a test pins.
///
/// Three per axis, not more: the sprite is a broad soft star tens of pixels
/// across, so three taps already overlap heavily over any source a frame can
/// hold, and the shader pays this per pixel.
pub(crate) fn starburst_stamp_grid(extent: [f32; 2]) -> (u32, u32) {
    let n = |e: f32| if e >= SB_MIN_EXTENT { SB_STAMPS } else { 1 };
    (n(extent[0]), n(extent[1]))
}

/// Where stamp `i` of `n` sits across a source axis, in units of its
/// half-extent: −1 … +1, and 0 when there is only one.
pub(crate) fn starburst_stamp_offset(i: u32, n: u32) -> f32 {
    if n <= 1 {
        return 0.0;
    }
    i as f32 / (n - 1) as f32 * 2.0 - 1.0
}

pub const DEAD_LIGHT: FlareLight = FlareLight {
    pos: [0.0, 0.0],
    rgb: [0.0, 0.0, 0.0],
    extent: [0.0, 0.0],
};

/// The frame's light list for whichever source mode is in force.
///
/// Manual is one source at the parameter position (raster pixels over the
/// raster `w × h` — the fraction the trace consumes), carrying the Light tint
/// and the Source size dial's half-extent (zero is the point source it
/// has always been). **Lights mode** hands back the comp's own Light
/// layers instead, which the draw builder resolved into `p.lights`; an area
/// light arrives with a real extent and so flares as its own shape through
/// exactly the per-ray integration detected sources use.
///
/// Matte mode never reaches here — its lights are found GPU-side.
pub fn manual_light(p: &LensFlareParams, w: u32, h: u32) -> Vec<FlareLight> {
    let mut lights = if p.source == 2 {
        // A comp with no lights flares with nothing. Falling back to the
        // Manual point would put a flare somewhere nobody asked for.
        let (fw, fh) = (w.max(1) as f32, h.max(1) as f32);
        let mut placed: Vec<FlareLight> = p.lights[..(p.light_count as usize).min(MAX_SOURCES)]
            .iter()
            .map(|l| FlareLight {
                // Stored in raster pixels by the resolve, divided here like
                // the Manual position is — one place decides the fraction.
                pos: [l.pos[0] / fw, l.pos[1] / fh],
                rgb: {
                    let bright = l.rgb[0].max(l.rgb[1]).max(l.rgb[2]);
                    let own = if p.use_source_colour {
                        l.rgb
                    } else {
                        [bright; 3]
                    };
                    [0, 1, 2].map(|c| own[c] * p.light_tint[c])
                },
                extent: [l.extent[0] / fw, l.extent[1] / fh],
            })
            .collect();
        let keep = p.extras.max_lights.max(1) as usize;
        if placed.len() > keep {
            let luma = |l: &FlareLight| {
                crate::fx::cpu::LUMA[0] * l.rgb[0]
                    + crate::fx::cpu::LUMA[1] * l.rgb[1]
                    + crate::fx::cpu::LUMA[2] * l.rgb[2]
            };
            placed.sort_by(|a, b| luma(b).total_cmp(&luma(a)));
            placed.truncate(keep);
        }
        placed
    } else {
        vec![FlareLight {
            pos: [p.light[0] / w.max(1) as f32, p.light[1] / h.max(1) as f32],
            rgb: p.light_tint,
            extent: [
                p.source_size[0] / w.max(1) as f32,
                p.source_size[1] / h.max(1) as f32,
            ],
        }]
    };
    if p.extras.hood > 0.0 {
        for l in &mut lights {
            let t = hood_transmission(l.pos, w, h, p.extras.hood);
            l.rgb = l.rgb.map(|c| c * t);
        }
    }
    lights
}

/// The sensor shift for a focus distance: the thin-lens image shift
/// from the infinity position, `f²/(1000·d − f)` mm, clamped so a degenerate
/// distance cannot fling the sensor. Shared by the CPU reference and the GPU
/// uniform fill.
pub fn focus_shift_mm(focus_m: f32, efl_mm: f32) -> f32 {
    if focus_m <= 0.0 {
        return 0.0;
    }
    let denom = (1000.0 * focus_m - efl_mm).max(efl_mm);
    (efl_mm * efl_mm / denom).clamp(0.0, efl_mm)
}
