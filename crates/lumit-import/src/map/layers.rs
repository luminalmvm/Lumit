//! Layers: kind, span, switches, blend, matte, parenting, masks, markers, and
//! the two things After Effects calls time — "time stretch" and "time remap" —
//! both of which are one Retime in Lumit
//! ([docs/11](../../../../docs/11-AE-IMPORT.md) §3, docs/04-RETIMING.md).
//!
//! # In plain terms
//!
//! A layer is the part of an import where the most small facts have to survive
//! at once, and most of them map straight across: the stacking order is the
//! order, the in and out points are the in and out points, the switches are
//! the switches. Three do not, and each gets its own care here.
//!
//! **The matte.** After Effects has had two ways of saying "use that layer's
//! alpha to cut this one out": the old way, where the matte is simply whatever
//! sits directly above, and the new way, where the layer is chosen from a
//! dropdown. Lumit has only the second, so the old form is resolved to the
//! layer above and both arrive as one thing.
//!
//! **Time stretch.** A layer stretched to 50% plays at double speed. Lumit has
//! no stretch switch — it has Retime, which says the same thing in a more
//! general way — so the stretch becomes the straight-line Retime that plays
//! the source at that rate: source time is layer time times the rate, which is
//! After Effects' own arithmetic. A *negative* stretch means "backwards", and
//! needs no special case, because After Effects has already turned the layer
//! round for us — it puts the layer's own zero at the far end of the bar, so
//! layer time runs negative there and the same multiplication comes out
//! walking back towards the beginning of the source.
//!
//! **Time remap.** This one is already a Retime — AE's time-remap value graph
//! and Lumit's Retime value graph are the same mathematical object — so it is
//! a value copy, and a hold key on it *is* a freeze without anything having to
//! translate it. When a layer has both, the remap wins, because in After
//! Effects it does too.

use std::collections::BTreeMap;

use lumit_core::anim::Property as LumProperty;
use lumit_core::markers::{Marker, MarkerKind};
use lumit_core::model::{
    BlendMode, Layer, LayerInputSource, LayerKind, LightDef, LightKind, Material, MatteChannel,
    MatteRef, ShadowMode, Switches, TransformGroup,
};
use lumit_core::model::{EffectInstance, EffectValue};
use lumit_core::retime::Interpolation;
use lumit_core::time::{CompTime, Rational};
use uuid::Uuid;

use crate::capture::{Layer as AeLayer, Marker as AeMarker, Property};
use crate::report::{ItemPath, Outcome, Reason};

use super::effects::map_effect;
use super::masks::masks;
use super::props::{ae_map, child, display_name, from_node, group, ramp, scalar, still};
use super::text::{source_text, text, text_origin};
use super::{srgb_to_linear, Conv, ItemKind, Items};

/// One layer, whole. Never fails: a layer whose source has vanished still
/// arrives, keeps its slot and its transform, and says so in the report.
///
/// `origins` collects how far each text or shape layer's own origin moved, so the
/// layers parented to it can follow.
pub(crate) fn map_layer(
    conv: &mut Conv<'_>,
    comp: &ItemPath,
    ae: &AeLayer,
    items: &Items,
    ids: &BTreeMap<u32, Uuid>,
    origins: &mut BTreeMap<Uuid, (f64, f64)>,
) -> Option<Layer> {
    let name = ae.name.clone().unwrap_or_else(|| "(unnamed)".to_string());
    // A layer with no stacking index cannot be parented to, cannot be a matte,
    // and cannot be placed. It is the one layer-level skip, and it is a row
    // rather than a failure: the rest of the composition still imports.
    let Some(id) = ae.index.and_then(|index| ids.get(&index).copied()) else {
        conv.report
            .row(comp.layer(&name), Outcome::Skipped, Reason::LayerUnreadable);
        return None;
    };
    let index = ae.index.unwrap_or(0);
    let path = comp.layer(&name);
    let ae = &super::keys::on_comp_clock(ae);

    // Every key time in this layer's properties is measured against the same
    // origin, so the offset is set once, here.
    conv.offset = conv.tb.seconds(ae.start_time.unwrap_or(0.0));
    let props = &ae.properties;

    let mut in_point = CompTime(conv.tb.seconds(ae.in_point.unwrap_or(0.0)));
    let mut out_point = CompTime(conv.tb.seconds(ae.out_point.unwrap_or(0.0)));
    if out_point < in_point {
        // After Effects hands a *reversed* layer's two ends over the other way
        // round — a solid stretched to −100% arrives with `inPoint` at the
        // later moment. Reading them in order is the honest span, not a
        // repair, so no row: nothing about the layer changed.
        std::mem::swap(&mut in_point, &mut out_point);
    }
    if out_point <= in_point {
        // The model's one span invariant. A zero-length or reversed bar is a
        // damaged capture, not a layer worth dropping.
        let frame = conv
            .tb
            .rate()
            .frame_duration()
            .unwrap_or(lumit_core::time::Duration(Rational::ONE));
        out_point = in_point.add_dur(frame).unwrap_or(out_point);
        conv.report
            .row(path.clone(), Outcome::Adjusted, Reason::LayerSpanRepaired);
    }
    let start_offset = CompTime(conv.offset);

    // The layer's own span, before anything under it is mapped: an effect
    // parameter that reads After Effects' clock becomes keyframes across it
    // (docs/08 §3.53), so the effect table needs it in hand.
    let local_in = conv.offset_from(in_point.0);
    let local_out = conv.offset_from(out_point.0);
    conv.span = (local_in, local_out);

    let mut kind = layer_kind(conv, &path, ae, items, props);
    let mut masks = masks(conv, &path, props);
    if let LayerKind::Text { document } = &mut kind {
        super::text::on_path(conv, &path, props, &masks, document);
    }
    // Masks before effects, because an effect parameter can name one.
    conv.masks = super::fx_colour::mask_refs(&masks);
    // Which layer an effect parameter means by "this one" (docs/11 §5's Set
    // Channels row).
    conv.self_index = index;
    // **An effect is measured against the layer, not the composition**. After
    // Effects runs an effect on the layer's own raster, so Motion Tile's per
    // cents are per cents of *that* frame and its Tile Center is a point in it;
    // a 2560 × 1088 precomp sitting in a 1920 × 816 comp took the comp's
    // numbers and imported with its tile cut from up and to the left of the
    // middle. A layer with no source of its own — text, a shape, a null — draws
    // at the comp's size, which is what the fallback is.
    let comp_size = conv.size;
    conv.size = ae
        .source_id
        .filter(|_| ae.switches.as_ref().and_then(|s| s.adjustment) != Some(true))
        .and_then(|id| items.size(id))
        .unwrap_or(comp_size);
    let effects = group(props, "ADBE Effect Parade")
        .iter()
        .map(|node| map_effect(conv, &path, node).instance())
        .collect();
    conv.size = comp_size;

    let (retime, interpolation) = retime(conv, &path, ae, props, local_in, local_out);

    // The layer's own transform, in hand before the styles are mapped: §3's
    // pre-transform deviation is visible exactly on a turned or squashed layer,
    // and that is what decides whether the import says so.
    let mut transform = transform(conv, &path, props);
    // A 3D layer, a camera and a light turn in After Effects' order, so their
    // rotations come across exactly.
    transform.after_effects_order = ae.switches.as_ref().and_then(|s| s.three_d) == Some(true)
        || matches!(kind, LayerKind::Camera { .. } | LayerKind::Light { .. });
    // A camera's or a light's Auto-orient is its two-node aim.
    transform.orient = match ae.auto_orient.as_deref() {
        Some("ALONG_PATH") => lumit_core::orient::Orient::AlongPath,
        Some("CAMERA_OR_POINT_OF_INTEREST")
            if !matches!(kind, LayerKind::Camera { .. } | LayerKind::Light { .. }) =>
        {
            lumit_core::orient::Orient::TowardsCamera
        }
        _ => lumit_core::orient::Orient::Off,
    };
    transform.z_along_path =
        transform.after_effects_order && transform.orient == lumit_core::orient::Orient::AlongPath;
    // Nothing lights a camera, a light or a null, so it keeps the material a
    // file leaves out.
    transform.material = Box::new(match kind {
        LayerKind::Camera { .. } | LayerKind::Light { .. } | LayerKind::Null => Material::legacy(),
        _ => material(conv, &path, props),
    });
    if conv.solids && matches!(kind, LayerKind::Text { .. } | LayerKind::Shape { .. }) {
        transform.material.geometry = geometry(conv, &path, props);
    }
    if let LayerKind::Mesh { shape } = kind {
        transform.material.geometry = super::mesh_shapes::rows(conv, &path, props, shape);
    }
    // After Effects measures a text layer from its first baseline, and a
    // shape layer from its own zero, where Lumit measures both from the corner
    // of the raster they are drawn into. The anchor and the masks move by the
    // gap, so both stay where After Effects had them.
    let origin = match &kind {
        LayerKind::Text { document } => Some(text_origin(document, source_text(props))),
        LayerKind::Shape { contents } => super::shapes::origin(contents),
        _ => None,
    };
    if let Some((x, y)) = origin {
        shift(&mut transform.anchor_x, x);
        shift(&mut transform.anchor_y, y);
        if let Some(anchor) = child(
            child(props, "ADBE Transform Group").map_or(&[][..], |g| g.children()),
            "ADBE Anchor Point",
        ) {
            moved_origin(conv, &path, anchor, (x, y));
        }
        for mask in &mut masks {
            let keyed = mask.path_keys.iter_mut().map(|key| &mut key.path);
            for vertex in std::iter::once(&mut mask.path)
                .chain(keyed)
                .flat_map(|path| &mut path.vertices)
            {
                vertex.pos.0 += x;
                vertex.pos.1 += y;
            }
        }
        origins.insert(id, (x, y));
    }
    let styles = super::styles::styles(conv, &path, props, &transform);
    let mut adjusts = ae.switches.as_ref().and_then(|s| s.adjustment) == Some(true);
    if adjusts && matches!(kind, LayerKind::Text { .. }) {
        conv.report.row(
            path.clone(),
            Outcome::Adjusted,
            Reason::ShapeOperatorNotCarried {
                name: "The adjustment layer switch".to_string(),
            },
        );
    }
    adjusts &= matches!(kind, LayerKind::Shape { .. });
    // After Effects' own label when the file has one (its None stays none),
    // else the colour Lumit gives a new layer of this kind.
    let label = ae.label.map_or_else(
        || kind.default_label(),
        |label| u8::try_from(label).unwrap_or(0),
    );

    let layer = Layer {
        id,
        name,
        kind,
        in_point,
        out_point,
        start_offset,
        transform,
        matte: matte(conv, &path, ae, index, ids),
        parent: parent(conv, &path, ae, ids),
        label,
        markers: markers(conv, &ae.markers)
            .into_iter()
            .map(|m| Marker {
                time: CompTime(conv.offset_from(m.time.0)),
                ..m
            })
            .collect(),
        volume_db: volume(conv, &path, props),
        pan: lumit_core::anim::Property::zero(),
        audio_only: false,
        audio_streams: Default::default(),
        adjustment: adjusts,
        pitch_follows_speed: false,
        audio_routes: Default::default(),
        audio_gain_db: 0.0,
        automation: Default::default(),
        duck: None,
        retime,
        interpolation,
        parked_flow: None,
        grade_versions: None,
        graph_inputs: None,
        blend: blend(conv, &path, ae.blend.as_deref()),
        masks,
        paint: Vec::new(),
        puppet: None,
        effects,
        styles,
        // AE has no driver graph, so an import never produces one; the round
        // trip is untouched.
        graph: Default::default(),
        switches: switches(conv, &path, ae, props),
        extra: ae_map(vec![
            ("index", serde_json::json!(index)),
            ("kind", serde_json::json!(ae.kind)),
            ("stretch", serde_json::json!(ae.stretch)),
            ("auto_orient", serde_json::json!(ae.auto_orient)),
            (
                "preserve_transparency",
                serde_json::json!(ae.preserve_transparency),
            ),
        ]),
    };
    conv.report.imported();
    Some(layer)
}

fn layer_kind(
    conv: &mut Conv<'_>,
    path: &ItemPath,
    ae: &AeLayer,
    items: &Items,
    props: &[Property],
) -> LayerKind {
    let source = ae.source_id.and_then(|id| items.get(id));
    let kind = ae.kind.as_deref().unwrap_or("");

    // After Effects backs a Null and an Adjustment layer with a solid item of
    // its own, so for these two the layer's own kind has to win over its
    // source: letting the item decide imports a rig's null as the white card
    // it is made of, and an adjustment layer as an opaque solid over the comp.
    match kind {
        "null" => return LayerKind::Null,
        "adjustment" => return LayerKind::Adjustment,
        _ => {}
    }

    // The source item decides between Footage and Precomp whatever the walker
    // called the layer: a precomp layer is a layer whose source is a comp.
    if let Some((uuid, item_kind)) = source {
        match item_kind {
            ItemKind::Comp => return LayerKind::Precomp { comp: uuid },
            ItemKind::Solid => return LayerKind::Solid { def: uuid },
            ItemKind::Footage => {
                if kind == "audio" {
                    conv.report
                        .row(path.clone(), Outcome::Adjusted, Reason::AudioLayerAsFootage);
                }
                return LayerKind::Footage { item: uuid };
            }
            ItemKind::Folder => {}
        }
    }

    if let Some(shape) = super::mesh_shapes::shape_of(props) {
        return LayerKind::Mesh { shape };
    }
    match kind {
        "camera" => {
            // After Effects' Position is the eye, as Lumit's is
            // (docs/impl/camera.md §8), and its Point of Interest is the
            // transform group's anchor point. A two-node camera is aimed by
            // that point rather than by its own angles.
            let two_node = ae.auto_orient.as_deref() == Some("CAMERA_OR_POINT_OF_INTEREST");
            let group = child(props, "ADBE Transform Group").map_or(&[][..], |g| g.children());
            let zoom = scalar(conv, path, props, "ADBE Camera Zoom", 0, 1000.0);
            let zoom_now = zoom.value_at(0.0);
            LayerKind::Camera {
                options: Box::new(lumit_core::camera_options::CameraOptions {
                    two_node,
                    point_of_interest: [
                        scalar(conv, path, group, "ADBE Anchor Point", 0, 0.0),
                        scalar(conv, path, group, "ADBE Anchor Point", 1, 0.0),
                        scalar(conv, path, group, "ADBE Anchor Point", 2, 0.0),
                    ],
                    depth_of_field: still(props, "ADBE Camera Depth of Field", 0)
                        .is_some_and(|v| v != 0.0),
                    focus_distance: scalar(
                        conv,
                        path,
                        props,
                        "ADBE Camera Focus Distance",
                        0,
                        zoom_now,
                    ),
                    aperture: scalar(
                        conv,
                        path,
                        props,
                        "ADBE Camera Aperture",
                        0,
                        lumit_core::camera::default_aperture(zoom_now),
                    ),
                    blur_level: scalar(conv, path, props, "ADBE Camera Blur Level", 0, 100.0),
                    lock_to_zoom: false,
                    film_size_mm: lumit_core::camera::FILM_MM,
                    px_per_metre: lumit_core::camera_options::CameraOptions::DEFAULT_PX_PER_METRE,
                    ..Default::default()
                }),
                zoom,
                // An imported camera is the file's own; nothing has been solved,
                // so there is no link and no correction lane to zero.
                solve_link: None,
                correction_base: None,
            }
        }
        "light" => LayerKind::Light {
            light: Box::new(light(conv, path, ae, props)),
        },
        "shape" => LayerKind::Shape {
            contents: super::shapes::contents(conv, path, props),
        },
        "text" => LayerKind::Text {
            document: text(conv, path, props),
        },
        other => {
            // A layer whose source went missing, or a kind this build has
            // never heard of. Either way it keeps its slot as a Null, so
            // parenting and stacking order survive around it.
            if ae.source_id.is_some() {
                conv.report.row(
                    path.clone(),
                    Outcome::Adjusted,
                    Reason::LayerSourceMissing {
                        id: ae.source_id.unwrap_or_default(),
                    },
                );
            } else {
                conv.report.row(
                    path.clone(),
                    Outcome::Adjusted,
                    Reason::LayerKindUnsupported {
                        ae_kind: other.to_string(),
                    },
                );
            }
            LayerKind::Null
        }
    }
}

pub(super) fn moved_origin(
    conv: &mut Conv<'_>,
    layer: &ItemPath,
    node: &Property,
    (x, y): (f64, f64),
) {
    let written = std::iter::once(node)
        .chain(node.separated.iter().flatten())
        .filter(|p| super::props::expressed(p))
        .filter_map(|p| p.expression.as_deref())
        .any(|text| {
            !["sourceRectAtTime", "fromComp", "fromWorld"]
                .iter()
                .any(|n| text.contains(n))
        });
    if written {
        let whole = |n: f64| (n * 100.0).round() / 100.0;
        conv.report.row(
            layer.property(display_name(node, "Position")),
            Outcome::Adjusted,
            Reason::ExpressionOrigin {
                x: whole(x),
                y: whole(y),
            },
        );
    }
}

pub(super) fn cover(layer: &mut Layer, source: Option<(f64, f64)>, comp: (f64, f64)) {
    use super::fx_colour::affine;
    let size = match &layer.kind {
        LayerKind::Shape { contents } => lumit_core::shape::contents_bounds(contents, 0.0)
            .map(|(x0, y0, x1, y1)| (x1 - x0, y1 - y0)),
        _ => source,
    };
    let Some((w, h)) = size.filter(|(w, h)| layer.is_adjustment() && *w > 0.0 && *h > 0.0) else {
        return;
    };
    let (kx, ky) = (comp.0 / w, comp.1 / h);
    let tr = &mut layer.transform;
    for (property, k) in [
        (&mut tr.anchor_x, kx),
        (&mut tr.anchor_y, ky),
        (&mut tr.scale_x, 1.0 / kx),
        (&mut tr.scale_y, 1.0 / ky),
    ] {
        *property = affine(std::mem::replace(property, LumProperty::zero()), k, 0.0);
    }
    for mask in &mut layer.masks {
        let keyed = mask.path_keys.iter_mut().map(|key| &mut key.path);
        for vertex in std::iter::once(&mut mask.path)
            .chain(keyed)
            .flat_map(|path| &mut path.vertices)
        {
            for point in [&mut vertex.pos, &mut vertex.tan_in, &mut vertex.tan_out] {
                point.0 *= kx;
                point.1 *= ky;
            }
        }
    }
}

pub(crate) fn shift(property: &mut LumProperty, by: f64) {
    let moved = std::mem::replace(property, LumProperty::zero());
    *property = super::fx_colour::map_values(moved, |v| v + by);
}

/// A Light layer's own properties, keyframes and all. AE's intensity and cone
/// angle are Lumit's, a percentage and the full angle; its colours are display
/// colours, and come across into scene-linear light. An aimed light's Point of
/// Interest is its transform group's anchor point, as a camera's is.
fn light(conv: &mut Conv<'_>, path: &ItemPath, ae: &AeLayer, props: &[Property]) -> LightDef {
    use lumit_core::model::LightFalloff;
    let kind = match ae.light_type.as_deref() {
        Some("SPOT") => LightKind::Spot,
        Some("PARALLEL") => LightKind::Parallel,
        Some("AMBIENT") => LightKind::Ambient,
        Some("POINT") | None => LightKind::Point,
        Some(other) => {
            // An environment light has no counterpart and imports as a point.
            conv.report.row(
                path.clone(),
                Outcome::Adjusted,
                Reason::LightKindApproximated {
                    ae_kind: other.to_string(),
                },
            );
            LightKind::Point
        }
    };
    let options = group(props, "ADBE Light Options Group");
    let mut colour_axis = |axis: usize| {
        let p = scalar(conv, path, options, "ADBE Light Color", axis, 1.0);
        super::fx_colour::map_values(p, |v| f64::from(srgb_to_linear(v)))
    };
    let colour = [colour_axis(0), colour_axis(1), colour_axis(2)];
    let mut option = |name: &str, fallback: f64| scalar(conv, path, options, name, 0, fallback);
    let intensity = option("ADBE Light Intensity", 100.0);
    let cone_angle = option("ADBE Light Cone Angle", 90.0);
    let cone_feather = option("ADBE Light Cone Feather 2", 50.0);
    let radius_px = option("ADBE Light Falloff Start", 500.0);
    let falloff_px = option("ADBE Light Falloff Distance", 500.0);
    let shadow_darkness = option("ADBE Light Shadow Darkness", 100.0);
    let shadow_diffusion = option("ADBE Light Shadow Diffusion", 0.0);
    let casts_shadows = shadow_switch(conv, path, options, "ADBE Casts Shadows", "Casts Shadows")
        .is_some_and(|v| v != 0.0);
    // AE numbers its menus from one: None, Smooth, Inverse Square Clamped.
    let falloff = match still(options, "ADBE Light Falloff Type", 0) {
        Some(v) if v.round() == 2.0 => LightFalloff::Smooth,
        Some(v) if v.round() == 3.0 => LightFalloff::InverseSquareClamped,
        _ => LightFalloff::None,
    };
    let group = child(props, "ADBE Transform Group").map_or(&[][..], |g| g.children());
    LightDef {
        kind,
        colour,
        intensity,
        cone_angle,
        cone_feather,
        falloff,
        radius_px,
        falloff_px,
        two_node: ae.auto_orient.as_deref() == Some("CAMERA_OR_POINT_OF_INTEREST"),
        point_of_interest: [
            scalar(conv, path, group, "ADBE Anchor Point", 0, 0.0),
            scalar(conv, path, group, "ADBE Anchor Point", 1, 0.0),
            scalar(conv, path, group, "ADBE Anchor Point", 2, 0.0),
        ],
        casts_shadows,
        shadow_darkness,
        shadow_diffusion,
        ..LightDef::default()
    }
}

/// A layer's Material options, keyframes and all, on AE's own defaults where
/// the file has none.
fn material(conv: &mut Conv<'_>, path: &ItemPath, props: &[Property]) -> Material {
    let options = group(props, "ADBE Material Options Group");
    let mut read = |name: &str, fallback: f64| scalar(conv, path, options, name, 0, fallback);
    Material {
        ambient: read("ADBE Ambient Coefficient", 100.0),
        diffuse: read("ADBE Diffuse Coefficient", 50.0),
        specular: read("ADBE Specular Coefficient", 50.0),
        shininess: read("ADBE Shininess Coefficient", 5.0),
        metal: read("ADBE Metal Coefficient", 100.0),
        light_transmission: read("ADBE Light Transmission", 0.0),
        reflection: read("ADBE Reflection Coefficient", 0.0),
        grazing: lumit_core::anim::Property::zero(),
        grazing_colour: Material::default().grazing_colour,
        casts_shadows: shadow_mode(
            shadow_switch(conv, path, options, "ADBE Casts Shadows", "Casts Shadows"),
            ShadowMode::Off,
        ),
        accepts_shadows: shadow_mode(
            shadow_switch(
                conv,
                path,
                options,
                "ADBE Accepts Shadows",
                "Accepts Shadows",
            ),
            ShadowMode::On,
        ),
        holdout: false,
        geometry: Vec::new(),
    }
}

fn geometry(
    conv: &mut Conv<'_>,
    path: &ItemPath,
    props: &[Property],
) -> Vec<Option<EffectInstance>> {
    let options = group(props, "ADBE Extrsn Options Group");
    let Some(mut rows) = lumit_core::fx::builtins::instantiate(lumit_core::extrude::MATCH_NAME)
    else {
        return Vec::new();
    };
    // After Effects numbers its styles None, Angular, Concave, Convex.
    let style = still(options, "ADBE Bevel Styles", 0).map_or(1, |v| v.round() as i64);
    for (id, name, fallback) in [
        ("extrusion_depth", "ADBE Extrsn Depth", 0.0),
        ("bevel_depth", "ADBE Bevel Depth", 2.0),
        ("hole_bevel_depth", "ADBE Hole Bevel Depth", 100.0),
    ] {
        let value = match (id, style) {
            ("bevel_depth", 1) => lumit_core::anim::Property::zero(),
            _ => scalar(conv, path, options, name, 0, fallback),
        };
        if let Some(row) = rows.params.iter_mut().find(|p| p.id == id) {
            row.value = EffectValue::Float(value);
        }
    }
    let shape = match style {
        3 => 2,
        4 => 1,
        _ => 0,
    };
    if let Some(row) = rows.params.iter_mut().find(|p| p.id == "bevel_style") {
        row.value = EffectValue::Choice(shape);
    }
    if !lumit_core::extrude::is_solid(Some(&rows)) {
        return Vec::new();
    }
    conv.report.row(
        path.clone(),
        Outcome::Adjusted,
        Reason::GeometryOptionsCarried,
    );
    vec![Some(rows)]
}

/// A shadow switch's setting. Lumit keeps one, so a keyframed switch keeps
/// its first key's and says so.
fn shadow_switch(
    conv: &mut Conv<'_>,
    path: &ItemPath,
    options: &[Property],
    name: &str,
    shown: &str,
) -> Option<f64> {
    if let Some(node) =
        child(options, name).filter(|node| node.keyframes.as_ref().is_some_and(|k| !k.is_empty()))
    {
        conv.report.row(
            path.property(display_name(node, shown)),
            Outcome::Adjusted,
            Reason::ShadowSwitchKeyed,
        );
    }
    still(options, name, 0)
}

/// AE's Off, On and Only, as it numbers them.
fn shadow_mode(value: Option<f64>, fallback: ShadowMode) -> ShadowMode {
    match value.map(|v| v.round() as i64) {
        Some(0) => ShadowMode::Off,
        Some(1) => ShadowMode::On,
        Some(2) => ShadowMode::Only,
        _ => fallback,
    }
}

/// The transform group, axis by axis. Lumit separates every dimension, so a
/// coupled AE property and a separated one arrive the same way.
fn transform(conv: &mut Conv<'_>, path: &ItemPath, props: &[Property]) -> TransformGroup {
    let props = match child(props, "ADBE Transform Group") {
        Some(group) => group.children(),
        None => return TransformGroup::default(),
    };
    TransformGroup {
        orient: lumit_core::orient::Orient::Off,
        motion_path: lumit_core::motion_path::MotionPath::Straight,
        anchor_x: scalar(conv, path, props, "ADBE Anchor Point", 0, 0.0),
        anchor_y: scalar(conv, path, props, "ADBE Anchor Point", 1, 0.0),
        position_x: scalar(conv, path, props, "ADBE Position", 0, 0.0),
        position_y: scalar(conv, path, props, "ADBE Position", 1, 0.0),
        position_z: scalar(conv, path, props, "ADBE Position", 2, 0.0),
        scale_x: scalar(conv, path, props, "ADBE Scale", 0, 100.0),
        scale_y: scalar(conv, path, props, "ADBE Scale", 1, 100.0),
        rotation: scalar(conv, path, props, "ADBE Rotate Z", 0, 0.0),
        rotation_x: scalar(conv, path, props, "ADBE Rotate X", 0, 0.0),
        rotation_y: scalar(conv, path, props, "ADBE Rotate Y", 0, 0.0),
        orientation: orientation(conv, path, props),
        anchor_z: scalar(conv, path, props, "ADBE Anchor Point", 2, 0.0),
        scale_z: scalar(conv, path, props, "ADBE Scale", 2, 100.0),
        opacity: scalar(conv, path, props, "ADBE Opacity", 0, 100.0),
        axis_modes: lumit_core::model::AxisModes {
            position: match child(props, "ADBE Position").and_then(|p| p.separated.as_ref()) {
                Some(_) => lumit_core::model::AxisMode::Separated,
                None => lumit_core::model::AxisMode::Combined,
            },
            ..lumit_core::model::AxisModes::default()
        },
        material: Box::default(),
        after_effects_order: false,
        z_along_path: false,
        extra: serde_json::Map::new(),
    }
}

/// After Effects' Orientation, angles, keys and all. Its keys ease the turn as
/// a whole, at a multiple of an even turn, so each angle is given that multiple
/// of its own, and the three move round together as they do there.
fn orientation(conv: &mut Conv<'_>, path: &ItemPath, props: &[Property]) -> [LumProperty; 3] {
    use lumit_core::anim::{Animation, SideInterp};

    let Some(node) = child(props, "ADBE Orientation") else {
        return [0.0; 3].map(LumProperty::fixed);
    };
    let mut out = [0, 1, 2].map(|n| from_node(conv, path, node, n, 0.0));
    let [Animation::Keyframed(x), Animation::Keyframed(y), Animation::Keyframed(z)] =
        out.each_mut().map(|p| &mut p.animation)
    else {
        return out;
    };
    if x.len() != y.len() || x.len() != z.len() {
        return out;
    }
    for i in 1..x.len() {
        let at = |n: usize| (x[n].value, y[n].value, z[n].value);
        let (a, b) = (at(i - 1), at(i));
        let seconds = (x[i].time.to_f64() - x[i - 1].time.to_f64()).max(f64::MIN_POSITIVE);
        for (lane, moved) in [
            (&mut *x, b.0 - a.0),
            (&mut *y, b.1 - a.1),
            (&mut *z, b.2 - a.2),
        ] {
            let share = |side: &mut SideInterp| {
                if let SideInterp::Bezier { speed, .. } = side {
                    *speed *= moved / seconds;
                }
            };
            share(&mut lane[i - 1].interp_out);
            share(&mut lane[i].interp_in);
        }
    }
    out
}

/// The layer's audio level, in decibels, out of `ADBE Audio Group`.
///
/// After Effects gives a layer one level per channel and Lumit gives it one
/// level, so a mix that rides the two apart cannot come across whole: the left
/// channel is what arrives, and the report says what the right one was. Read as
/// a flat 0 dB instead — which is what this was — every layer plays at unity
/// and a song mixed twenty decibels down comes back at full.
fn volume(conv: &mut Conv<'_>, path: &ItemPath, props: &[Property]) -> LumProperty {
    let audio = group(props, "ADBE Audio Group");
    let Some(node) = child(audio, "ADBE Audio Levels") else {
        return LumProperty::zero();
    };
    if let (Some(left), Some(right)) = (
        still(audio, "ADBE Audio Levels", 0),
        still(audio, "ADBE Audio Levels", 1),
    ) {
        if (left - right).abs() > f64::EPSILON {
            conv.report.row(
                path.clone(),
                Outcome::Adjusted,
                Reason::AudioLevelsDiffer { left, right },
            );
        }
    }
    from_node(conv, path, node, 0, 0.0)
}

/// The layer's switches. Lumit has no draft/wireframe quality, so that one is
/// reported rather than dropped in silence; the guide flag maps 1:1.
fn switches(conv: &mut Conv<'_>, path: &ItemPath, ae: &AeLayer, props: &[Property]) -> Switches {
    let s = ae.switches.clone().unwrap_or_default();
    if let Some(quality) = s.quality.as_deref().filter(|q| *q != "BEST") {
        conv.report.row(
            path.clone(),
            Outcome::Adjusted,
            Reason::LayerQualityIgnored {
                quality: quality.to_string(),
            },
        );
    }
    if ae.preserve_transparency == Some(true) {
        conv.report.row(
            path.clone(),
            Outcome::Adjusted,
            Reason::PreserveTransparencyNotSupported,
        );
    }
    Switches {
        visible: s.enabled.unwrap_or(true),
        audible: s.audio.unwrap_or(true),
        locked: s.lock.unwrap_or(false),
        three_d: s.three_d.unwrap_or(false),
        collapse: s.collapse.unwrap_or(false),
        effect_room: true,
        fx: s.effects_active.unwrap_or(true),
        solo: s.solo.unwrap_or(false),
        motion_blur: s.motion_blur.unwrap_or(false),
        shy: s.shy.unwrap_or(false),
        guide: s.guide.unwrap_or(false),
        // After Effects lights only 3D layers, and only those whose Material
        // options accept lights.
        accepts_lights: s.three_d.unwrap_or(false)
            && still(
                group(props, "ADBE Material Options Group"),
                "ADBE Accepts Lights",
                0,
            )
            .is_none_or(|v| v != 0.0),
        ..Switches::default()
    }
}

fn blend(conv: &mut Conv<'_>, path: &ItemPath, ae: Option<&str>) -> BlendMode {
    let Some(ae) = ae else {
        return BlendMode::Normal;
    };
    // AE's "Classic" modes are the 4.x maths of their modern namesakes; docs/11
    // §4 imports them as the modern one and flags the row.
    if let Some(modern) = ae.strip_prefix("CLASSIC_") {
        let mode = standard(modern).unwrap_or(BlendMode::Normal);
        conv.report.row(
            path.clone(),
            Outcome::Adjusted,
            Reason::BlendModeClassic {
                ae_mode: ae.to_string(),
            },
        );
        return mode;
    }
    match standard(ae) {
        Some(mode) => mode,
        None => {
            conv.report.row(
                path.clone(),
                Outcome::Adjusted,
                Reason::BlendModeUnavailable {
                    ae_mode: ae.to_string(),
                },
            );
            BlendMode::Normal
        }
    }
}

/// The standard set, one for one (docs/11 §4's "lossless" blend row). AE's
/// Linear Dodge and Add are the same operator, and both land on Add.
fn standard(ae: &str) -> Option<BlendMode> {
    Some(match ae {
        "NORMAL" => BlendMode::Normal,
        "DARKEN" => BlendMode::Darken,
        "MULTIPLY" => BlendMode::Multiply,
        "COLOR_BURN" => BlendMode::ColourBurn,
        "LINEAR_BURN" => BlendMode::LinearBurn,
        "DARKER_COLOR" => BlendMode::DarkerColour,
        "ADD" | "LINEAR_DODGE" => BlendMode::Add,
        "LIGHTEN" => BlendMode::Lighten,
        "SCREEN" => BlendMode::Screen,
        "COLOR_DODGE" => BlendMode::ColourDodge,
        "LIGHTER_COLOR" => BlendMode::LighterColour,
        "OVERLAY" => BlendMode::Overlay,
        "SOFT_LIGHT" => BlendMode::SoftLight,
        "HARD_LIGHT" => BlendMode::HardLight,
        "LINEAR_LIGHT" => BlendMode::LinearLight,
        "VIVID_LIGHT" => BlendMode::VividLight,
        "PIN_LIGHT" => BlendMode::PinLight,
        "HARD_MIX" => BlendMode::HardMix,
        "DIFFERENCE" => BlendMode::Difference,
        "EXCLUSION" => BlendMode::Exclusion,
        "SUBTRACT" => BlendMode::Subtract,
        "DIVIDE" => BlendMode::Divide,
        "HUE" => BlendMode::Hue,
        "SATURATION" => BlendMode::Saturation,
        "COLOR" => BlendMode::Colour,
        "LUMINOSITY" => BlendMode::Luminosity,
        _ => return None,
    })
}

fn matte(
    conv: &mut Conv<'_>,
    path: &ItemPath,
    ae: &AeLayer,
    index: u32,
    ids: &BTreeMap<u32, Uuid>,
) -> Option<MatteRef> {
    let matte = ae.matte.as_ref()?;
    let (channel, inverted) = match matte.kind.as_deref() {
        Some("ALPHA") => (MatteChannel::Alpha, false),
        Some("ALPHA_INVERTED") => (MatteChannel::Alpha, true),
        Some("LUMA") => (MatteChannel::Luma, false),
        Some("LUMA_INVERTED") => (MatteChannel::Luma, true),
        _ => return None,
    };
    // The 23.0+ form names the layer; the legacy form means the one above,
    // which in AE's 1-based top-first stack is this index minus one.
    let target = matte.layer_index.unwrap_or(index.saturating_sub(1));
    let Some(layer) = ids.get(&target).copied() else {
        conv.report.row(
            path.clone(),
            Outcome::Adjusted,
            Reason::MatteTargetMissing { index: target },
        );
        return None;
    };
    Some(MatteRef {
        layer,
        channel,
        inverted,
        // A track matte in After Effects samples the matte layer's finished
        // picture, effects and masks included.
        source: LayerInputSource::EffectsAndMasks,
    })
}

fn parent(
    conv: &mut Conv<'_>,
    path: &ItemPath,
    ae: &AeLayer,
    ids: &BTreeMap<u32, Uuid>,
) -> Option<Uuid> {
    let index = ae.parent_index?;
    match ids.get(&index).copied() {
        Some(id) => Some(id),
        None => {
            conv.report.row(
                path.clone(),
                Outcome::Adjusted,
                Reason::ParentMissing { index },
            );
            None
        }
    }
}

/// Comp and layer markers alike. AE's chapter text makes a chapter marker;
/// the comment is the label a person reads.
pub(crate) fn markers(conv: &mut Conv<'_>, ae: &[AeMarker]) -> Vec<Marker> {
    ae.iter()
        .map(|m| {
            let duration = m.duration.filter(|d| *d > 0.0).map(|d| conv.tb.seconds(d));
            Marker {
                id: Uuid::now_v7(),
                time: CompTime(conv.tb.seconds(m.t.unwrap_or(0.0))),
                duration,
                label: m.comment.clone().unwrap_or_default(),
                kind: if m.chapter.as_deref().is_some_and(|c| !c.is_empty()) {
                    MarkerKind::Chapter
                } else {
                    MarkerKind::User
                },
                // AE numbers its labels from one and keeps nought for "None",
                // which is a plain marker here too.
                colour: m
                    .label
                    .filter(|label| *label > 0)
                    .and_then(|label| u8::try_from(label).ok()),
                extra: serde_json::Map::new(),
            }
        })
        .collect()
}

/// The Retime and the frame-interpolation policy — AE's "time remap", its
/// "time stretch", and its frame-blending switch, which are three separate
/// controls there and two fields here.
fn retime(
    conv: &mut Conv<'_>,
    path: &ItemPath,
    ae: &AeLayer,
    props: &[Property],
    local_in: Rational,
    local_out: Rational,
) -> (Option<LumProperty>, Interpolation) {
    let interpolation = match ae
        .switches
        .as_ref()
        .and_then(|s| s.frame_blending.as_deref())
    {
        Some("FRAME_MIX") => Interpolation::Blend,
        Some("PIXEL_MOTION") => {
            conv.report
                .row(path.clone(), Outcome::Adjusted, Reason::FlowEngineDiffers);
            Interpolation::Flow(lumit_core::retime::FlowParams::default())
        }
        _ => Interpolation::Nearest,
    };

    // The remap is already a Retime: same graph, same maths, value copy. Its
    // hold keys are freezes without anything having to convert them.
    if let Some(node) = child(props, "ADBE Time Remapping") {
        if node.keyframes.as_deref().is_some_and(|k| !k.is_empty()) {
            let map = from_node(conv, path, node, 0, 0.0);
            return (Some(map), interpolation);
        }
    }

    let stretch = ae.stretch.unwrap_or(100.0);
    if !stretch.is_finite() || stretch == 0.0 || (stretch - 100.0).abs() < 1e-9 {
        return (None, interpolation);
    }
    // After Effects' own definition, whichever way the stretch runs: source
    // time is layer time times the rate. A reversed layer needs no reflection
    // here because After Effects has already done it — it moves the layer's
    // own zero (`start_time`) to the far end of the bar, which is what puts
    // layer time negative and the source time back the right way up.
    let rate = 100.0 / stretch;
    let (from, to) = (local_in.to_f64(), local_out.to_f64());
    let (v_from, v_to) = (from * rate, to * rate);
    conv.report.row(
        path.clone(),
        Outcome::Adjusted,
        Reason::StretchAsRetime { percent: stretch },
    );
    (Some(ramp(local_in, v_from, local_out, v_to)), interpolation)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::aep::enums;

    /// The eight modes in After Effects' menu that Lumit's compositor has no
    /// operator for. Dissolve and its dancing twin are stochastic rather than
    /// per-pixel arithmetic; the stencils and silhouettes gate the whole stack
    /// beneath the layer (a matte's job here, not a blend's); Alpha Add and
    /// Luminescent Premultiply are alpha arithmetic, not colour.
    ///
    /// Every one of them lands on Normal **and says so** in the conversion
    /// report — the picture changes, so the only unacceptable outcome is a
    /// quiet one.
    const NO_EQUIVALENT: &[&str] = &[
        "DISSOLVE",
        "DANCING_DISSOLVE",
        "STENCIL_ALPHA",
        "STENCIL_LUMA",
        "SILHOUETTE_ALPHA",
        "SILHOUETTE_LUMA",
        "LUMINESCENT_PREMUL",
        "ALPHA_ADD",
    ];

    /// **Every transfer code After Effects can write is either mapped or
    /// named** (docs/11 §4).
    ///
    /// The two halves of the blend import — the parser's code table and the
    /// mapper's name table — are written apart and can drift apart, and the
    /// way that shows is a mode importing silently as Normal. This walks the
    /// whole code range and insists on one of exactly two outcomes for each:
    /// a Lumit mode, or a name on the short list above.
    #[test]
    fn every_after_effects_transfer_code_maps_or_is_named_as_unavailable() {
        for code in 0..=38u32 {
            for dancing in [false, true] {
                let name = enums::blend(code, dancing);
                if name.parse::<u32>().is_ok() {
                    continue;
                }
                let modern = name.strip_prefix("CLASSIC_").unwrap_or(&name);
                if NO_EQUIVALENT.contains(&modern) {
                    assert!(
                        standard(modern).is_none(),
                        "{name} (code {code}) is on the no-equivalent list but maps anyway"
                    );
                } else {
                    assert!(
                        standard(modern).is_some(),
                        "{name} (code {code}) imports silently as Normal"
                    );
                }
            }
        }
    }
}
