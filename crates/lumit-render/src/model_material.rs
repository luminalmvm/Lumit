use std::borrow::Cow;
use std::sync::Arc;

use lumit_core::expression::ExpressionContext;
use lumit_core::model::{Document, EffectInstance, EffectValue, Layer, LayerKind};
use lumit_core::model_layer::ModelSettings;
use lumit_core::model_material::{index_of, material_id, MATCH_NAME};
use lumit_scene::{AlphaMode, Material, ModelScene};
use uuid::Uuid;

use crate::draw::{DofInputDraw, LayerInputDraw};

/// The rows that take a layer's picture, in the order the mesh pass takes
/// them: base colour, emission, opacity and normal.
const PICTURES: [&str; 4] = [
    "base_colour_layer",
    "emission_layer",
    "opacity_layer",
    "normal_layer",
];

/// A scene's materials, or for one with none the default the mesh pass
/// draws it with, so it still has rows to colour. A volume has no faces to colour.
pub(crate) fn materials_of(scene: &ModelScene) -> Cow<'_, [Material]> {
    match scene.materials.is_empty() {
        true if scene.meshes.is_empty() => Cow::Borrowed(&[]),
        true => Cow::Owned(vec![Material::default()]),
        false => Cow::Borrowed(&scene.materials),
    }
}

/// The rows the layer keeps for file material `i`: by the material's name
/// when it's the only one so named, else by its place, so a file whose
/// materials move keeps each one's edits.
pub(crate) fn kept_for<'a>(
    kept: &'a [Option<EffectInstance>],
    file: &[Material],
    i: usize,
) -> Option<&'a EffectInstance> {
    let name = file
        .get(i)
        .map(|m| m.name.as_str())
        .filter(|n| !n.is_empty());
    let unique = |n: &str| file.iter().filter(|m| m.name == n).count() == 1;
    if let Some(n) = name.filter(|n| unique(n)) {
        let mut named = kept.iter().flatten();
        if let Some(rows) = named.find(|k| k.custom_name.as_deref() == Some(n)) {
            return Some(rows);
        }
    }
    // Kept by place only for a material with no name of its own, so a named
    // one the file has dropped doesn't land on whatever sits there now.
    let at = kept.get(i)?.as_ref()?;
    (at.custom_name.is_none() || at.custom_name.as_deref() == name).then_some(at)
}

pub(crate) fn offered(layer: Uuid, index: usize, m: &Material) -> Option<EffectInstance> {
    let mut rows = lumit_core::fx::builtins::instantiate(MATCH_NAME)?;
    rows.id = material_id(layer, index);
    rows.custom_name = (!m.name.is_empty()).then(|| m.name.clone());
    let colour = |c: [f32; 3]| EffectValue::Colour([c[0], c[1], c[2], 1.0].map(fixed));
    let [r, g, b, a] = m.base_colour;
    for (id, value) in [
        ("base_colour", colour([r, g, b])),
        ("metallic", EffectValue::Float(fixed(m.metallic * 100.0))),
        ("roughness", EffectValue::Float(fixed(m.roughness * 100.0))),
        ("emission_colour", colour(m.emissive)),
        (
            "emission_strength",
            EffectValue::Float(fixed(m.emissive_strength)),
        ),
        ("opacity", EffectValue::Float(fixed(a * 100.0))),
        ("normal_strength", EffectValue::Float(fixed(m.normal_scale))),
        ("textures", EffectValue::Bool(true)),
        ("pixelated", EffectValue::Bool(m.pixelated)),
        (
            "transmission",
            EffectValue::Float(fixed(m.transmission * 100.0)),
        ),
        ("ior", EffectValue::Float(fixed(m.ior))),
        ("clearcoat", EffectValue::Float(fixed(m.clearcoat * 100.0))),
        (
            "clearcoat_roughness",
            EffectValue::Float(fixed(m.clearcoat_roughness * 100.0)),
        ),
    ] {
        if let Some(p) = rows.params.iter_mut().find(|p| p.id == id) {
            p.value = value;
        }
    }
    Some(rows)
}

fn fixed(v: f32) -> lumit_core::anim::Property {
    lumit_core::anim::Property::fixed(f64::from(v))
}

/// Every material's rows on Model layer `layer`, in the file's order: the
/// ones it keeps, and the file's own values for the rest. `None` while its
/// file hasn't been read, which this starts.
pub fn rows(doc: &Document, layer: &Layer) -> Option<Vec<EffectInstance>> {
    let LayerKind::Model { item, settings } = &layer.kind else {
        return Some(match lumit_core::extrude::takes_geometry(layer) {
            true => crate::extrude::rows(layer),
            false => Vec::new(),
        });
    };
    let scene = crate::model::scene_if_read(doc, *item)?;
    Some(scene.map_or_else(Vec::new, |s| rows_of(layer.id, settings, &s)))
}

pub fn file_rows(doc: &Document, layer: &Layer, id: Uuid) -> Option<EffectInstance> {
    let LayerKind::Model { item, .. } = &layer.kind else {
        return lumit_core::extrude::takes_geometry(layer)
            .then(|| crate::extrude::faces(layer))
            .and_then(|file| crate::extrude::file_rows(layer, index_of(layer.id, id)?, &file));
    };
    let scene = crate::model::scene_if_read(doc, *item)??;
    let i = index_of(layer.id, id)?;
    offered(layer.id, i, materials_of(&scene).get(i)?)
}

fn rows_of(layer: Uuid, settings: &ModelSettings, scene: &ModelScene) -> Vec<EffectInstance> {
    rows_from(layer, &settings.materials, &materials_of(scene), 0)
}

pub(crate) fn follow_file(
    doc: &Document,
    item: Uuid,
    was: &ModelScene,
    now: &ModelScene,
) -> Vec<lumit_core::ops::Op> {
    let (was, now) = (materials_of(was), materials_of(now));
    let follow = |layer: &Layer| {
        let LayerKind::Model { item: of, settings } = &layer.kind else {
            return None;
        };
        if *of != item {
            return None;
        }
        let mut next = settings.clone();
        for (rows, kept) in next.materials.iter_mut().zip(&settings.materials) {
            let (Some(rows), Some(kept)) = (rows, kept) else {
                continue;
            };
            let its = |i: &usize| {
                let of = kept_for(&settings.materials, &was, *i);
                of.is_some_and(|of| std::ptr::eq(of, kept))
            };
            let i = (0..was.len()).find(its);
            let Some((was, now)) = i.and_then(|i| Some((was.get(i)?, now.get(i)?))) else {
                continue;
            };
            let (was, now) = (offered(layer.id, 0, was)?, offered(layer.id, 0, now)?);
            for row in &mut rows.params {
                if was.param(&row.id) == Some(&row.value) {
                    row.value = now.param(&row.id)?.clone();
                }
            }
        }
        (next != *settings).then(|| LayerKind::Model {
            item,
            settings: next,
        })
    };
    let comps = doc.items.iter().filter_map(|item| match item {
        lumit_core::model::ProjectItem::Composition(comp) => Some(comp),
        _ => None,
    });
    let layers = comps.flat_map(|comp| comp.layers.iter().map(move |layer| (comp.id, layer)));
    layers
        .filter_map(|(comp, layer)| {
            Some(lumit_core::ops::Op::SetLayerKind {
                comp,
                layer: layer.id,
                kind: Box::new(follow(layer)?),
            })
        })
        .collect()
}

pub(crate) fn copied_addresses(
    doc: &Document,
    item: Uuid,
    layer: Uuid,
    copy: Uuid,
    ids: &mut lumit_core::edits::identity::Remap,
) {
    use lumit_core::model_part::part_id;
    let Some(Some(scene)) = crate::model::read_so_far(doc, item) else {
        return;
    };
    for slot in 0..materials_of(&scene).len() {
        ids.insert(material_id(layer, slot), material_id(copy, slot));
    }
    for node in 0..scene.nodes.len() {
        ids.insert(part_id(layer, node), part_id(copy, node));
    }
}

pub(crate) fn rows_from(
    layer: Uuid,
    kept: &[Option<EffectInstance>],
    file: &[Material],
    first: usize,
) -> Vec<EffectInstance> {
    (file.iter().enumerate())
        .filter_map(|(i, m)| match kept_for(kept, file, i) {
            // Named for its layer and its file as they are now, whatever
            // layer it was first kept on.
            Some(rows) => {
                let mut rows = EffectInstance {
                    id: material_id(layer, i + first),
                    custom_name: (!m.name.is_empty()).then(|| m.name.clone()),
                    ..rows.clone()
                };
                let known = rows.param("pixelated").is_some();
                lumit_core::fx::builtins::backfill_builtin_params(std::slice::from_mut(&mut rows));
                let mut added = rows.params.iter_mut();
                if let (false, Some(p)) = (known, added.find(|p| p.id == "pixelated")) {
                    p.value = EffectValue::Bool(m.pixelated);
                }
                Some(rows)
            }
            None => offered(layer, i + first, m),
        })
        .collect()
}

pub(crate) fn plain_faces(
    layer: Uuid,
    kept: &[Option<EffectInstance>],
    file: &[Material],
) -> Vec<bool> {
    (file.iter().enumerate())
        .map(|(i, m)| {
            let Some(rows) = kept_for(kept, file, i) else {
                return true;
            };
            let base = |r: &EffectInstance| r.param("base_colour").cloned();
            offered(layer, i, m).is_none_or(|own| base(rows) == base(&own))
        })
        .collect()
}

/// `list`, a Model layer's rows as [`rows`] gave them and since edited, as
/// the layer keeps them: only the materials that differ from the file.
/// `None` while its file hasn't been read, or for rows that aren't this
/// layer's.
pub fn kept(
    doc: &Document,
    layer: &Layer,
    list: &[EffectInstance],
) -> Option<Vec<Option<EffectInstance>>> {
    let LayerKind::Model { item, .. } = &layer.kind else {
        return lumit_core::extrude::takes_geometry(layer)
            .then(|| crate::extrude::kept_of(layer, list))
            .flatten();
    };
    let scene = crate::model::scene_if_read(doc, *item)??;
    kept_of(layer.id, &scene, list)
}

fn kept_of(
    layer: Uuid,
    scene: &ModelScene,
    list: &[EffectInstance],
) -> Option<Vec<Option<EffectInstance>>> {
    let file = materials_of(scene);
    let mut out: Vec<Option<EffectInstance>> = vec![None; file.len()];
    for rows in list {
        let i = index_of(layer, rows.id)?;
        let (Some(m), Some(slot)) = (file.get(i), out.get_mut(i)) else {
            return None;
        };
        let file = offered(layer, i, m)?;
        if rows.params != file.params || !rows.enabled {
            *slot = Some(rows.clone());
        }
    }
    while out.last().is_some_and(Option::is_none) {
        out.pop();
    }
    Some(out)
}

#[must_use]
pub fn owns(layer: &Layer, list: &[EffectInstance]) -> bool {
    (matches!(layer.kind, LayerKind::Model { .. }) || lumit_core::extrude::takes_geometry(layer))
        && list
            .first()
            .is_some_and(|rows| index_of(layer.id, rows.id).is_some())
}

pub fn stage(layer: &mut Layer, list: Vec<EffectInstance>) {
    if let LayerKind::Model { settings, .. } = &mut layer.kind {
        settings.materials = list.into_iter().map(Some).collect();
    } else if lumit_core::extrude::takes_geometry(layer) {
        layer.transform.material.geometry = list.into_iter().map(Some).collect();
        // A depth being dragged up from nought shows as it will land.
        layer.switches.three_d |= lumit_core::extrude::is_extruded(layer);
    }
}

pub(crate) struct Look {
    pub index: usize,
    pub material: Material,
    pub pictures: Vec<LayerInputDraw>,
    pub textures: bool,
    pub projector: Option<crate::projection::Projector>,
    pub plate_from: Option<usize>,
    pub film: Option<crate::build::film_path::Film>,
}

pub(crate) fn looks(
    settings: &ModelSettings,
    scene: &ModelScene,
    lt: f64,
    context: &Arc<ExpressionContext>,
    picture: &dyn Fn(&EffectInstance, &str) -> Option<DofInputDraw>,
) -> Vec<Look> {
    looks_of(
        &settings.materials,
        &materials_of(scene),
        lt,
        context,
        picture,
    )
}

pub(crate) fn looks_of(
    kept: &[Option<EffectInstance>],
    materials: &[Material],
    lt: f64,
    context: &Arc<ExpressionContext>,
    picture: &dyn Fn(&EffectInstance, &str) -> Option<DofInputDraw>,
) -> Vec<Look> {
    let value = |p: &lumit_core::anim::Property| p.value_in(lt, context);
    let read = |p: &lumit_core::anim::Property| value(p) as f32;
    let mut out = Vec::new();
    for (index, file) in materials.iter().enumerate() {
        let rows = kept_for(kept, materials, index);
        let Some(rows) = rows.filter(|r| r.enabled) else {
            if file.transmission > 0.0 {
                let material = file.clone();
                out.push(Look {
                    index,
                    material,
                    pictures: Vec::new(),
                    textures: true,
                    projector: None,
                    plate_from: None,
                    film: None,
                });
            }
            continue;
        };
        let float = |id: &str| match rows.param(id) {
            Some(EffectValue::Float(p)) => Some(read(p)),
            _ => None,
        };
        let colour = |id: &str| match rows.param(id) {
            Some(EffectValue::Colour(c)) => {
                let mut v = c.each_ref().map(value);
                lumit_core::oklab::mix_keys(c, &mut v, lt, context.document.colour_mixing, &value);
                Some([v[0] as f32, v[1] as f32, v[2] as f32])
            }
            _ => None,
        };
        let share = |id: &str| float(id).map(|v| (v / 100.0).clamp(0.0, 1.0));
        let mut m = file.clone();
        if let Some([r, g, b]) = colour("base_colour") {
            m.base_colour = [r, g, b, m.base_colour[3]];
        }
        m.base_colour[3] = share("opacity").unwrap_or(m.base_colour[3]);
        m.metallic = share("metallic").unwrap_or(m.metallic);
        m.roughness = share("roughness").unwrap_or(m.roughness);
        m.emissive = colour("emission_colour").unwrap_or(m.emissive);
        m.emissive_strength =
            float("emission_strength").map_or(m.emissive_strength, |v| v.max(0.0));
        m.normal_scale = float("normal_strength").unwrap_or(m.normal_scale);
        m.transmission = share("transmission").unwrap_or(m.transmission);
        m.ior = float("ior").map_or(m.ior, |v| v.max(1.0));
        m.clearcoat = share("clearcoat").unwrap_or(m.clearcoat);
        m.clearcoat_roughness = share("clearcoat_roughness").unwrap_or(m.clearcoat_roughness);
        if let Some(EffectValue::Bool(on)) = rows.param("pixelated") {
            m.pixelated = *on;
        }
        let pictures: Vec<LayerInputDraw> = PICTURES
            .iter()
            .map(|row| picture(rows, row).map_or(LayerInputDraw::Absent, LayerInputDraw::Layer))
            .collect();
        // A layer glowing on a material whose file glows black shows as it is.
        if matches!(pictures.get(1), Some(LayerInputDraw::Layer(_))) && m.emissive == [0.0; 3] {
            m.emissive = [1.0; 3];
        }
        let opacity_picture = matches!(pictures.get(2), Some(LayerInputDraw::Layer(_)));
        if m.alpha_mode == AlphaMode::Opaque && (m.base_colour[3] < 1.0 || opacity_picture) {
            m.alpha_mode = AlphaMode::Blend;
        }
        out.push(Look {
            index,
            material: m,
            pictures,
            textures: !matches!(rows.param("textures"), Some(EffectValue::Bool(false))),
            projector: None,
            plate_from: None,
            film: None,
        });
    }
    out
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn only_a_changed_material_is_kept() {
        let layer = Uuid::now_v7();
        let scene = ModelScene {
            materials: vec![
                Material {
                    name: "Visor".into(),
                    roughness: 0.25,
                    ..Material::default()
                },
                Material::default(),
            ],
            ..ModelScene::default()
        };
        let mut settings = ModelSettings::default();
        let mut rows = rows_of(layer, &settings, &scene);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].custom_name.as_deref(), Some("Visor"));
        assert_eq!(kept_of(layer, &scene, &rows), Some(Vec::new()));

        let p = rows[1]
            .params
            .iter_mut()
            .find(|p| p.id == "roughness")
            .unwrap();
        p.value = EffectValue::Float(lumit_core::anim::Property::fixed(80.0));
        settings.materials = kept_of(layer, &scene, &rows).unwrap();
        assert!(settings.materials[0].is_none() && settings.materials[1].is_some());
        assert_eq!(rows_of(layer, &settings, &scene), rows);

        let context = Arc::new(ExpressionContext::detached());
        let seen = looks(&settings, &scene, 0.0, &context, &|_, _| None);
        assert_eq!(seen.len(), 1);
        assert_eq!((seen[0].index, seen[0].material.roughness), (1, 0.8));

        let mut named = scene.clone();
        named.materials[1].name = "Body".into();
        let mut rows = rows_of(layer, &ModelSettings::default(), &named);
        let p = rows[1]
            .params
            .iter_mut()
            .find(|p| p.id == "roughness")
            .unwrap();
        p.value = EffectValue::Float(lumit_core::anim::Property::fixed(80.0));
        settings.materials = kept_of(layer, &named, &rows).unwrap();
        named.materials.swap(0, 1);
        let looks = looks(&settings, &named, 0.0, &context, &|_, _| None);
        assert_eq!(
            (looks[0].index, looks[0].material.name.as_str()),
            (0, "Body")
        );
    }
}
