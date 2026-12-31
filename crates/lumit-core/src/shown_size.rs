//! The largest size a footage layer is shown at, as a fraction of its own
//! size, so a preview can decode it no bigger (Settings → Performance →
//! Decode footage at shown size).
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

use std::cell::OnceCell;
use std::collections::HashSet;

use uuid::Uuid;

use crate::anim::{Animation, Property};
use crate::fx::builtins::stamps_unplaced;
use crate::model::{Document, Layer, LayerKind, ProjectItem};

/// The smallest fraction a layer is decoded at, however small it is shown.
const SMALLEST: f64 = 1.0 / 16.0;

/// Headroom over the largest key, for an eased key that overshoots it.
const HEADROOM: f64 = 1.1;

pub struct ShownSize<'a> {
    doc: &'a Document,
    own_size: OnceCell<HashSet<Uuid>>,
}

impl<'a> ShownSize<'a> {
    #[must_use]
    pub fn new(doc: &'a Document) -> Self {
        Self {
            doc,
            own_size: OnceCell::new(),
        }
    }

    /// The fraction of its own size `layer` can be decoded at, or `None` to
    /// decode it at its own size.
    #[must_use]
    pub fn largest_scale(&self, layer: &Layer) -> Option<f32> {
        if layer.parent.is_some()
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
        let scale = step(x.max(y) / 100.0 * HEADROOM)?;
        let own_size = self.own_size.get_or_init(|| {
            let mut layers = collapsed(self.doc);
            layers.extend(stamped(self.doc));
            layers
        });
        (!own_size.contains(&layer.id)).then_some(scale)
    }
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
        let kind = LayerKind::Footage {
            item: Uuid::now_v7(),
        };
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

        assert_eq!(ShownSize::new(&doc).largest_scale(&small), step(0.275));
        doc.comp_mut(outer).unwrap().layers[0].switches.collapse = true;
        assert_eq!(ShownSize::new(&doc).largest_scale(&small), None);
        doc.comp_mut(outer).unwrap().layers[0].switches.collapse = false;

        let mut copies = crate::fx::builtins::instantiate("clone_to_points").unwrap();
        for p in copies.params.iter_mut().filter(|p| p.id == "clone_layer_2") {
            p.value = crate::model::EffectValue::Layer(Some(small.id));
        }
        let mut owner = small.clone();
        owner.id = Uuid::now_v7();
        owner.effects = vec![copies];
        doc.comp_mut(inner).unwrap().layers.push(owner);
        assert_eq!(ShownSize::new(&doc).largest_scale(&small), step(0.275));
        crate::fx::builtins::keep_unplaced_copies(&mut doc, |_| true);
        assert_eq!(ShownSize::new(&doc).largest_scale(&small), None);
    }
}
