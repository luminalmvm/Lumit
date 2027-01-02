//! The largest size a footage layer is shown at, as a fraction of its own
//! size: a preview decodes it no smaller, and can decode it no bigger
//! (Settings → Performance → Decode footage at shown size).
//!
//! The idea follows Venturi's "Decode at the size media show at"
//! (github.com/VenturiVideo/Venturi pull 108, GPL-3.0-or-later): the largest
//! scale a clip reaches, keys included, rounded up in steps of √2 so a scale
//! being animated does not drop the cache at every frame. No code is taken from
//! it.
//!
//! **Only where nothing else reads the pixels at their own size.** A layer
//! with a parent, in 3D, with masks, paint, a puppet, effects, styles or a
//! driver graph, inside a precomp whose transformations collapse into the comp
//! above, or stamped at its own size, answers `None` and decodes as before. So
//! does a scale an expression drives, since nothing tells how large it gets.
//!
//! Both the decode plan and the frame's name in the cache ask this, with the
//! same document, so the width the pixels are decoded at is the width the name
//! says.

use std::cell::{OnceCell, RefCell};
use std::collections::{HashMap, HashSet};

use uuid::Uuid;

use crate::anim::{Animation, Property};
use crate::fx::builtins::stamps_unplaced;
use crate::model::{Document, Layer, LayerKind, ProjectItem, TransformGroup};
use crate::sequence::{Clip, ClipSource};

/// The smallest fraction a layer is decoded at, however small it is shown.
const SMALLEST: f64 = 1.0 / 16.0;

/// Headroom over the largest key, for an eased key that overshoots it.
const HEADROOM: f64 = 1.1;

pub struct ShownSize<'a> {
    doc: &'a Document,
    own_size: OnceCell<HashSet<Uuid>>,
    layers: OnceCell<HashMap<Uuid, &'a Layer>>,
    clips: RefCell<HashMap<(Uuid, Uuid), f64>>,
}

impl<'a> ShownSize<'a> {
    #[must_use]
    pub fn new(doc: &'a Document) -> Self {
        Self {
            doc,
            own_size: OnceCell::new(),
            layers: OnceCell::new(),
            clips: RefCell::default(),
        }
    }

    /// The fraction of its own size `item` is shown at on `layer`: over 1 where
    /// enlarged, under 1 only if `smaller`, or `None` to decode it as it is.
    #[must_use]
    pub fn scale(&self, layer: &Layer, item: Uuid, smaller: bool) -> Option<f32> {
        let placed = match &layer.kind {
            LayerKind::Sequence { clips } => *self
                .clips
                .borrow_mut()
                .entry((layer.id, item))
                .or_insert_with(|| clips_scale(clips, item)),
            _ => 1.0,
        };
        enlarged(own_scale(layer) * placed * self.parents_scale(layer)).or_else(|| {
            smaller
                .then(|| self.largest_scale(layer, placed.max(1.0)))
                .flatten()
        })
    }

    fn parents_scale(&self, layer: &Layer) -> f64 {
        let (mut child, mut scale) = (layer, 1.0);
        if child.parent.is_none() {
            return scale;
        }
        let layers = self.layers.get_or_init(|| {
            let comps = self.doc.items.iter().filter_map(|item| match item {
                ProjectItem::Composition(comp) => Some(comp),
                _ => None,
            });
            comps
                .flat_map(|comp| comp.layers.iter().map(|l| (l.id, l)))
                .collect()
        });
        for _ in 0..layers.len() {
            let Some(parent) = child.parent.and_then(|id| layers.get(&id)) else {
                break;
            };
            scale *= own_scale(parent) * crate::tracking::largest(parent, child);
            child = parent;
        }
        scale
    }

    fn pinned_scale(&self, layer: &Layer) -> Option<f64> {
        layer.pin_fit()?;
        let scale = self.parents_scale(layer);
        let layers = self.layers.get()?;
        let mut parent = layers.get(&layer.parent?);
        for _ in 0..layers.len() {
            let Some(on) = parent else {
                return Some(scale);
            };
            most(&on.transform.scale_x).zip(most(&on.transform.scale_y))?;
            if on.is_3d() {
                return None;
            }
            parent = on.parent.and_then(|id| layers.get(&id));
        }
        None
    }

    fn largest_scale(&self, layer: &Layer, placed: f64) -> Option<f32> {
        let pinned = self.pinned_scale(layer);
        if (layer.parent.is_some() && pinned.is_none())
            || layer.is_3d()
            || layer.adjustment
            || !layer.masks.is_empty()
            || !layer.paint.is_empty()
            || layer.puppet.is_some()
            || !layer.styles.is_empty()
            || !layer.graph.is_empty()
            || (layer.switches.fx && !layer.effects.is_empty())
        {
            return None;
        }
        let x = most(&layer.transform.scale_x)?;
        let y = most(&layer.transform.scale_y)?;
        let on = pinned.unwrap_or(1.0);
        let scale = step(x.max(y) / 100.0 * placed * on * HEADROOM)?;
        let own_size = self.own_size.get_or_init(|| {
            let mut layers = collapsed(self.doc);
            layers.extend(stamped(self.doc));
            layers
        });
        (!own_size.contains(&layer.id)).then_some(scale)
    }
}

fn own_scale(layer: &Layer) -> f64 {
    most_of(&layer.transform)
}

pub(crate) fn most_of(t: &TransformGroup) -> f64 {
    most(&t.scale_x)
        .zip(most(&t.scale_y))
        .map_or(1.0, |(x, y)| x.max(y) / 100.0)
}

fn clips_scale(clips: &[Clip], item: Uuid) -> f64 {
    let placed = clips
        .iter()
        .filter(|clip| clip.source == ClipSource::Footage(item))
        .map(|clip| {
            let Some(placement) = &clip.placement else {
                return 1.0;
            };
            let (t, (x, y)) = (&placement.transform, placement.factors());
            most(&t.scale_x)
                .zip(most(&t.scale_y))
                .map_or(1.0, |(sx, sy)| (sx * x.abs()).max(sy * y.abs()) / 100.0)
        });
    placed.reduce(f64::max).unwrap_or(1.0)
}

fn enlarged(scale: f64) -> Option<f32> {
    (scale.is_finite() && scale > 1.001)
        .then(|| ((scale.log2() * 4.0 - 1e-6).ceil() / 4.0).exp2() as f32)
}

/// The largest magnitude `p` takes, or `None` when an expression drives it.
fn most(p: &Property) -> Option<f64> {
    match &p.animation {
        Animation::Static(v) => Some(v.abs()),
        Animation::Keyframed(keys) => keys.iter().map(|k| k.value.abs()).reduce(f64::max),
        Animation::Layered(_) | Animation::Expression(_) => None,
    }
}

/// `scale` rounded up to a power of √2, or `None` at its own size or more.
#[must_use]
pub fn step(scale: f64) -> Option<f32> {
    if !scale.is_finite() || scale >= 1.0 {
        return None;
    }
    let halves = (scale.max(SMALLEST).log2() * 2.0).ceil();
    let stepped = (halves / 2.0).exp2();
    (stepped < 1.0).then_some(stepped as f32)
}

fn stamped(doc: &Document) -> impl Iterator<Item = Uuid> + '_ {
    doc.all_effects().flat_map(move |e| {
        let rows = e.params.iter().filter(move |p| stamps_unplaced(e, &p.id));
        rows.filter_map(move |p| e.layer_ref(&p.id))
    })
}

/// The layers of every comp that a collapsed Precomp layer splices into the
/// comp above, where they are shown at that comp's transform rather than their
/// own comp's size.
fn collapsed(doc: &Document) -> HashSet<Uuid> {
    let comps = || {
        doc.items.iter().filter_map(|item| match item {
            ProjectItem::Composition(comp) => Some(comp),
            _ => None,
        })
    };
    let spliced: HashSet<Uuid> = comps()
        .flat_map(|comp| &comp.layers)
        .filter(|l| l.switches.collapse)
        .filter_map(|l| match l.kind {
            LayerKind::Precomp { comp } => Some(comp),
            _ => None,
        })
        .collect();
    spliced
        .into_iter()
        .filter_map(|id| doc.comp(id))
        .flat_map(|comp| &comp.layers)
        .map(|l| l.id)
        .collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn the_scale_rounds_up_to_a_step_of_root_two() {
        assert_eq!(step(1.0), None, "its own size decodes as it is");
        assert_eq!(step(1.5), None, "larger than its own size too");
        assert_eq!(step(0.5), Some(0.5));
        let s = step(0.3).unwrap();
        assert!(
            (s - 0.353_553_4).abs() < 1e-4,
            "0.3 goes up to √2/4, got {s}"
        );
        assert_eq!(step(0.001), Some(0.0625), "never below a sixteenth");
        assert_eq!(step(f64::NAN), None);
    }

    #[test]
    fn enlarged_footage_is_asked_for_at_the_size_it_is_shown() {
        use crate::edits::{base_layer, new_comp_ops, CompSettings};
        use crate::time::{Duration, FrameRate, Rational};

        let seconds = Rational::new(4, 1).unwrap();
        let mut doc = Document::new();
        let settings = CompSettings {
            name: String::new(),
            width: 64,
            height: 64,
            frame_rate: FrameRate::new(25, 1).unwrap(),
            duration: Duration(seconds),
            background: [0.0; 4],
            shutter_angle: 180.0,
            motion_blur_samples: 1,
            motion_blur_limit: 1,
        };
        let (comp, ops) = new_comp_ops(&doc, settings, None);
        for op in &ops {
            crate::ops::apply(&mut doc, op).unwrap();
        }
        let item = Uuid::now_v7();
        let made = |x: f64, y: f64| {
            let mut layer = base_layer(
                "clip".into(),
                LayerKind::Footage { item },
                seconds,
                Default::default(),
            );
            layer.transform.scale_x = Property::fixed(x);
            layer.transform.scale_y = Property::fixed(y);
            layer
        };
        let null = made(400.0, 400.0);
        doc.comp_mut(comp).unwrap().layers.push(null.clone());
        let ask = |layer: &Layer, smaller| ShownSize::new(&doc).scale(layer, item, smaller);

        for smaller in [false, true] {
            assert_eq!(ask(&made(400.0, 400.0), smaller), Some(4.0));
            assert_eq!(ask(&made(100.0, -200.0), smaller), Some(2.0), "either way");
            assert_eq!(ask(&made(100.0, 100.0), smaller), None);
            let mut child = made(50.0, 50.0);
            child.parent = Some(null.id);
            assert_eq!(ask(&child, smaller), Some(2.0), "its parent enlarges it");
        }
        assert_eq!(ask(&made(50.0, 50.0), false), None);
        assert_eq!(ask(&made(50.0, 50.0), true), step(0.55));
        let mut worn = made(400.0, 400.0);
        worn.effects = vec![crate::fx::builtins::instantiate("blur").unwrap()];
        assert_eq!(ask(&worn, false), Some(4.0), "whatever it wears");

        use crate::tracking::{surface, Follow, Mark, Seen, TrackPoint};
        for (wide, smaller, enlarged) in [(20.0, step(0.22), None), (200.0, None, Some(2.0))] {
            let quad = [[0.0, 0.0], [wide, 0.0], [wide, wide], [0.0, wide]];
            let mut wall = made(100.0, 100.0);
            let mark = Mark::on(quad, 10.0, 0.0);
            let mut point = TrackPoint {
                id: Uuid::now_v7(),
                name: String::new(),
                colour: 0,
                half: 10.0,
                reach: 10.0,
                source: item,
                fps: 25.0,
                frames: 1,
                path: Default::default(),
                extra: Default::default(),
            };
            point.path.set(0, Seen::key(mark));
            let mut sign = made(50.0, 50.0);
            sign.parent = Some(wall.id);
            let mut follow = Follow::on(vec![point.id], [true; 3]);
            let none = (0.0, 0.0, 0.0);
            let own = crate::camera::place(none, none, (50.0, 50.0, 100.0), none);
            let picture = surface::Picture {
                rect: [0.0, 0.0, 100.0, 100.0],
                fill: true,
            };
            (follow.was, follow.fit) = (vec![mark], surface::fit(&own, picture, &quad));
            (sign.tracking.follows, wall.tracking.points) = (Some(follow), vec![point]);
            let mut doc = doc.clone();
            doc.comp_mut(comp).unwrap().layers.push(wall.clone());
            let ask = |doc: &Document, smaller| ShownSize::new(doc).scale(&sign, item, smaller);
            assert_eq!(ask(&doc, false), enlarged, "a surface {wide} wide");
            assert_eq!(ask(&doc, true), enlarged.or(smaller));
            let layers = &mut doc.comp_mut(comp).unwrap().layers;
            layers.last_mut().unwrap().switches.three_d = true;
            assert_eq!(ask(&doc, true), enlarged, "a camera may come closer");
        }
    }

    #[test]
    fn a_still_or_keyed_scale_is_read_at_its_largest() {
        assert_eq!(most(&Property::fixed(-40.0)), Some(40.0));
        assert_eq!(
            most(&Property {
                animation: Animation::Expression("value".into()),
                extra: serde_json::Map::new(),
            }),
            None
        );
    }

    #[test]
    fn a_layer_in_a_collapsed_comp_or_stamped_unplaced_decodes_at_its_own_size() {
        use crate::anim::Property;
        use crate::edits::{base_layer, new_comp_ops, precomp_layer, CompSettings};
        use crate::time::{Duration, FrameRate, Rational};

        let mut doc = Document::new();
        let mut comp = || {
            let settings = CompSettings {
                name: String::new(),
                width: 64,
                height: 64,
                frame_rate: FrameRate::new(25, 1).unwrap(),
                duration: Duration(Rational::new(4, 1).unwrap()),
                background: [0.0; 4],
                shutter_angle: 180.0,
                motion_blur_samples: 1,
                motion_blur_limit: 1,
            };
            let (id, ops) = new_comp_ops(&doc, settings, None);
            for op in &ops {
                crate::ops::apply(&mut doc, op).unwrap();
            }
            id
        };
        let (outer, inner) = (comp(), comp());
        let item = Uuid::now_v7();
        let kind = LayerKind::Footage { item };
        let mut small = base_layer(
            "clip".into(),
            kind,
            Rational::new(4, 1).unwrap(),
            Default::default(),
        );
        small.transform.scale_x = Property::fixed(25.0);
        small.transform.scale_y = Property::fixed(25.0);
        doc.comp_mut(inner).unwrap().layers.push(small.clone());
        let nested = precomp_layer(&doc, doc.comp(outer).unwrap(), doc.comp(inner).unwrap());
        doc.comp_mut(outer).unwrap().layers.push(nested);

        assert_eq!(ShownSize::new(&doc).scale(&small, item, true), step(0.275));
        doc.comp_mut(outer).unwrap().layers[0].switches.collapse = true;
        assert_eq!(ShownSize::new(&doc).scale(&small, item, true), None);
        doc.comp_mut(outer).unwrap().layers[0].switches.collapse = false;

        let mut copies = crate::fx::builtins::instantiate("clone_to_points").unwrap();
        for p in copies.params.iter_mut().filter(|p| p.id == "clone_layer_2") {
            p.value = crate::model::EffectValue::Layer(Some(small.id));
        }
        let mut owner = small.clone();
        owner.id = Uuid::now_v7();
        owner.effects = vec![copies];
        doc.comp_mut(inner).unwrap().layers.push(owner);
        assert_eq!(ShownSize::new(&doc).scale(&small, item, true), step(0.275));
        crate::fx::builtins::keep_unplaced_copies(&mut doc, |_| true);
        assert_eq!(ShownSize::new(&doc).scale(&small, item, true), None);
    }
}
