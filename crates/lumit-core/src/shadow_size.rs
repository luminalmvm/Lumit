use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Weak};

use uuid::Uuid;

use crate::anim::{Animation, Property};
use crate::fx::effects::{cloud, particulate::rows::is_scene, smoke};
use crate::group::{header_live, retime::GroupClocks};
use crate::model::{
    any_picture_solo, collapse_state, CollapseState, Composition, Document, Layer, LayerKind,
    ShadowMode,
};
use crate::sequence::{placement::collapses, Clip, ClipSource};

pub const FEW_CASTERS: usize = 16;
pub const LAYERS_ROOM: u64 = 384 << 20;
pub const HAZE_ROOM: u64 = 128 << 20;
pub const LARGEST: u32 = 1024;
const SMALLEST: u32 = 64;

#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Load {
    opaque: usize,
    see_through: usize,
    flat: usize,
    longest: u32,
}

impl Load {
    fn casters(self) -> usize {
        self.opaque + self.see_through
    }

    fn with(self, o: Self) -> Self {
        Self {
            opaque: self.opaque + o.opaque,
            see_through: self.see_through + o.see_through,
            flat: self.flat + o.flat,
            longest: self.longest.max(o.longest),
        }
    }

    fn without(self, o: Self) -> Self {
        Self {
            opaque: self.opaque - o.opaque,
            see_through: self.see_through - o.see_through,
            flat: self.flat - o.flat,
            longest: self.longest,
        }
    }

    fn or(self, o: Self) -> Self {
        Self {
            opaque: self.opaque.max(o.opaque),
            see_through: self.see_through.max(o.see_through),
            flat: self.flat.max(o.flat),
            longest: self.longest.max(o.longest),
        }
    }
}

type Shots = Arc<[(f64, Load)]>;

#[must_use]
pub fn sides(doc: &Arc<Document>, comp: &Composition, t: f64) -> Option<[u32; 2]> {
    let comp = doc.comp(comp.id).unwrap_or(comp);
    let shots = kept_shots(doc, comp);
    let (_, most) = shots.iter().find(|(until, _)| t < *until)?;
    sized(comp, *most)
}

fn kept_shots(doc: &Arc<Document>, comp: &Composition) -> Shots {
    thread_local! {
        static KEPT: RefCell<(Weak<Document>, HashMap<Uuid, Shots>)> = RefCell::default();
    }
    let made = || shots(doc, comp, &mut vec![comp.id]).into();
    if doc.comp(comp.id).is_none() {
        return made();
    }
    KEPT.with(|kept| {
        let mut kept = kept.borrow_mut();
        if !std::ptr::eq(kept.0.as_ptr(), Arc::as_ptr(doc)) {
            *kept = (Arc::downgrade(doc), HashMap::new());
        }
        Arc::clone(kept.1.entry(comp.id).or_insert_with(made))
    })
}

fn sized(comp: &Composition, most: Load) -> Option<[u32; 2]> {
    if most.casters() <= FEW_CASTERS {
        return None;
    }
    let full = (most.longest.min(LARGEST) * 4 / 3)
        .next_power_of_two()
        .clamp(SMALLEST, LARGEST);
    let frame = comp.width.max(comp.height).max(SMALLEST);
    let runs = most.opaque.min(most.flat + 1);
    let split = most.see_through + (most.opaque + 3 * runs) / 4;
    let whole = most.see_through + most.opaque.div_ceil(4);
    let layers = full.min(frame.checked_next_power_of_two().unwrap_or(LARGEST));
    Some([
        fitted(layers, split, LAYERS_ROOM),
        fitted(full, whole, HAZE_ROOM),
    ])
}

#[must_use]
pub fn fitted(mut side: u32, squares: usize, room: u64) -> u32 {
    while side > SMALLEST && u64::from(side).pow(2) * 16 / 3 * squares as u64 > room {
        side /= 2;
    }
    side
}

fn shots(doc: &Document, comp: &Composition, path: &mut Vec<Uuid>) -> Vec<(f64, Load)> {
    let solo = any_picture_solo(comp);
    let clocks = GroupClocks::new(comp);
    let headers = comp.groups.iter().filter(|g| header_live(g));
    let shared = headers.clone().any(|g| g.pass_through);
    let mut now = Load {
        flat: headers.count(),
        ..Load::default()
    };
    let mut edges: Vec<(f64, bool, Load)> = Vec::new();
    for layer in &comp.layers {
        if layer.audio_only
            || !layer.switches.visible
            || layer.graph.out_unwired
            || (solo && !layer.switches.solo)
        {
            continue;
        }
        let load = load(doc, comp, layer, shared, path);
        if !clocks.groups(layer.id).is_empty() {
            now = now.with(load);
            continue;
        }
        let Some((from, to)) = layer.occupied_span() else {
            continue;
        };
        if load != Load::default() && from < to {
            edges.extend([(from.0.to_f64(), true, load), (to.0.to_f64(), false, load)]);
        }
    }
    edges.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    let (mut most, mut shots) = (now, Vec::new());
    for (at, arrives, load) in edges {
        now = if arrives {
            now.with(load)
        } else {
            now.without(load)
        };
        if now.casters() == 0 && most.casters() > 0 {
            now.longest = 0;
            shots.push((at, most));
            most = now;
        }
        most = most.or(now);
    }
    shots.push((f64::INFINITY, most));
    shots
}

fn load(
    doc: &Document,
    comp: &Composition,
    layer: &Layer,
    shared: bool,
    path: &mut Vec<Uuid>,
) -> Load {
    let own = own_load(doc, layer, shared);
    let (held, only) = match &layer.kind {
        _ if !layer.switches.collapse => return own,
        LayerKind::Precomp { comp } => (HashSet::from([*comp]), true),
        LayerKind::Sequence { clips } => {
            let whole = clips.iter().filter(|clip| collapses(layer, clip));
            let comp = |clip: &Clip| match clip.source {
                ClipSource::Comp(comp) => Some(comp),
                _ => None,
            };
            (whole.filter_map(comp).collect(), false)
        }
        _ => return own,
    };
    let opacity = &layer.transform.opacity.animation;
    let fades = matches!(opacity, Animation::Keyframed(_) | Animation::Layered(_));
    let mut shown = layer.clone();
    if fades {
        shown.transform.opacity = Property::fixed(100.0);
    }
    let mut inside = None;
    for id in held {
        shown.kind = LayerKind::Precomp { comp: id };
        let spliced = collapse_state(doc, comp, &shown, 0.0) == CollapseState::Active;
        let nested = doc
            .comp(id)
            .filter(|_| spliced && !crate::nesting::stops(path, &id));
        let Some(nested) = nested else {
            continue;
        };
        path.push(id);
        let shots = shots(doc, nested, path);
        path.pop();
        let most = |a: Load, (_, b): (f64, Load)| a.or(b);
        inside = Some(shots.into_iter().fold(inside.unwrap_or_default(), most));
    }
    match inside {
        Some(inside) if only && !fades => inside,
        inside => own.or(inside.unwrap_or_default()),
    }
}

fn own_load(doc: &Document, layer: &Layer, shared: bool) -> Load {
    let pictured = !matches!(
        layer.kind,
        LayerKind::Light { .. } | LayerKind::Camera { .. } | LayerKind::Null
    );
    if !layer.switches.three_d {
        return Load {
            flat: usize::from(pictured),
            ..Load::default()
        };
    }
    let m = &layer.transform.material;
    if m.casts_shadows == ShadowMode::Off
        || !pictured
        || layer.is_adjustment()
        || crate::extrude::draws_mesh(layer)
        || (layer.switches.fx && layer.effects.iter().any(is_scene))
        || smoke::on_layer(layer).is_some()
        || cloud::on_layer(layer).is_some()
    {
        return Load::default();
    }
    let clear = !crate::paint::is_static_zero(&m.light_transmission);
    Load {
        opaque: usize::from(!clear),
        see_through: usize::from(clear),
        flat: 0,
        longest: longest(doc, layer, shared),
    }
}

fn longest(doc: &Document, layer: &Layer, shared: bool) -> u32 {
    let grows = shared
        || layer.puppet.is_some()
        || (layer.effects.iter().chain(&layer.styles)).any(|e| e.enabled);
    match layer.kind {
        LayerKind::Solid { def } if !grows => {
            doc.solid(def).map_or(LARGEST, |s| s.width.max(s.height))
        }
        _ => LARGEST,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests;
