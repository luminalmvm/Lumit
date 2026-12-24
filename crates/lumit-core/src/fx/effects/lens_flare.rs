//! Lens flare (docs/08 §3.27, docs/impl/lens-flare.md): ghosts traced
//! through a real lens prescription, and the starburst from the aperture's
//! Fourier diffraction.
//!
//! **In plain terms.** The largest declaration in the catalogue — fifty-odd rows,
//! twenty of them one per piece of glass — and, unusually, almost none of it is
//! arithmetic. What the flare *does* is decided by a **bake**: the prescription
//! is parsed, every ghost path is ray-probed and ranked, and the starburst is
//! transformed, all from these numbers, and all of it lives in
//! [`crate::fx::lens_flare`] rather than here. This file is the declaration and
//! the one short step that turns the panel's rows into
//! [`LensFlareParams`](crate::fx::lens_flare::params::LensFlareParams) — the flat bundle
//! the bake, the CPU reference and the WGSL kernels all read, so the picture is
//! decided in one place.
//!
//! Three things arrive from outside the bag, and each has its own reason:
//!
//! - **The Matte source and the `.lens` file** are a picture and a file, so only
//!   the render knows whether either turned up, and each comes beside the op on
//!   its own list. The prescription is this effect's `AuxKind::LensFile`.
//!   The Matte is no longer the flare's private business: it is the Matte row
//!   every effect has, arriving on the one matte carriage, and the flare is
//!   simply one of the four that claim it inside their own maths — here it
//!   decides *where the light sources are*, not how strong the flare is.
//! - **Lights mode's sources** are the comp's own Light layers at this
//!   frame, which is not a parameter anyone could slide: they are read at resolve
//!   time through the expression context — which already carries the document,
//!   the comp and the time — and pushed into the bag as derived values
//!   ([`LensFlareDef::resolve_derived`]).
//!
//! There is no CPU reference through the single-buffer dispatcher: the flare owns
//! a render pass and its baked tables, and neither reaches a single `&mut [f32]`.
//! So `apply_cpu` keeps its identity default — the passthrough the old
//! `Resolved::LensFlare` arm of `cpu::apply` was (the LUT precedent). The
//! §1.6 oracle is [`crate::fx::lens_flare::cpu::cpu_flare`]/`cpu_combine`, exercised
//! directly from the lumit-gpu tests.

mod groups;
mod lights;

use crate::fx::lens_flare as lf;
use crate::fx::{schema::EnabledCond, schema::EnabledWhen};
use lumit_fx_macros::Effect;

use groups::LENS_FLARE_GROUPS;

pub const LENS_FLARE_ENABLED_WHEN: &[EnabledWhen] = &[
    EnabledWhen {
        param: "light_distance_m",
        on: "depth_m",
        cond: EnabledCond::LayerSet,
    },
    EnabledWhen {
        param: "matte",
        on: "source_type",
        cond: EnabledCond::Or("matte_hides", &EnabledCond::ChoiceIs(1)),
    },
    EnabledWhen {
        param: "sensor_ghosts",
        on: "body",
        cond: EnabledCond::ChoiceIsNot(0),
    },
    EnabledWhen {
        param: "barrel_type",
        on: "barrel",
        cond: EnabledCond::NotNought,
    },
    EnabledWhen {
        param: "matte_invert",
        on: "source_type",
        cond: EnabledCond::Or("matte_hides", &EnabledCond::ChoiceIs(1)),
    },
];

#[derive(Debug, Clone, Copy, PartialEq, Effect)]
#[effect(
    match_name = "lens_flare",
    label = "Lens flare",
    // 11: the ghost-edge diffraction is the knife-edge asymptotic at each
    // ghost's own (derived, and far higher) Fresnel number, so the rim ringing
    // hugs the rim and the broad interference pattern the old mask ladder
    // painted across the frame is gone.
    // 12: Ghost softness crossed from a per cent of the frame diagonal to
    // px@comp. `migrate_percent_to_px` converts an older instance on
    // load, against the comp's own diagonal.
    // 13: the Matte row grew its Invert, the one every other matte row has. It
    // defaults off, which is what every flare saved before it rendered, so
    // `backfill_builtin_params` alone reads an old save forward and nothing
    // moves.
    version = 13,
    category = Stylise,
    cost = Heavy,
    roi = FullFrame,
    // An additive light overlay, the Glow shape.
    premultiplied = true,
    groups = LENS_FLARE_GROUPS,
    enabled_when = LENS_FLARE_ENABLED_WHEN,
    // The flare already declares a parameter called `matte`, and it means
    // something deeper than strength — it is where the flare *detects its
    // sources*. Naming the id claims it inside the flare's own maths and puts it
    // on the one matte carriage; because the row is declared below, none is
    // injected over the top of it.
    matte = (
        "matte",
        "where the flare looks for its light sources, in Matte source mode: the \
         parts of the matte brighter than Detect threshold are the lights, and \
         everything else contributes nothing",
    ),
    // The flare detects its sources from the matte as it is; no Channel choice.
    matte_channel = false,
)]
pub struct LensFlare {
    /// Where the light is, px@comp (point parameters are PIXELS, the
    /// Transform-anchor convention — never % of frame). Open both sides: an
    /// off-frame light keeps flaring. Pairs with `light_y` into one point row
    /// with a crosshair pick (docs/07 §6.1). The schema default is nominal 1080p;
    /// `instantiate_for_raster` centres a fresh instance on the actual comp's
    /// upper-left third (§1.2).
    #[slider(
        label = "Light x",
        min = 0.0,
        max = 3840.0,
        default = 640.0,
        unit = Px
    )]
    pub light_x: f32,

    #[slider(
        label = "Light y",
        min = 0.0,
        max = 2160.0,
        default = 360.0,
        unit = Px
    )]
    pub light_y: f32,

    /// The **half**-width of the emitting area, px@comp like the position. 0 —
    /// the default — is the point source the effect has always had; anything
    /// larger makes it an AREA light whose ghosts take the shape of the source
    /// rather than of a point, because every ray integrates a different point
    /// of the rectangle. Pairs with `source_height` into one row.
    #[slider(
        min = 0.0,
        max = 400.0,
        default = 0.0,
        hard_min = 0.0,
        unit = Px
    )]
    pub source_width: f32,

    #[slider(
        min = 0.0,
        max = 400.0,
        default = 0.0,
        hard_min = 0.0,
        unit = Px
    )]
    pub source_height: f32,

    /// Master gain on everything the effect adds; 0 is the neutral point (a
    /// bit-exact passthrough, pinned by test).
    #[slider(min = 0.0, max = 4.0, default = 1.0, hard_min = 0.0, unit = Raw)]
    pub intensity: f32,

    #[toggle(label = "Ignore camera lens", default = false)]
    pub ignore_camera: bool,

    /// The embedded prescription library (curated to twenty):
    /// real lenses, transcribed patent data, chosen for maximally different flare
    /// characters. Sorted by name; the default is the Master Prime 50, the
    /// reference cine prime the effect was tuned against. A `.lens` file on
    /// [`lens_file`](Self::lens_file) overrides this pick entirely.
    ///
    /// Not clamped here: an out-of-range index is clamped inside `lens_entry`, so
    /// an older save whose index pointed into the old 1299-lens table simply
    /// lands on a valid curated lens.
    #[choice(
        label = "Lens",
        options = crate::fx::lens_library::LENS_OPTIONS,
        default = 16
    )]
    pub lens_model: u32,

    /// A user's own `.lens` prescription (the LUT File pattern): set, it
    /// overrides the Lens pick entirely — the twenty bundled lenses are a curated
    /// palette, and this is the door to everything else (the
    /// PhotonsToPhotos Optical Bench format the parser already reads). Unset,
    /// missing on disk or unparsable degrades to the picked lens — a labelled
    /// fallback, never a fault.
    ///
    /// **Always `None` here, by design.** A file slot is decided by the caller —
    /// only the render knows which prescription actually loaded and what its text
    /// hashes to — so `resolve_into_arena` carries no `Value::File`, and the file
    /// arrives at the GPU pass as half of this effect's aux pair. The row
    /// exists because the panel needs it.
    #[file(filter = ["lens"], filter_name = "Lens prescription")]
    pub lens_file: Option<u32>,

    /// Opens the lens window, shared with Depth of field pro. A lens chosen there
    /// is kept in the effect and wins over both rows above.
    #[action(label = "Edit lens…")]
    pub edit_lens: (),

    /// The working f-stop: stops the iris down from the lens's native f-number.
    /// Wider (a smaller number) grows the ghost discs and softens the starburst
    /// ringing. The default is the default lens's native stop (the Master
    /// Prime is a T1.3), so a dropped-on flare starts wide open and at its
    /// brightest - stopping down dims it honestly.
    #[slider(
        label = "F-stop",
        min = 0.95,
        max = 22.0,
        default = 1.3,
        hard_min = 0.7,
        hard_max = 32.0,
        unit = Raw
    )]
    pub fstop: f32,

    /// Focus distance in metres: shifts the sensor from its calibrated
    /// infinity position by the thin-lens image shift, changing the whole flare's
    /// shape — real flares breathe with focus. Large values are infinity.
    #[slider(
        label = "Focus distance (m)",
        min = 0.3,
        max = 100.0,
        default = 100.0,
        hard_min = 0.05,
        unit = Raw
    )]
    pub focus: f32,

    // ---- The Lens options twirl ----
    /// Horizontal stretch of the whole flare about the frame centre
    /// (1 = spherical, 1.33 / 2 = anamorphic looks).
    #[slider(
        label = "Anamorphic squeeze",
        min = 1.0,
        max = 2.0,
        default = 1.0,
        hard_min = 0.5,
        hard_max = 3.0,
        unit = Raw
    )]
    pub anamorphic: f32,

    /// Iris blade count: the starburst's spike count and the ghost disc shape.
    ///
    /// **Rounded, not floored** — which is what the arena's generic Int
    /// conversion does, so unlike Depth of field's blade count this row needs no
    /// derivation of its own: the old resolve arm rounded here too, and
    /// moving the step would change what a keyframed sweep renders mid-way.
    #[counter(min = 3, max = 16, default = 8, hard_min = 3, hard_max = 16, unit = Raw)]
    pub blades: i32,

    /// Turns the iris. Degrees on a dial (docs/07 §6): turning an iris is the
    /// gesture, not typing a number at it. Unbounded, so it winds through full
    /// turns rather than stopping at 360.
    #[dial(label = "Rotation", default = 0.0, step = 15.0)]
    pub aperture_rotation: f32,

    /// 0 = uncoated (bright neutral ghosts), 1 = full quarter-wave coating
    /// interference (dim, colour-cast ghosts).
    #[slider(min = 0.0, max = 1.0, default = 0.75, hard_min = 0.0, hard_max = 1.0, unit = Raw)]
    pub coating: f32,

    #[slider(min = 0.0, max = 1.0, default = 0.15, hard_min = 0.0, hard_max = 1.0, unit = Raw)]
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

    #[slider(
        label = "Softness",
        min = 0.0,
        max = 1.0,
        default = 0.05,
        hard_min = 0.0,
        hard_max = 1.0,
        unit = Raw
    )]
    pub aperture_softness: f32,

    #[choice(options = ["Iris", "Round", "Star"], default = 0)]
    pub shape: u32,

    #[layer(label = "Aperture", self_default = false)]
    pub aperture: bool,

    #[slider(min = 0.0, max = 1.0, default = 0.0, hard_min = 0.0, hard_max = 1.0, unit = Raw)]
    pub wear: f32,

    #[choice(options = *lf::camera::BODY_OPTIONS, default = 0)]
    pub body: u32,

    #[slider(min = 0.0, max = 1.0, default = 1.0, hard_min = 0.0, hard_max = 2.0, unit = Raw)]
    pub sensor_ghosts: f32,

    #[slider(min = 0.0, max = 1.0, default = 0.0, hard_min = 0.0, hard_max = 1.0, unit = Raw)]
    pub interior_dust: f32,

    #[slider(min = 0.0, max = 1.0, default = 0.0, hard_min = 0.0, hard_max = 1.0, unit = Raw)]
    pub fibres: f32,

    #[slider(min = 0.0, max = 1.0, default = 0.0, hard_min = 0.0, hard_max = 1.0, unit = Raw)]
    pub sensor_dust: f32,

    #[slider(min = 0.0, max = 1.0, default = 1.0, hard_min = 0.0, hard_max = 1.0, unit = Raw)]
    pub dust_strength: f32,

    // ---- One row per glass element ----
    // Each chooses a real AR design for one piece of glass. Twenty is the
    // schema's ceiling; each row's own group says how many elements a lens must
    // have for it to be drawn, so the panel offers exactly as many as the lens
    // does. Left "As the lens file" — the default — a row changes nothing at all.
    /// See the note above: the coating on glass element 1, the front piece.
    #[choice(
        label = "Element 1",
        options = *lf::coating::COATING_DESIGN_OPTIONS,
        default = 0,
        dividers_after = &[0, 1]
    )]
    pub coating_el1: u32,

    #[choice(
        label = "Element 2",
        options = *lf::coating::COATING_DESIGN_OPTIONS,
        default = 0,
        dividers_after = &[0, 1]
    )]
    pub coating_el2: u32,

    #[choice(
        label = "Element 3",
        options = *lf::coating::COATING_DESIGN_OPTIONS,
        default = 0,
        dividers_after = &[0, 1]
    )]
    pub coating_el3: u32,

    #[choice(
        label = "Element 4",
        options = *lf::coating::COATING_DESIGN_OPTIONS,
        default = 0,
        dividers_after = &[0, 1]
    )]
    pub coating_el4: u32,

    #[choice(
        label = "Element 5",
        options = *lf::coating::COATING_DESIGN_OPTIONS,
        default = 0,
        dividers_after = &[0, 1]
    )]
    pub coating_el5: u32,

    #[choice(
        label = "Element 6",
        options = *lf::coating::COATING_DESIGN_OPTIONS,
        default = 0,
        dividers_after = &[0, 1]
    )]
    pub coating_el6: u32,

    #[choice(
        label = "Element 7",
        options = *lf::coating::COATING_DESIGN_OPTIONS,
        default = 0,
        dividers_after = &[0, 1]
    )]
    pub coating_el7: u32,

    #[choice(
        label = "Element 8",
        options = *lf::coating::COATING_DESIGN_OPTIONS,
        default = 0,
        dividers_after = &[0, 1]
    )]
    pub coating_el8: u32,

    #[choice(
        label = "Element 9",
        options = *lf::coating::COATING_DESIGN_OPTIONS,
        default = 0,
        dividers_after = &[0, 1]
    )]
    pub coating_el9: u32,

    #[choice(
        label = "Element 10",
        options = *lf::coating::COATING_DESIGN_OPTIONS,
        default = 0,
        dividers_after = &[0, 1]
    )]
    pub coating_el10: u32,

    #[choice(
        label = "Element 11",
        options = *lf::coating::COATING_DESIGN_OPTIONS,
        default = 0,
        dividers_after = &[0, 1]
    )]
    pub coating_el11: u32,

    #[choice(
        label = "Element 12",
        options = *lf::coating::COATING_DESIGN_OPTIONS,
        default = 0,
        dividers_after = &[0, 1]
    )]
    pub coating_el12: u32,

    #[choice(
        label = "Element 13",
        options = *lf::coating::COATING_DESIGN_OPTIONS,
        default = 0,
        dividers_after = &[0, 1]
    )]
    pub coating_el13: u32,

    #[choice(
        label = "Element 14",
        options = *lf::coating::COATING_DESIGN_OPTIONS,
        default = 0,
        dividers_after = &[0, 1]
    )]
    pub coating_el14: u32,

    #[choice(
        label = "Element 15",
        options = *lf::coating::COATING_DESIGN_OPTIONS,
        default = 0,
        dividers_after = &[0, 1]
    )]
    pub coating_el15: u32,

    #[choice(
        label = "Element 16",
        options = *lf::coating::COATING_DESIGN_OPTIONS,
        default = 0,
        dividers_after = &[0, 1]
    )]
    pub coating_el16: u32,

    #[choice(
        label = "Element 17",
        options = *lf::coating::COATING_DESIGN_OPTIONS,
        default = 0,
        dividers_after = &[0, 1]
    )]
    pub coating_el17: u32,

    #[choice(
        label = "Element 18",
        options = *lf::coating::COATING_DESIGN_OPTIONS,
        default = 0,
        dividers_after = &[0, 1]
    )]
    pub coating_el18: u32,

    #[choice(
        label = "Element 19",
        options = *lf::coating::COATING_DESIGN_OPTIONS,
        default = 0,
        dividers_after = &[0, 1]
    )]
    pub coating_el19: u32,

    #[choice(
        label = "Element 20",
        options = *lf::coating::COATING_DESIGN_OPTIONS,
        default = 0,
        dividers_after = &[0, 1]
    )]
    pub coating_el20: u32,

    #[slider(min = 0.0, max = 4.0, default = 1.0, hard_min = 0.0, unit = Raw)]
    pub ghost_intensity: f32,

    #[colour(default = [1.0, 1.0, 1.0, 1.0], min = 0.0, max = 4.0)]
    pub ghost_tint: [f32; 4],

    /// Box-blur radius in px@comp: a touch of
    /// out-of-focus softness. A blur radius is a distance, so it is pixels and
    /// not a share of the frame diagonal. This row was the last exception to
    /// that rule.
    ///
    /// The declared default and the two range ends are the old per cents at the
    /// schema's nominal 1080p frame — 0.02 %, 1 % and a hard 2 % of a 2202.9 px
    /// diagonal — so the shipped picture is the shipped picture and the dial
    /// still runs the same distance. 0.44 px rounds to no blur at all, and that
    /// is deliberate: with the vertex-smoothed density and the multisampled
    /// raster the geometry no longer needs hiding, so the default is taste, not
    /// cover, and 0 stays a usable, clean setting.
    #[slider(min = 0.0, max = 22.0, default = 0.44, hard_min = 0.0, hard_max = 44.0, unit = Px)]
    pub ghost_softness: f32,

    /// How many of the brightest-ranked ghost pairs render. The cap survives by
    /// rank, so turning it down drops the dimmest ghosts first.
    #[counter(min = 0, max = 150, default = 60, hard_min = 0, hard_max = 200, unit = Raw)]
    pub max_ghosts: i32,

    /// Ray-budget multiplier on the Quality tier's pupil grid (owner-asked):
    /// the tiers pick a sensible base and this dial hands the trade
    /// to the user — a lens whose ghost rims still show their cells buys more rays
    /// without jumping a whole tier, a preview buys fewer. Frame-time, never
    /// rebakes; 1 is the tier as shipped.
    #[slider(min = 0.25, max = 2.0, default = 1.0, hard_min = 0.25, hard_max = 4.0, unit = Raw)]
    pub detail: f32,

    /// Scales each traced wavelength's offset from the spectrum midpoint: 0 is a
    /// monochrome trace (no fringing), 1 physical, 2 doubled.
    #[slider(min = 0.0, max = 2.0, default = 1.0, hard_min = 0.0, unit = Raw)]
    pub dispersion: f32,

    #[slider(min = 0.0, max = 4.0, default = 1.0, hard_min = 0.0, unit = Raw)]
    pub starburst_intensity: f32,

    /// Scales the WHOLE flare about the optical centre — ghost train and
    /// starburst together (owner pass 2).
    #[slider(min = 0.1, max = 4.0, default = 1.0, hard_min = 0.05, hard_max = 20.0, unit = Raw)]
    pub scale: f32,

    #[slider(min = 0.0, max = 4.0, default = 0.25, hard_min = 0.0, unit = Raw)]
    pub glare: f32,

    #[slider(min = 0.0, max = 4.0, default = 0.0, hard_min = 0.0, unit = Raw)]
    pub rings: f32,

    #[slider(
        min = 0.5,
        max = 10.0,
        default = 2.0,
        hard_min = 0.05,
        hard_max = 45.0,
        unit = Degrees
    )]
    pub ring_size: f32,

    #[slider(min = 0.0, max = 4.0, default = 0.0, hard_min = 0.0, unit = Raw)]
    pub barrel: f32,

    #[choice(label = "Barrel type", options = ["Drawn", "Traced"], default = 0)]
    pub barrel_type: u32,

    #[slider(min = 0.0, max = 4.0, default = 0.0, hard_min = 0.0, unit = Raw)]
    pub edge_bloom: f32,

    #[toggle(label = "Left edge", default = true)]
    pub sensor_edge_left: bool,

    #[toggle(label = "Right edge", default = true)]
    pub sensor_edge_right: bool,

    #[toggle(label = "Top edge", default = true)]
    pub sensor_edge_top: bool,

    #[toggle(label = "Bottom edge", default = true)]
    pub sensor_edge_bottom: bool,

    // ---- Source ----
    /// Where the light comes from: Manual (the light point above), Matte (bright
    /// sources detected in a referenced layer), or **Lights** — the comp's own
    /// Light layers, which reach the maths through
    /// [`LensFlareDef::resolve_derived`] rather than through a row.
    #[choice(
        label = "Source",
        options = ["Manual light", "Matte", "Lights"],
        default = 0
    )]
    pub source_type: u32,

    /// The layer whose brightest sources spawn the flares (impl note §6); unset is
    /// a labelled no-flare, never a fault. `self_default`: a fresh flare
    /// points at its OWN layer, because "flare the lights in this picture" is what
    /// asking for a matte source nearly always means — and on an adjustment layer
    /// that reads the composite of everything below, so the effect works there
    /// without hunting for another layer to point at.
    ///
    /// **Always `false` here, by design.** A Layer binding is decided by the
    /// caller — only the render knows which layer was actually rendered — so
    /// `resolve_into_arena` carries no `Value::Layer`, and the matte arrives at
    /// the GPU pass as half of this effect's aux pair. The row exists
    /// because the panel needs it; the trace never asks the bag whether it is
    /// bound, because a missing matte simply detects no sources.
    ///
    /// **Labelled "Matte", not "Matte layer"**: the uniform row's word,
    /// shared with every other effect's matte. The stored id was already `matte`,
    /// so nothing but the label moves.
    #[layer(label = "Matte", self_default = true)]
    pub matte: bool,

    /// The uniform matte row's **Invert**, which this row was the last
    /// one missing. On, detection reads `1 − rgb` of the matte, so the DARK
    /// parts of it are the lights: a black-on-white shape flares its shape
    /// without anyone having to add an Invert effect to the matte layer.
    ///
    /// Applied where the flare's matte is read — the detect kernel and its CPU
    /// oracle — rather than at the dispatch seam's `matte_prepare`, because the
    /// flare's matte is a *picture* it takes colour from, not a strength ramp:
    /// the seam's pass would flatten it to grey and clamp its over-range
    /// highlights away, and Threshold is an absolute scene-linear luma. One
    /// line, both twins, by the rule that an effect owning its matte reads the
    /// raw RGBA and does its own Invert (Displacement map does the same).
    ///
    /// Off by default: what every flare saved before v13 detected, it still
    /// detects.
    #[toggle(label = "Invert", default = false)]
    pub matte_invert: bool,

    /// Multiplies every light's colour, in every source mode: in Manual
    /// it IS the flare's colour; in Matte it tints whatever the sources
    /// contribute. Scene-linear, and open above 1 so an HDR tint can push a flare
    /// hotter. Alpha unused.
    #[colour(default = [1.0, 1.0, 1.0, 1.0], min = 0.0, max = 4.0)]
    pub light_tint: [f32; 4],

    /// On: a detected source's own colour tints its flare (a warm practical
    /// flares warm). Off: every source flares white through Light tint alone,
    /// which is what a matte used purely as a *position* mask wants.
    #[toggle(default = true)]
    pub use_source_colour: bool,

    #[counter(min = 1, max = 16, default = 16, hard_min = 1, hard_max = 16, unit = Raw)]
    pub max_lights: i32,

    /// The absolute scene-linear luma a pixel must EXCEED to flare: at 1.0
    /// only over-range highlights, at 0.0 anything brighter than black — black
    /// itself never. The slider is normalised 0–1; typing goes above.
    #[slider(min = 0.0, max = 1.0, default = 1.0, hard_min = 0.0, unit = Raw)]
    pub threshold: f32,

    /// Half-width of the soft gate around the threshold.
    #[slider(min = 0.0, max = 1.0, default = 0.25, hard_min = 0.0, unit = Raw)]
    pub threshold_softness: f32,

    /// Distance in metres per pixel, from a 3D precomp's Scene depth or Depth
    /// of field pro. Set, a light with something nearer in front of it makes no
    /// flare, and each light's starburst fades as it goes out of focus.
    /// Decided by the render, so always `false` here.
    #[layer(label = "Depth", self_default = false)]
    pub depth_m: bool,

    /// How far away a placed light is, metres, read against the Depth. A
    /// found light sits at the depth under it.
    #[slider(
        label = "Light distance (m)",
        min = 1.0,
        max = 1000.0,
        default = 1000.0,
        hard_min = 0.01,
        unit = Raw
    )]
    pub light_distance_m: f32,

    #[slider(min = 0.0, max = 1.0, default = 0.0, hard_min = 0.0, hard_max = 1.0, unit = Raw)]
    pub hood: f32,

    #[toggle(label = "Matte hides lights", default = false)]
    pub matte_hides: bool,

    /// The ray-grid density and traced wavelength count; Draft renders the flare
    /// buffer at half resolution.
    #[choice(options = ["Draft", "Normal", "High", "Ultra"], default = 1)]
    pub quality: u32,

    /// How the flare element combines with the layer under it (replacing the
    /// old Transparent/Black Background pair). The curated light-combine set
    /// Echo offers, for the same reason (T21): the HSL / burn / dodge modes are
    /// ill-defined on a premultiplied light overlay. Normal heads the list, then a
    /// divider, because it is the one mode that REPLACES the layer — the flare on
    /// its own opaque black, which is what Background = Black existed to export.
    /// Default Add: the behaviour every flare had before this menu, so nothing
    /// anyone had built moves.
    #[choice(
        options = *lf::params::BLEND_OPTIONS,
        default = lf::params::BLEND_ADD,
        dividers_after = &[0]
    )]
    pub blend: u32,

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

impl LensFlare {
    /// Every element's coating choice as the trace's array, each clamped
    /// to the palette. A row the panel never showed (this lens has fewer elements)
    /// reads its default and leaves the prescription's own column alone, so an
    /// unset row and a missing row are the same thing.
    fn coating_elements(self) -> [u32; lf::coating::MAX_COATING_ELEMENTS] {
        let chosen = [
            self.coating_el1,
            self.coating_el2,
            self.coating_el3,
            self.coating_el4,
            self.coating_el5,
            self.coating_el6,
            self.coating_el7,
            self.coating_el8,
            self.coating_el9,
            self.coating_el10,
            self.coating_el11,
            self.coating_el12,
            self.coating_el13,
            self.coating_el14,
            self.coating_el15,
            self.coating_el16,
            self.coating_el17,
            self.coating_el18,
            self.coating_el19,
            self.coating_el20,
        ];
        chosen.map(|c| c.min(lf::coating::COATING_DESIGNS - 1))
    }

    /// What the bake and the kernels want (docs/impl/effect-registry.md §2.4),
    /// derived exactly as the old resolve arm derived it — every clamp in the same
    /// place, so a saved project renders the picture it always rendered.
    ///
    /// `lights` and `light_count` are [`Self::lights_of`]: Lights mode's sources,
    /// which are not parameters and so cannot be read off `self`.
    pub fn packed(
        self,
        lights: [lf::params::FlareLight; lf::params::MAX_SOURCES],
        light_count: u32,
    ) -> lf::params::LensFlareParams {
        lf::params::LensFlareParams {
            // Already raster pixels: the declared `Px` unit is what carries the
            // §2.3 preview factor, and what `rescale_spatial` moves again if the
            // stack is reused at another size.
            light: [self.light_x, self.light_y],
            source_size: [self.source_width.max(0.0), self.source_height.max(0.0)],
            lights,
            light_count,
            intensity: self.intensity.max(0.0),
            lens: self.lens_model,
            fstop: self.fstop.clamp(0.7, 32.0),
            focus_m: self.focus.max(0.2),
            blades: self.blades.clamp(3, 16) as u32,
            aperture_rotation_deg: self.aperture_rotation,
            roundness: self.roundness.clamp(0.0, 1.0),
            aperture_softness: self.aperture_softness.clamp(0.0, 1.0),
            coating_elements: self.coating_elements(),
            ghost_intensity: self.ghost_intensity.max(0.0),
            // px@comp: raster pixels by the time it is here, the
            // §2.3 preview factor included, and capped where the blur is.
            ghost_softness: self
                .ghost_softness
                .clamp(0.0, lf::cpu::MAX_BLUR_RADIUS_PX as f32),
            max_ghosts: self.max_ghosts.clamp(0, 200) as u32,
            dispersion: self.dispersion.max(0.0),
            coating: self.coating.clamp(0.0, 1.0),
            starburst_intensity: self.starburst_intensity.max(0.0),
            scale: self.scale.clamp(0.05, 20.0),
            // Lights (2) is the last mode; an index past the menu clamps rather
            // than faulting.
            source: self.source_type.min(2),
            threshold: self.threshold.max(0.0),
            threshold_softness: lf::detect::threshold_fade(self.threshold, self.threshold_softness),
            // Scene-linear RGB, clamped at zero below and open above (an HDR tint
            // pushes the flare hotter). Alpha unused.
            light_tint: [
                self.light_tint[0].max(0.0),
                self.light_tint[1].max(0.0),
                self.light_tint[2].max(0.0),
            ],
            use_source_colour: self.use_source_colour,
            matte_invert: self.matte_invert,
            anamorphic: self.anamorphic.clamp(0.5, 3.0),
            quality: self.quality.min(3),
            detail: self.detail.clamp(0.25, 4.0),
            // An index past the menu clamps to the last option; a project saved
            // before the menu existed is migrated by `backfill_builtin_params`.
            blend: self.blend.min(lf::params::BLEND_OPTIONS.len() as u32 - 1),
            mix: (self.mix / 100.0).clamp(0.0, 1.0),
            extras: lf::params::FlareExtras {
                max_lights: self.max_lights.clamp(1, lf::params::MAX_SOURCES as i32) as u32,
                hood: self.hood.clamp(0.0, 1.0),
                matte_hides: self.matte_hides,
                glare: self.glare.max(0.0),
                rings: self.rings.max(0.0),
                ring_size_deg: self.ring_size.clamp(0.05, 45.0),
                edge_bloom: self.edge_bloom.max(0.0),
                barrel: self.barrel.max(0.0),
                barrel_type: self.barrel_type.min(1),
                sensor_edges: [
                    self.sensor_edge_left,
                    self.sensor_edge_right,
                    self.sensor_edge_top,
                    self.sensor_edge_bottom,
                ],
                ghost_tint: [
                    self.ghost_tint[0].max(0.0),
                    self.ghost_tint[1].max(0.0),
                    self.ghost_tint[2].max(0.0),
                ],
                body: self.body.min(lf::camera::BODY_OPTIONS.len() as u32 - 1),
                sensor_ghosts: self.sensor_ghosts.clamp(0.0, 2.0),
                shape: self.shape.min(2),
                wear: self.wear.clamp(0.0, 1.0),
                interior_dust: self.interior_dust.clamp(0.0, 1.0),
                fibres: self.fibres.clamp(0.0, 1.0),
                sensor_dust: self.sensor_dust.clamp(0.0, 1.0),
                dust_strength: self.dust_strength.clamp(0.0, 1.0),
                sensor_w_mm: lf::params::SENSOR_MM[0],
                aperture_key: 0,
                round_stops: self.round_stops.clamp(0.0, 16.0),
            },
        }
    }
}

/// The Lens flare's behaviour: no CPU reference through the single-image
/// dispatcher (the flare is a render pass over baked tables), so `apply_cpu`
/// keeps its identity default — the passthrough the old `Resolved::LensFlare` arm
/// was.
pub struct LensFlareDef;
