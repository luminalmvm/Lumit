//! Occlusion culling (docs/06-RENDER-PIPELINE.md §1.1): when a layer
//! provably paints every pixel of the frame, the layers beneath it are never
//! seen and need not be decoded, uploaded, effected or composited.
//!
//! # In plain terms
//!
//! A full-frame opaque solid hides everything under it. Rendering what it
//! hides is wasted work, so the draw builder and the decode planner both ask
//! this one question and skip the layers below the answer. The question is
//! asked as narrowly as possible: the cull must be invisible in the picture,
//! so every case where a layer below could still reach the frame — a matte,
//! an effect reading another layer, an adjustment above, a camera, a blend
//! mode, a mask, anything animated by an expression — refuses to cull. Being
//! over-cautious costs nothing but speed; being wrong costs pixels.
//!
//! Thread role: pure function over the snapshot; any thread.

use crate::model::{BlendMode, Composition, Document, EffectValue, Layer, LayerKind, LightKind};
use crate::time::layer_time;

#[must_use]
pub fn shown(comp: &Composition, layer: &Layer) -> bool {
    !layer.audio_only
        && layer.switches.visible
        && !layer.graph.out_unwired
        && (layer.switches.solo || !crate::model::any_picture_solo(comp))
}

/// The index (0 = top of the stack) of the topmost layer in `comp` that, at
/// comp time `t`, fully covers the frame with opaque pixels — so that every
/// layer below it may be skipped. `None` when no layer qualifies or when
/// anything in the comp could make a skipped layer matter.
///
/// v1 accepts only a Solid layer (a solid colour whose alpha is 1) that is
/// visible, in span, soloed if anything is, 2D, Normal blend at full opacity,
/// with no masks, paint, Puppet pins, enabled effects or motion blur, whose placement (its
/// own transform and its parent chain, none of them 3D, driven by an
/// expression or on a curved path) covers the comp rectangle. Rotation and scale are allowed: a
/// turned or stretched layer is still a parallelogram, so whether it covers
/// the frame is an exact question.
/// The comp must have no active camera and no visible Adjustment layer above
/// the candidate, and no visible layer above it may reference a layer below
/// it as a matte or as an effect's layer input.
#[must_use]
pub fn occluder_index(doc: &Document, comp: &Composition, t: f64) -> Option<usize> {
    if comp.active_camera(t).is_some() {
        return None;
    }
    // A live group header (docs/impl/group-effects.md) can reach any
    // pixel: its unit re-composites the members, its stack can thin their
    // coverage (a blur's soft edge on a full-frame solid), and its layer
    // inputs can read a layer below. Over-cautious by design, like everything
    // here: while any header is live, nothing culls — and the decode planner,
    // which asks this same function, keeps decoding what the unit will draw.
    if comp
        .groups
        .iter()
        .any(|g| crate::group::header_live(g) || crate::group::retime::active(g))
    {
        return None;
    }
    // An Environment light's picture is a layer that is never drawn, so a
    // full-frame one hides nothing.
    let environment = |l: &Layer| matches!(&l.kind, LayerKind::Light { light } if light.kind == LightKind::Environment);
    if comp.layers.iter().any(environment) {
        return None;
    }
    let any_solo = crate::model::any_picture_solo(comp);
    let drawn = |l: &Layer| {
        // An Audio layer never draws, so it is never an occluder and
        // never one of the layers above one that could spoil the cull.
        !l.audio_only
            && l.switches.visible
            && !l.graph.out_unwired
            && t >= l.in_point.0.to_f64()
            && t < l.out_point.0.to_f64()
            && (!any_solo || l.switches.solo)
    };
    let candidate = comp.layers.iter().enumerate().find(|(_, l)| {
        drawn(l)
            && !l.switches.guide
            // A solid acting as an adjustment has set its own colour
            // aside — it shows what is under it, so it hides nothing.
            && !l.is_adjustment()
            && matches!(l.kind, LayerKind::Solid { .. })
            && covers_frame(doc, comp, l, t)
    })?;
    let (idx, _) = candidate;
    let below = |id: uuid::Uuid| comp.layers.iter().skip(idx + 1).any(|l| l.id == id);
    for l in comp.layers.iter().take(idx) {
        if drawn(l) && l.is_adjustment() {
            return None;
        }
        if l.matte.as_ref().is_some_and(|m| below(m.layer)) {
            return None;
        }
        let refs_below = crate::model_material::and_effects(l)
            .filter(|e| e.enabled)
            .any(|e| {
                e.params
                    .iter()
                    .any(|p| matches!(p.value, EffectValue::Layer(Some(id)) if below(id)))
            });
        if refs_below {
            return None;
        }
    }
    Some(idx)
}

/// A 2D placement: `p' = m · p + offset`, with `m` held row by row.
#[derive(Clone, Copy)]
struct Affine {
    m: [[f64; 2]; 2],
    offset: (f64, f64),
}

impl Affine {
    fn apply(self, p: (f64, f64)) -> (f64, f64) {
        (
            self.m[0][0] * p.0 + self.m[0][1] * p.1 + self.offset.0,
            self.m[1][0] * p.0 + self.m[1][1] * p.1 + self.offset.1,
        )
    }

    /// This placement wrapped around `inner`: `inner` first, then this one.
    /// The order the renderer multiplies a parent in front of its child.
    fn around(self, inner: Affine) -> Affine {
        let [[a, b], [c, d]] = self.m;
        let [[e, f], [g, h]] = inner.m;
        let m = [
            [a * e + b * g, a * f + b * h],
            [c * e + d * g, c * f + d * h],
        ];
        Affine {
            m,
            offset: self.apply(inner.offset),
        }
    }

    /// The placement run backwards, or `None` when it squashes the layer to a
    /// line, which covers nothing.
    fn invert(self) -> Option<Affine> {
        let [[a, b], [c, d]] = self.m;
        let det = a * d - b * c;
        if !det.is_finite() || det.abs() < 1e-12 {
            return None;
        }
        let m = [[d / det, -b / det], [-c / det, a / det]];
        let moved = Affine {
            m,
            offset: (0.0, 0.0),
        }
        .apply(self.offset);
        Some(Affine {
            m,
            offset: (-moved.0, -moved.1),
        })
    }
}

/// The layer's own placement at layer time `lt`, or `None` when it leaves the
/// plane or is driven by an expression. Position, rotation and scale about the
/// anchor, in the renderer's own order (`lumit_gpu::composite::place_matrix`).
fn placement(layer: &Layer, lt: f64) -> Option<Affine> {
    let tr = &layer.transform;
    if !tr.orient.is_off() || !tr.motion_path.is_straight() {
        return None;
    }
    let props = [
        &tr.anchor_x,
        &tr.anchor_y,
        &tr.position_x,
        &tr.position_y,
        &tr.scale_x,
        &tr.scale_y,
        &tr.rotation,
        &tr.position_z,
        &tr.rotation_x,
        &tr.rotation_y,
        &tr.opacity,
        &tr.anchor_z,
        &tr.orientation[0],
        &tr.orientation[1],
        &tr.orientation[2],
    ];
    if props.iter().any(|p| p.animation.has_expression()) {
        return None;
    }
    let flat = tr.rotation_x.value_at(lt) == 0.0
        && tr.rotation_y.value_at(lt) == 0.0
        && tr.position_z.value_at(lt) == 0.0
        && tr.anchor_z.value_at(lt) == 0.0
        && tr.orientation.iter().all(|p| p.value_at(lt) == 0.0);
    if !flat {
        return None;
    }
    let (sx, sy) = (
        tr.scale_x.value_at(lt) / 100.0,
        tr.scale_y.value_at(lt) / 100.0,
    );
    let turn = tr.rotation.value_at(lt).to_radians();
    let (cos, sin) = (turn.cos(), turn.sin());
    // An unrotated layer takes the exact numbers it always took: cos 0 is 1
    // and sin 0 is 0, so the scale-only case is unchanged to the bit.
    let m = [[cos * sx, -sin * sy], [sin * sx, cos * sy]];
    let anchor = Affine {
        m,
        offset: (0.0, 0.0),
    }
    .apply((tr.anchor_x.value_at(lt), tr.anchor_y.value_at(lt)));
    Some(Affine {
        m,
        offset: (
            tr.position_x.value_at(lt) - anchor.0,
            tr.position_y.value_at(lt) - anchor.1,
        ),
    })
}

fn covers_frame(doc: &Document, comp: &Composition, layer: &Layer, t: f64) -> bool {
    let LayerKind::Solid { def } = &layer.kind else {
        return false;
    };
    let Some(solid) = doc.solid(*def) else {
        return false;
    };
    let lt = layer_time(t, layer.start_offset.0);
    let plain = solid.colour.0[3] >= 1.0
        && layer.blend == BlendMode::Normal
        && layer.matte.is_none()
        && layer.masks.is_empty()
        && layer.paint.is_empty()
        && layer.puppet.is_none()
        && !layer.switches.three_d
        && !layer.switches.motion_blur
        && !layer.effects.iter().any(|e| e.enabled)
        && layer.transform.opacity.value_at(lt) >= 100.0;
    if !plain {
        return false;
    }
    let Some(own) = placement(layer, lt) else {
        return false;
    };
    // The parent chain wraps the layer's own placement, nearest parent first,
    // each sampled at its own layer time — the order `parent_world_placement`
    // composes in the renderer.
    let mut world = own;
    for (parent, child) in crate::tracking::links(comp, layer) {
        if child.tracking.follows.is_some() {
            return false;
        }
        let Some(p) = placement(parent, layer_time(t, parent.start_offset.0)) else {
            return false;
        };
        world = p.around(world);
    }
    // The layer's rectangle placed anywhere on the plane is a parallelogram,
    // which is convex, so it covers the frame exactly when it holds the
    // frame's four corners. Asked backwards, from each corner to the point of
    // the layer it lands on: fewer sums, and the answer is the same one.
    let Some(back) = world.invert() else {
        return false;
    };
    let (w, h) = (f64::from(solid.width), f64::from(solid.height));
    // Room for the rounding a turn brings, far under a pixel.
    let slack = 1e-9 * w.max(h).max(1.0);
    let frame = [
        (0.0, 0.0),
        (f64::from(comp.width), 0.0),
        (0.0, f64::from(comp.height)),
        (f64::from(comp.width), f64::from(comp.height)),
    ];
    frame.into_iter().all(|corner| {
        let (x, y) = back.apply(corner);
        x >= -slack && y >= -slack && x <= w + slack && y <= h + slack
    })
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::type_complexity
)]
mod tests {
    use super::*;
    use crate::anim::{Animation, Property};
    use crate::model::{
        EffectInstance, EffectKey, EffectNamespace, EffectParam, LinearColour, MatteChannel,
        MatteRef, ProjectItem, SolidDef, Switches, TransformGroup,
    };
    use crate::time::{CompTime, Duration, FrameRate, Rational};
    use uuid::Uuid;

    fn layer(kind: LayerKind, w: u32, h: u32) -> Layer {
        Layer {
            graph: Default::default(),
            markers: Vec::new(),
            id: Uuid::now_v7(),
            name: "l".into(),
            kind,
            in_point: CompTime(Rational::ZERO),
            out_point: CompTime(Rational::new(10, 1).unwrap()),
            start_offset: CompTime(Rational::ZERO),
            transform: TransformGroup {
                anchor_x: Property::fixed(f64::from(w) * 0.5),
                anchor_y: Property::fixed(f64::from(h) * 0.5),
                position_x: Property::fixed(32.0),
                position_y: Property::fixed(32.0),
                ..Default::default()
            },
            matte: None,
            parent: None,
            label: 0,
            volume_db: Property::zero(),
            pan: Property::zero(),
            audio_only: false,
            audio_streams: Default::default(),
            adjustment: false,
            pitch_follows_speed: false,
            audio_routes: Default::default(),
            audio_gain_db: 0.0,
            automation: Default::default(),
            duck: None,
            retime: None,
            interpolation: Default::default(),
            parked_flow: None,
            grade_versions: None,
            graph_inputs: None,
            blend: Default::default(),
            masks: Vec::new(),
            paint: Vec::new(),
            puppet: None,
            tracking: Default::default(),
            effects: Vec::new(),
            styles: Vec::new(),
            switches: Switches::default(),
            extra: serde_json::Map::new(),
        }
    }

    fn scene() -> (Document, Composition) {
        let mut doc = Document::new();
        let mut solid = |w: u32, h: u32| {
            let id = Uuid::now_v7();
            doc.items.push(ProjectItem::Solid(SolidDef {
                id,
                name: "s".into(),
                colour: LinearColour([1.0, 0.0, 0.0, 1.0]),
                width: w,
                height: h,
                extra: serde_json::Map::new(),
            }));
            id
        };
        let top = layer(LayerKind::Solid { def: solid(64, 64) }, 64, 64);
        let under = layer(LayerKind::Solid { def: solid(16, 16) }, 16, 16);
        let comp = Composition {
            graph: None,
            master_volume_db: 0.0,
            master_keys: None,
            master_automation: Default::default(),
            loudness_target: None,
            lighting: Default::default(),
            blending: Default::default(),
            sound_mix: false,
            groups: Vec::new(),
            beat_grid: None,
            id: Uuid::now_v7(),
            name: "c".into(),
            width: 64,
            height: 64,
            frame_rate: FrameRate::new(30, 1).unwrap(),
            duration: Duration(Rational::new(10, 1).unwrap()),
            background: LinearColour::BLACK,
            work_area: None,
            layers: vec![top, under],
            markers: Vec::new(),
            motion_blur: Default::default(),
            extra: serde_json::Map::new(),
        };
        (doc, comp)
    }

    fn layer_ref_effect(target: Uuid) -> EffectInstance {
        EffectInstance {
            id: Uuid::now_v7(),
            effect: EffectKey {
                namespace: EffectNamespace::Builtin,
                match_name: "dof".into(),
                version: 1,
                extra: serde_json::Map::new(),
            },
            enabled: true,
            params: vec![EffectParam::new("depth", EffectValue::Layer(Some(target)))],
            sample_temporally: true,
            custom_name: None,
            linked_pairs: Vec::new(),
            plugin_state: None,
            roto: None,
            extra: serde_json::Map::new(),
        }
    }

    #[test]
    fn a_full_frame_opaque_solid_occludes_what_is_under_it() {
        let (doc, comp) = scene();
        assert_eq!(occluder_index(&doc, &comp, 1.0), Some(0));
    }

    #[test]
    fn anything_that_could_show_the_layers_below_refuses() {
        let disqualify: Vec<(&str, Box<dyn Fn(&mut Composition)>)> = vec![
            (
                "rotation",
                Box::new(|c| c.layers[0].transform.rotation = Property::fixed(1.0)),
            ),
            (
                "flattened to a line",
                Box::new(|c| c.layers[0].transform.scale_x = Property::fixed(0.0)),
            ),
            ("3D", Box::new(|c| c.layers[0].switches.three_d = true)),
            (
                "depth",
                Box::new(|c| c.layers[0].transform.position_z = Property::fixed(1.0)),
            ),
            (
                "opacity",
                Box::new(|c| c.layers[0].transform.opacity = Property::fixed(99.0)),
            ),
            (
                "blend",
                Box::new(|c| c.layers[0].blend = BlendMode::Multiply),
            ),
            (
                "motion blur",
                Box::new(|c| c.layers[0].switches.motion_blur = true),
            ),
            (
                "mask",
                Box::new(|c| {
                    c.layers[0]
                        .masks
                        .push(crate::mask::Mask::rectangle(0.0, 0.0, 64.0, 64.0))
                }),
            ),
            ("hidden", Box::new(|c| c.layers[0].switches.visible = false)),
            (
                "nothing plugged into its Layer out",
                Box::new(|c| c.layers[0].graph.out_unwired = true),
            ),
            (
                "puppet",
                Box::new(|c| {
                    let block = r#"{"reference_time": [0, 1]}"#;
                    c.layers[0].puppet = Some(serde_json::from_str(block).unwrap());
                }),
            ),
            (
                "curved path",
                Box::new(|c| {
                    c.layers[0].transform.motion_path = crate::motion_path::MotionPath::Curved;
                }),
            ),
            (
                "an effect on a hidden layer above",
                Box::new(|c| {
                    let mut l = layer(LayerKind::Null, 1, 1);
                    l.switches.visible = false;
                    l.effects.push(layer_ref_effect(c.layers[1].id));
                    c.layers.insert(0, l);
                }),
            ),
            (
                "soloed below",
                Box::new(|c| c.layers[1].switches.solo = true),
            ),
            (
                "expression",
                Box::new(|c| {
                    c.layers[0].transform.position_x.animation = Animation::Expression("32".into())
                }),
            ),
            (
                "expression under a lane",
                Box::new(|c| {
                    let x = &mut c.layers[0].transform.position_x;
                    x.animation = Animation::Expression("32".into());
                    *x = x.with_still_lane();
                }),
            ),
            (
                "effect",
                Box::new(|c| {
                    let id = c.layers[0].id;
                    c.layers[0].effects.push(layer_ref_effect(id));
                }),
            ),
            (
                "matte from above",
                Box::new(|c| {
                    let under = c.layers[1].id;
                    let mut l = layer(LayerKind::Null, 1, 1);
                    l.matte = Some(MatteRef {
                        layer: under,
                        channel: MatteChannel::Alpha,
                        inverted: false,
                        source: Default::default(),
                    });
                    c.layers.insert(0, l);
                }),
            ),
            (
                "layer input from above",
                Box::new(|c| {
                    let under = c.layers[1].id;
                    let mut l = layer(LayerKind::Null, 1, 1);
                    l.effects.push(layer_ref_effect(under));
                    c.layers.insert(0, l);
                }),
            ),
            (
                "adjustment above",
                Box::new(|c| c.layers.insert(0, layer(LayerKind::Adjustment, 1, 1))),
            ),
            (
                "live group header",
                Box::new(|c| {
                    let member = c.layers[0].id;
                    c.groups.push(crate::group::LayerGroup {
                        id: Uuid::now_v7(),
                        name: "g".into(),
                        label: 0,
                        position: None,
                        pass_through: false,
                        retime: None,
                        members: vec![member],
                        effects: vec![layer_ref_effect(member)],
                    });
                }),
            ),
            (
                "camera",
                Box::new(|c| {
                    c.layers.insert(
                        0,
                        layer(
                            LayerKind::Camera {
                                zoom: Property::fixed(100.0),
                                solve_link: None,
                                correction_base: None,
                                options: Default::default(),
                            },
                            1,
                            1,
                        ),
                    )
                }),
            ),
        ];
        for (why, change) in disqualify {
            let (doc, mut comp) = scene();
            change(&mut comp);
            assert_eq!(
                occluder_index(&doc, &comp, 1.0),
                None,
                "{why} must refuse the cull"
            );
        }
    }
}
