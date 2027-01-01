use flutter_rust_bridge::frb;
use lumit_core::anim::Property;
use lumit_core::camera::{euler_yxz, rotation, Place};
use lumit_core::fx::effects::camera_track::{filed_under, removed, with_removed};
use lumit_core::model::{
    CameraPose, Composition, Document, EffectInstance, Layer, LayerKind, ShadowMode, TransformGroup,
};
use lumit_core::ops::Op;
use lumit_core::planes::sources;
use lumit_render::track::surface::{disc, lying, Lying};
use lumit_render::track::{linked_pose, repair, solved};

use crate::api::{layer::LayerReference, projection, BridgeError};

#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq)]
pub struct BridgeTrackSurface {
    pub rim: Vec<f64>,
    pub cross: Vec<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BridgeTrackItem {
    NullLayer,
    Text,
    Solid,
    Shadow,
}

const CATCHER: f64 = 4.0;
const SAME_TURN: f64 = 0.02;
const SAME_PLACE: f64 = 0.02;

fn short_edge(comp: &Composition) -> f64 {
    f64::from(comp.width.min(comp.height))
}

#[frb(sync)]
#[must_use]
pub fn track_surface(
    tracked: LayerReference,
    tracks: Vec<u32>,
    frame: i64,
) -> Option<BridgeTrackSurface> {
    let doc = tracked.document().ok()?;
    let comp = doc.comp(tracked.comp_id)?;
    let t = comp.frame_rate.time_of_frame(frame).ok()?.0.to_f64();
    let (media, shown) = projection::solved_at(&tracked, &doc, t).ok()?;
    let found = disc(media, shown, &tracks, short_edge(comp))?;
    let half = [f64::from(comp.width) * 0.5, f64::from(comp.height) * 0.5];
    let flat = |at: &[[f64; 2]]| {
        at.iter()
            .flat_map(|p| [half[0] + p[0], half[1] + p[1]])
            .collect()
    };
    Some(BridgeTrackSurface {
        rim: flat(&found.rim),
        cross: flat(&found.cross),
    })
}

#[frb(sync)]
pub fn add_item_at_points(
    tracked: LayerReference,
    tracks: Vec<u32>,
    frame: i64,
    item: BridgeTrackItem,
) -> Result<LayerReference, BridgeError> {
    let comp = tracked.composition()?;
    let doc = tracked.document()?;
    let t = comp.frame_rate.time_of_frame(frame);
    let t = t.map_err(|_| BridgeError::InvalidTime)?.0.to_f64();
    let (media, shown) = projection::solved_at(&tracked, &doc, t)?;
    let found = lying(media, shown, &tracks, short_edge(&comp)).ok_or(BridgeError::NoSolve)?;

    let mut ops = Vec::new();
    let solve = solved(media, shown).and_then(|s| s.pose(shown));
    if !follows(&doc, &comp, &tracked, t, solve, &found) {
        ops.push(Op::AddLayer {
            comp: tracked.comp_id,
            index: 0,
            layer: Box::new(super::solved_camera_layer(&comp, tracked.layer_id)),
        });
    }
    let space = projection::solve_space(&doc, &tracked, t);
    let (mut layer, needed) = made(item, &doc, &comp, &found);
    ops.extend(needed);
    lay(&mut layer.transform, &found, space);
    layer.switches.three_d = true;
    crate::edits::solo_on_arrival(&mut layer, comp.layers.iter());
    let id = layer.id;
    ops.push(Op::AddLayer {
        comp: tracked.comp_id,
        index: 0,
        layer: Box::new(layer),
    });
    tracked.commit(Op::Batch { ops })?;
    Ok(LayerReference::new(tracked.project_id, tracked.comp_id, id))
}

fn made(
    item: BridgeTrackItem,
    doc: &Document,
    comp: &Composition,
    found: &Lying,
) -> (Layer, Vec<Op>) {
    let across = 2.0 * found.radius / found.unit;
    let solid = |across: f64| {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let edge = across.round().clamp(2.0, 4096.0) as u32;
        let (def, name, ops) = crate::edits::white_solid_ops(doc, edge, edge);
        let middle = || Property::fixed(f64::from(edge) * 0.5);
        let transform = TransformGroup {
            anchor_x: middle(),
            anchor_y: middle(),
            ..TransformGroup::default()
        };
        let kind = LayerKind::Solid { def };
        let layer = crate::edits::base_layer(name, kind, comp.duration.0, transform);
        (layer, ops)
    };
    match item {
        BridgeTrackItem::NullLayer => {
            let mut layer = crate::edits::null_layer(comp);
            layer.name = "Track null".to_owned();
            (layer, Vec::new())
        }
        BridgeTrackItem::Text => {
            let mut layer = crate::api::composition::text::starter(comp, "Text".into());
            if let LayerKind::Text { document } = &mut layer.kind {
                document.paragraph.align = lumit_core::text::TextAlign::Centre;
            }
            (layer, Vec::new())
        }
        BridgeTrackItem::Solid => solid(across),
        BridgeTrackItem::Shadow => {
            let (mut layer, ops) = solid(across * CATCHER);
            layer.name = "Shadow catcher".to_owned();
            layer.transform.material.accepts_shadows = ShadowMode::Only;
            (layer, ops)
        }
    }
}

fn lay(transform: &mut TransformGroup, found: &Lying, space: Option<Place>) {
    let own = Place {
        m: found.turn,
        t: found.middle.into(),
        lean: lumit_core::camera::UPRIGHT,
    };
    let laid = space.map_or(own, |space| own.within(&space));
    let long = |k: usize| {
        let column = [0, 1, 2].map(|r| laid.m[r][k]);
        column.iter().map(|v| v * v).sum::<f64>().sqrt()
    };
    let grown = ((long(0) + long(1)) * 0.5).max(1e-9);
    let turn = euler_yxz(&laid.m.map(|row| row.map(|v| v / grown)));
    let size = || Property::fixed(found.unit * grown * 100.0);
    transform.position_x = Property::fixed(laid.t.0);
    transform.position_y = Property::fixed(laid.t.1);
    transform.position_z = Property::fixed(laid.t.2);
    transform.rotation_x = Property::fixed(turn.0);
    transform.rotation_y = Property::fixed(turn.1);
    transform.rotation = Property::fixed(turn.2);
    transform.scale_x = size();
    transform.scale_y = size();
}

fn follows(
    doc: &std::sync::Arc<Document>,
    comp: &Composition,
    tracked: &LayerReference,
    t: f64,
    solve: Option<CameraPose>,
    found: &Lying,
) -> bool {
    let linked = |l: &Layer| matches!(l.kind, LayerKind::Camera { solve_link: Some(id), .. } if id == tracked.layer_id);
    if comp.layers.iter().any(linked) {
        return true;
    }
    let (Some(_), Some(solve)) = (comp.active_camera(t), solve) else {
        return false;
    };
    let now = linked_pose(doc, comp, t).map_or_else(
        || lumit_render::track::camera_pose(doc, comp, t),
        |linked| linked.pose,
    );
    let (a, b) = (now.position, solve.position);
    let off = (a.0 - b.0).hypot(a.1 - b.1).hypot(a.2 - b.2);
    let (m, n) = (rotation(now.rotation_deg), rotation(solve.rotation_deg));
    let turned = |r: usize, c: usize| (m[r][c] - n[r][c]).abs() <= SAME_TURN;
    let away = found.unit * solve.zoom;
    off <= away * SAME_PLACE && (0..9).all(|k| turned(k / 3, k % 3))
}

#[frb(sync)]
pub fn delete_tracked_points(
    tracked: LayerReference,
    tracks: Vec<u32>,
    frame: i64,
) -> Result<(), BridgeError> {
    let doc = tracked.document()?;
    let comp = tracked.composition()?;
    let item = tracked.item()?;
    let t = comp.frame_rate.time_of_frame(frame);
    let t = t.map_err(|_| BridgeError::InvalidTime)?.0.to_f64();
    let (from, shown) = projection::solved_at(&tracked, &doc, t)?;
    let gone = repair::removing(from, shown, &tracks);
    if gone.is_empty() {
        return Err(BridgeError::NoSolve);
    }
    let fx = worn_at(&item, t).ok_or(BridgeError::InvalidEffect)?;
    let next = with_removed(fx, &gone);
    let job = super::action::camera_job(&tracked, &item, fx, removed(&next))?;
    let to = job.media;
    repair::stand_in(from, to, &gone);
    let edit = sources::rewrite(tracked.comp_id, &item, fx.id, |worn| {
        if let Some(slot) = worn.iter_mut().find(|e| e.id == next.id) {
            *slot = next;
        }
    });
    tracked.commit(edit)?;
    match repair::request(job) {
        lumit_render::track::Requested::Started => Ok(()),
        _ => Err(BridgeError::AnalysisBusy),
    }
}

fn worn_at(layer: &Layer, t: f64) -> Option<&EffectInstance> {
    let lt = lumit_core::time::layer_time(t, layer.start_offset.0);
    let on_clip = match &layer.kind {
        LayerKind::Sequence { clips } => lumit_core::sequence::resolve(clips, lt)
            .and_then(|(id, ..)| clips.iter().find(|c| c.id == id))
            .map(|c| c.effects.as_slice()),
        _ => None,
    };
    let worn = layer.effects.iter().chain(on_clip.unwrap_or_default());
    worn.filter(|e| e.effect.match_name == lumit_core::track::CAMERA_TRACK)
        .min_by_key(|e| !e.enabled)
}

pub(crate) fn solve_of(layer: &LayerReference) -> Option<uuid::Uuid> {
    let item = layer.item().ok()?;
    let source = lumit_core::track::tracked_source_id(&item)?;
    Some(filed_under(source, sources::worn(&item)))
}
