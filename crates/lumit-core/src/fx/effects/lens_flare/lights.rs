use super::{LensFlare, LensFlareDef};
use crate::fx::lens_flare as lf;
use crate::fx::{
    params::ParamId, params::Params, params::Value, registry::EffectDef, registry::EffectMetadata,
    registry::ResolveCx, schema::EffectSchema,
};
use crate::model::EffectValue;

impl LensFlare {
    /// How many Lights-mode sources this frame resolved — never a panel
    /// row, and 0 in every other mode.
    pub const DERIVED_LIGHT_COUNT: ParamId = ParamId::new("derived.light_count");

    pub const DERIVED_SENSOR_MM: ParamId = ParamId::new("derived.sensor_mm");

    pub const DERIVED_PX_SCALE: ParamId = ParamId::new("derived.px_scale");

    /// One Lights-mode source's two derived entries: its geometry as
    /// `(x, y, half_width, half_height)` in **raster pixels**, and its colour as
    /// `(r, g, b, 0)` with the light's own intensity already folded in.
    ///
    /// Two [`Value::Colour`]s rather than seven floats because a colour is the
    /// arena's widest value and a light is seven numbers: two entries a light
    /// instead of seven, and the fixed sixteen ids below mean the bag never
    /// allocates a name. Only the sources that actually exist are pushed, so a
    /// Manual or Matte flare carries none of this at all.
    ///
    /// Spelled out rather than formatted, exactly as
    /// [`COATING_ELEMENT_IDS`](crate::fx::lens_flare::coating::COATING_ELEMENT_IDS) is, so
    /// a typo is a compile error.
    pub const DERIVED_LIGHTS: [(ParamId, ParamId); lf::params::MAX_SOURCES] = [
        (
            ParamId::new("derived.light0"),
            ParamId::new("derived.light0_rgb"),
        ),
        (
            ParamId::new("derived.light1"),
            ParamId::new("derived.light1_rgb"),
        ),
        (
            ParamId::new("derived.light2"),
            ParamId::new("derived.light2_rgb"),
        ),
        (
            ParamId::new("derived.light3"),
            ParamId::new("derived.light3_rgb"),
        ),
        (
            ParamId::new("derived.light4"),
            ParamId::new("derived.light4_rgb"),
        ),
        (
            ParamId::new("derived.light5"),
            ParamId::new("derived.light5_rgb"),
        ),
        (
            ParamId::new("derived.light6"),
            ParamId::new("derived.light6_rgb"),
        ),
        (
            ParamId::new("derived.light7"),
            ParamId::new("derived.light7_rgb"),
        ),
        (
            ParamId::new("derived.light8"),
            ParamId::new("derived.light8_rgb"),
        ),
        (
            ParamId::new("derived.light9"),
            ParamId::new("derived.light9_rgb"),
        ),
        (
            ParamId::new("derived.light10"),
            ParamId::new("derived.light10_rgb"),
        ),
        (
            ParamId::new("derived.light11"),
            ParamId::new("derived.light11_rgb"),
        ),
        (
            ParamId::new("derived.light12"),
            ParamId::new("derived.light12_rgb"),
        ),
        (
            ParamId::new("derived.light13"),
            ParamId::new("derived.light13_rgb"),
        ),
        (
            ParamId::new("derived.light14"),
            ParamId::new("derived.light14_rgb"),
        ),
        (
            ParamId::new("derived.light15"),
            ParamId::new("derived.light15_rgb"),
        ),
    ];

    /// The geometry half of every [`Self::DERIVED_LIGHTS`] pair — the sixteen
    /// ids whose values are raster-pixel lengths and so must follow the raster
    /// under [`ResolvedStack::rescale_spatial`](crate::fx::params::ResolvedStack::rescale_spatial).
    /// The colour half is deliberately absent: `(r, g, b, 0)` is not a length.
    /// Built from the pairs rather than spelled a second time, so the two lists
    /// cannot drift apart.
    pub const DERIVED_LIGHT_GEOMETRY: [ParamId; lf::params::MAX_SOURCES] = {
        let mut ids = [ParamId(0); lf::params::MAX_SOURCES];
        let mut i = 0;
        while i < lf::params::MAX_SOURCES {
            ids[i] = Self::DERIVED_LIGHTS[i].0;
            i += 1;
        }
        ids
    };

    /// The Lights-mode sources out of a resolved bag — [`Self::packed`]'s
    /// missing argument, so no caller has to know the ids. Empty in Manual and
    /// Matte modes, which is exactly what the old resolve arm left there.
    pub fn lights_of(p: Params<'_>) -> ([lf::params::FlareLight; lf::params::MAX_SOURCES], u32) {
        let mut lights = [lf::params::DEAD_LIGHT; lf::params::MAX_SOURCES];
        let count = p
            .int(Self::DERIVED_LIGHT_COUNT, 0)
            .clamp(0, lf::params::MAX_SOURCES as i32) as u32;
        for (i, slot) in lights.iter_mut().take(count as usize).enumerate() {
            let (geom, rgb) = Self::DERIVED_LIGHTS[i];
            let g = p.colour(geom, [0.0; 4]);
            let c = p.colour(rgb, [0.0; 4]);
            *slot = lf::params::FlareLight {
                pos: [g[0], g[1]],
                rgb: [c[0], c[1], c[2]],
                extent: [g[2], g[3]],
            };
        }
        (lights, count)
    }
}

impl EffectDef for LensFlareDef {
    fn follows_lens(
        &self,
        _: &crate::model::EffectInstance,
    ) -> &'static [(&'static str, crate::fx::optics::state::LensRole)] {
        use crate::fx::optics::state::LensRole as R;
        &[
            ("lens_model", R::Lens),
            ("fstop", R::FStop),
            ("focus", R::FocusM),
            ("blades", R::Blades),
            ("roundness", R::Roundness),
            ("round_stops", R::RoundStops),
            ("aperture_rotation", R::IrisRotation),
            ("wear", R::Wear),
        ]
    }

    fn schema(&self) -> &'static EffectSchema {
        &<LensFlare as EffectMetadata>::SCHEMA
    }

    fn depth_inputs(&self) -> &'static [&'static str] {
        &["depth_m"]
    }

    fn graph_layer_row(&self) -> Option<&'static str> {
        Some("depth_m")
    }

    fn rows_without_socket(&self) -> &'static [&'static str] {
        &["aperture"]
    }

    /// **Lights mode's sources**: the comp's own Light layers,
    /// resolved here because the expression context already carries the document,
    /// the comp and the time — everything needed, and nothing new to thread.
    ///
    /// Positions and extents go in RASTER pixels, so they ride the same preview
    /// factor the Manual position does and `manual_light` turns both into
    /// fractions in one place. Nothing at all is pushed in Manual or Matte mode,
    /// which is the empty list the old arm left there — and a comp with no lights
    /// flares with nothing rather than falling back to the Manual point, which
    /// would put a flare somewhere nobody asked for.
    fn resolve_derived(&self, cx: &ResolveCx<'_>, push: &mut dyn FnMut(ParamId, Value)) {
        if let Some(mm) = crate::fx::optics::state::sensor_mm(cx.inst, &cx.context) {
            push(LensFlare::DERIVED_SENSOR_MM, Value::Float(mm));
        }
        let source = match cx.inst.param("source_type") {
            Some(EffectValue::Choice(c)) => *c,
            _ => 0,
        };
        if source == 1 {
            push(LensFlare::DERIVED_PX_SCALE, Value::Float(cx.px_scale));
        }
        if source != 2 {
            return;
        }
        let Some(owner) = cx.context.comp.and_then(|id| cx.context.document.comp(id)) else {
            return;
        };
        let mut count = 0u32;
        // An ambient light is not anywhere, so it has no place to flare from.
        let t = cx.context.comp_time;
        let read = crate::model::context_reader(&cx.context, t);
        let solves = crate::track::solve_store().map(|store| (&cx.context.document, store));
        let placed = owner
            .lights_at(t, &read, solves, cx.context.document.colour_mixing)
            .into_iter();
        let view = crate::fx::flare::view::View::at(&cx.context.document, owner, t);
        for resolved in placed.filter(|l| l.kind != crate::model::LightKind::Ambient) {
            let Some(&(geom, rgb)) = LensFlare::DERIVED_LIGHTS.get(count as usize) else {
                break;
            };
            let Some(seen) = view.place(&resolved, cx.px_scale) else {
                continue;
            };
            push(geom, Value::Colour(seen));
            push(
                rgb,
                Value::Colour([
                    // A negative light takes light away, which a flare cannot.
                    resolved.colour[0].max(0.0),
                    resolved.colour[1].max(0.0),
                    resolved.colour[2].max(0.0),
                    0.0,
                ]),
            );
            count += 1;
        }
        push(LensFlare::DERIVED_LIGHT_COUNT, Value::Int(count as i32));
    }

    /// Each light's `(x, y, half_w, half_h)` is raster pixels and follows the
    /// raster; its `(r, g, b, 0)` and the count do not.
    fn derived_spatial(&self) -> &'static [ParamId] {
        &LensFlare::DERIVED_LIGHT_GEOMETRY
    }
}
