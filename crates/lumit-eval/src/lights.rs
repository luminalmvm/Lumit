use std::sync::Arc;

use lumit_core::model::{Composition, Document};
use uuid::Uuid;

use crate::{feed_f64, feed_layer, Quality, SourceStamper};

/// The comp's lights (docs/06). Hashed once here rather than per
/// layer, because a light shades every layer that accepts it — and hashed
/// only when the comp actually has one, so every key made before lighting
/// existed stays valid. A Light layer draws no pixels of its own, so
/// nothing else in this walk would notice it moving.
pub(crate) fn feed_lights(
    h: &mut blake3::Hasher,
    doc: &Arc<Document>,
    comp: &Composition,
    t: f64,
    quality: Quality,
    stamper: &dyn SourceStamper,
    visited: &mut Vec<Uuid>,
) -> Option<()> {
    // A box of smoke is read from its whole walk, whose rows and sources all feed
    // this name. Its layer may have no picture for the rest of this walk to notice.
    let dressed = lumit_core::planes::dressed::at(doc, comp, t);
    let (seen_doc, seen) = dressed.as_ref().map_or((doc, comp), |(d, c)| (d, c));
    let clocks = lumit_core::group::retime::GroupClocks::new(seen);
    for layer in &seen.layers {
        if let Some(e) = lumit_core::fx::effects::smoke::on_layer(layer) {
            let lt = clocks.local_time(layer, t);
            h.update(b"smoke/");
            h.update(&lumit_core::fx::effects::smoke::definition(
                seen_doc, seen, layer, e,
            ));
            lumit_core::feed_json::feed_json(h, e);
            lumit_core::feed_json::feed_json(h, &layer.transform);
            feed_f64(h, layer.source_time_at(lt));
        }
        if let Some(e) = lumit_core::fx::effects::cloud::on_layer(layer) {
            let lt = clocks.local_time(layer, t);
            h.update(b"cloud/");
            lumit_core::feed_json::feed_json(h, e);
            lumit_core::feed_json::feed_json(h, &layer.transform);
            feed_f64(h, layer.source_time_at(lt));
            if let Some(map) = lumit_core::fx::effects::cloud::coverage_map(seen, layer, e) {
                let mt = clocks.local_time(map, t);
                feed_layer(h, seen_doc, seen, map, t, mt, quality, stamper, visited)?;
            }
        }
    }
    if let Some(lens) = lumit_core::fx::optics::state::LensState::at(doc, comp, t) {
        let text = lumit_core::fx::optics::state::camera_lens_text(comp, t);
        h.update(format!("lens/{lens:?}{text:?}").as_bytes());
    }
    // The environment, fed only when there is one, its picture with it, as
    // the walk leaves out a layer that isn't drawn.
    if let Some(e) = feed_lighting(h, doc, comp, t, stamper) {
        let shown = e
            .background_source
            .filter(|id| e.background && *id != e.source);
        if let Some(backdrop) = shown {
            h.update(b"backdrop/");
            h.update(backdrop.as_bytes());
        }
        for source in comp
            .layers
            .iter()
            .filter(|l| l.id == e.source || Some(l.id) == shown)
        {
            let lt = clocks.local_time(source, t);
            super::moments::feed_own_moments(h, doc, comp, source, t, quality, stamper, visited)?;
            feed_layer(h, doc, comp, source, t, lt, quality, stamper, visited)?;
        }
    }
    Some(())
}

fn feed_lighting(
    h: &mut blake3::Hasher,
    doc: &Arc<Document>,
    comp: &Composition,
    t: f64,
    stamper: &dyn SourceStamper,
) -> Option<lumit_core::environment::ResolvedEnvironment> {
    let context = lumit_core::model::comp_context(doc, comp, t);
    let read = lumit_core::model::context_reader(&context, t);
    let lights = comp.lights_at(
        t,
        &read,
        stamper.solves().map(|store| (doc, store)),
        doc.colour_mixing,
    );
    if !lights.is_empty() {
        h.update(b"lights/");
        if let lumit_core::model::CompLighting::AfterEffects { linear } = comp.lighting {
            h.update(b"after-effects/");
            h.update(&[u8::from(linear)]);
        }
        for l in &lights {
            h.update(&[match l.kind {
                lumit_core::model::LightKind::Point => 0u8,
                lumit_core::model::LightKind::Spot => 1,
                lumit_core::model::LightKind::Area => 2,
                lumit_core::model::LightKind::Parallel => 3,
                lumit_core::model::LightKind::Ambient => 4,
                lumit_core::model::LightKind::Environment => 5,
            }]);
            h.update(&[l.falloff as u8, u8::from(l.legacy_shape)]);
            for v in [
                l.position.0,
                l.position.1,
                l.z,
                l.half_size.0,
                l.half_size.1,
                l.cone_deg,
                l.rotation_deg,
                l.rotation_x_deg,
                l.rotation_y_deg,
                l.falloff_px,
                l.cone_feather,
                l.radius_px,
                f64::from(l.gain),
            ] {
                feed_f64(h, v);
            }
            l.colour.iter().for_each(|c| feed_f64(h, f64::from(*c)));
            if l.shadow_darkness > 0.0 {
                h.update(b"shadows/");
                feed_f64(h, f64::from(l.shadow_darkness));
                feed_f64(h, f64::from(l.shadow_diffusion));
            }
            l.haze.cache_key(|v| feed_f64(h, f64::from(v)));
        }
    }
    let environment = comp.environment_at(
        t,
        &read,
        stamper.solves().map(|store| (doc, store)),
        doc.colour_mixing,
    );
    if let Some(e) = &environment {
        h.update(b"environment/");
        let (x, y, z) = e.rotation_deg;
        for v in [x, y, z, f64::from(e.blur)] {
            feed_f64(h, v);
        }
        e.colour.iter().for_each(|c| feed_f64(h, f64::from(*c)));
        h.update(&[u8::from(e.background)]);
        if let lumit_core::model::CompLighting::AfterEffects { linear } = comp.lighting {
            h.update(&[u8::from(linear)]);
        }
    }
    environment
}

pub(crate) fn feed_view_then(
    h: &mut blake3::Hasher,
    doc: &Arc<Document>,
    (comp, seen_at): (&Composition, f64),
    stamper: &dyn SourceStamper,
) {
    let moves = |l: &lumit_core::model::Layer| {
        l.is_light() || matches!(l.kind, lumit_core::model::LayerKind::Camera { .. })
    };
    if comp.layers.iter().any(moves) {
        h.update(b"view-then/");
        crate::feed_camera(h, doc, comp, seen_at, stamper);
        feed_lighting(h, doc, comp, seen_at, stamper);
    }
    feed_shadow_sides(h, doc, comp, seen_at);
}

pub(crate) fn feed_shadow_sides(
    h: &mut blake3::Hasher,
    doc: &Arc<Document>,
    comp: &Composition,
    t: f64,
) {
    if let Some([layers, haze]) = lumit_core::shadow_size::sides(doc, comp, t) {
        h.update(b"shadow-sides");
        h.update(&layers.to_le_bytes());
        h.update(&haze.to_le_bytes());
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use lumit_core::camera_lens::CameraLens;
    use lumit_core::camera_options::CameraOptions;
    use lumit_core::model::{Document, LayerKind};
    use std::sync::Arc;

    struct NoFootage;
    impl crate::SourceStamper for NoFootage {
        fn stamp(&self, _: uuid::Uuid, _: f64, _: bool) -> Option<(String, u64)> {
            None
        }
    }

    fn lens(o: &mut CameraOptions) -> &mut CameraLens {
        o.lens.get_or_insert_with(|| {
            Box::new(CameraLens {
                drives: true,
                lens_model: 17,
                kept: None,
                character: 1.0,
            })
        })
    }

    #[test]
    fn each_lens_setting_renames_the_frame_it_drives() {
        let mut doc = Document::new();
        let (id, ops) = lumit_core::edits::new_comp_ops(&doc, Default::default(), None);
        for op in &ops {
            lumit_core::ops::apply(&mut doc, op).unwrap();
        }
        let comp = doc.comp_mut(id).unwrap();
        let camera = lumit_core::edits::fresh_camera(comp, "Camera".into(), None);
        comp.layers.push(camera);
        let key = |edit: &dyn Fn(&mut CameraOptions)| {
            let mut doc = doc.clone();
            let comp = doc.comp_mut(id).unwrap();
            if let LayerKind::Camera { options, .. } = &mut comp.layers[0].kind {
                edit(options);
            }
            let comp = comp.clone();
            crate::comp_frame_key(
                &Arc::new(doc),
                &comp,
                0.5,
                crate::Quality::default(),
                &NoFootage,
            )
            .unwrap()
        };
        let none = key(&|_| {});
        let driving = key(&|o| {
            lens(o);
        });
        assert_eq!(none, key(&|o| lens(o).drives = false));
        let changed = [
            key(&|o| lens(o).lens_model = 18),
            key(&|o| lens(o).lens_model = lumit_core::fx::optics::profile::TABLE_BASE),
            key(&|o| lens(o).character = 0.5),
            key(&|o| {
                lens(o);
                o.aperture = lumit_core::anim::Property::fixed(o.aperture.value_at(0.0) * 2.0);
            }),
            key(&|o| {
                lens(o);
                o.film_size_mm *= 0.5;
            }),
        ];
        assert_ne!(none, driving);
        for k in changed {
            assert_ne!(driving, k);
        }
    }
}
