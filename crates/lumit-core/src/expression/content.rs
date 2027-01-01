use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::HashMap;
use std::io;
use std::sync::{Arc, Weak};

use serde::{de::DeserializeOwned, Serialize};
use serde_json::Value;
use uuid::Uuid;

use super::{ExpressionContext, OnLayer};
use crate::anim::Property;
use crate::group::retime::{on_own_clock, GroupClocks};
use crate::model::{Composition, Document, Layer, LayerKind, ProjectItem};
use crate::shape::contents_bounds;
use crate::text::{selector::SelectorKind, TextAnimator};

type Found = (Weak<Document>, HashMap<Uuid, Arc<[Uuid]>>);

struct Finder(&'static [&'static [u8]]);

impl io::Write for Finder {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        match self.0.contains(&bytes) {
            true => Err(io::ErrorKind::Other.into()),
            false => Ok(bytes.len()),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

pub(crate) fn expressed(value: &impl Serialize) -> bool {
    serde_json::to_writer(Finder(&[b"Expression"]), value).is_err()
}

pub(crate) fn moves(value: &impl Serialize) -> bool {
    serde_json::to_writer(Finder(&[b"Expression", b"interp_in"]), value).is_err()
}

fn driven(layer: &Layer) -> bool {
    let words = match &layer.kind {
        LayerKind::Text { document: d } => {
            expressed(&(&d.animators, &d.number, &d.keys, &d.path_offset))
        }
        _ => false,
    };
    words || expressed(&(&layer.masks, &layer.paint, &layer.puppet))
}

impl OnLayer {
    pub fn head(document: Arc<Document>, comp: Uuid, layer: &Layer) -> Self {
        let context = ExpressionContext {
            document,
            comp: Some(comp),
            layer: Some(layer.id),
            comp_time: layer.start_offset.0.to_f64(),
            current_depth: 0,
            inputs: None,
        };
        Self::at(Arc::new(context), 0.0)
    }
}

impl ExpressionContext {
    fn seen_at(&self, own: Option<f64>) -> Option<(Cow<'_, Composition>, f64)> {
        let comp = self.document.comp(self.comp?)?;
        let (_, t, at) = super::ON_FRAME.get().filter(|(id, ..)| *id == comp.id)?;
        let (mut at, clocks) = (at?, GroupClocks::new(comp));
        if let (Some(layer), Some(own)) = (self.layer, own) {
            at.time += own - clocks.comp_time_at(layer, &at);
        }
        Some(clocks.seen_then(comp, &at, t))
    }

    #[must_use]
    pub fn rebuilt_scene(&self) -> Option<(Cow<'_, Composition>, f64)> {
        self.seen_at(None)
    }

    #[must_use]
    pub fn scene(&self) -> Option<(Cow<'_, Composition>, f64)> {
        let comp = self.document.comp(self.comp?)?;
        let own = self.comp_time;
        let clocks = GroupClocks::new(comp);
        let Some(layer) = self.layer.filter(|l| !clocks.groups(*l).is_empty()) else {
            return Some((Cow::Borrowed(comp), own));
        };
        if let Some(seen) = self.seen_at(Some(own)) {
            return Some(seen);
        }
        let frame = super::ON_FRAME.get().filter(|(id, ..)| *id == comp.id);
        let Some((_, t, _)) =
            frame.filter(|(_, t, _)| *t != own || clocks.comp_time(layer, *t) == own)
        else {
            return Some((on_own_clock(comp, layer), own));
        };
        let at = t + (own - clocks.comp_time(layer, t));
        Some((Cow::Borrowed(comp), at))
    }
}

pub fn shape_corners(doc: &Document) -> Vec<(Uuid, Uuid, (f64, f64))> {
    let mut held = None;
    let mut moved = Vec::new();
    for comp in doc.items.iter().filter_map(|item| match item {
        ProjectItem::Composition(comp) => Some(comp),
        _ => None,
    }) {
        for layer in &comp.layers {
            let LayerKind::Shape { contents } = &layer.kind else {
                continue;
            };
            if !expressed(contents) {
                continue;
            }
            let alone = {
                let _off = OnLayer::none();
                contents_bounds(contents, 0.0)
            };
            let whole = held.get_or_insert_with(|| Arc::new(doc.clone()));
            let _on = OnLayer::head(Arc::clone(whole), comp.id, layer);
            if let (Some((x0, y0, ..)), Some((x1, y1, ..))) =
                (alone, contents_bounds(contents, 0.0))
            {
                if (x0, y0) != (x1, y1) {
                    moved.push((comp.id, layer.id, (x0 - x1, y0 - y1)));
                }
            }
        }
    }
    moved
}

fn driven_in(doc: &Arc<Document>, comp: Uuid) -> Arc<[Uuid]> {
    thread_local! {
        static FOUND: RefCell<Found> = RefCell::default();
    }
    FOUND.with(|found| {
        let mut found = found.borrow_mut();
        if !std::ptr::eq(found.0.as_ptr(), Arc::as_ptr(doc)) {
            *found = (Arc::downgrade(doc), HashMap::new());
        }
        let search = || {
            let layers = doc.comp(comp).map_or(&[][..], |c| &c.layers);
            let driven = layers.iter().filter(|l| driven(l));
            driven.map(|l| l.id).collect()
        };
        Arc::clone(found.1.entry(comp).or_insert_with(search))
    })
}

fn settle<T: Serialize + DeserializeOwned>(held: &mut T, read: &dyn Fn(&Property) -> Property) {
    fn walk(v: &mut Value, read: &dyn Fn(&Property) -> Property) {
        let animation = v.get("animation").and_then(Value::as_object);
        if animation.is_some_and(|a| a.contains_key("Expression")) {
            if let Ok(p) = serde_json::from_value::<Property>(v.clone()) {
                *v = serde_json::to_value(read(&p)).unwrap_or_default();
            }
            return;
        }
        match v {
            Value::Object(map) => map.values_mut().for_each(|v| walk(v, read)),
            Value::Array(list) => list.iter_mut().for_each(|v| walk(v, read)),
            _ => {}
        }
    }
    let Ok(mut v) = serde_json::to_value(&*held) else {
        return;
    };
    walk(&mut v, read);
    if let Ok(settled) = serde_json::from_value(v) {
        *held = settled;
    }
}

fn settle_letters(held: &mut Vec<TextAnimator>, read: &dyn Fn(&Property) -> Property) {
    let from = held.clone();
    settle(held, read);
    for (now, from) in held.iter_mut().zip(&from) {
        if from.has_box() && !now.has_box() {
            now.box_opacity = Property::fixed(f64::MIN_POSITIVE);
        }
        let rows = std::iter::once(&mut now.selector).chain(&mut now.selectors);
        for (now, from) in rows.zip(from.all_selectors()) {
            if from.kind == SelectorKind::Stagger {
                now.amount.clone_from(&from.amount);
            }
        }
    }
}

#[must_use]
pub fn keyed(layer: &Layer, read: &dyn Fn(&Property) -> Property) -> Option<Layer> {
    let art = match &layer.kind {
        LayerKind::Text { document: d } => expressed(&(&d.animators, &d.path_offset)),
        LayerKind::Shape { contents } => expressed(contents),
        _ => false,
    };
    let mut layer = art.then(|| layer.clone())?;
    match &mut layer.kind {
        LayerKind::Text { document } => {
            settle_letters(&mut document.animators, read);
            settle(&mut document.path_offset, read);
        }
        LayerKind::Shape { contents } => settle(contents, read),
        _ => {}
    }
    Some(layer)
}

const MOST_KEPT: usize = 8;
const MOST_LAYERS: usize = 5_000;

type Kept = (Weak<Document>, Composition);

thread_local! {
    static KEPT: RefCell<Vec<Kept>> = const { RefCell::new(Vec::new()) };
}

pub struct Settled<'a> {
    stored: &'a Composition,
    now: Option<Kept>,
}

impl std::ops::Deref for Settled<'_> {
    type Target = Composition;

    fn deref(&self) -> &Composition {
        self.now.as_ref().map_or(self.stored, |(_, now)| now)
    }
}

impl Drop for Settled<'_> {
    fn drop(&mut self) {
        let Some(now) = self
            .now
            .take()
            .filter(|(doc, now)| doc.strong_count() > 0 && now.layers.len() <= MOST_LAYERS)
        else {
            return;
        };
        KEPT.with_borrow_mut(|kept| {
            let held: usize = kept.iter().map(|(_, c)| c.layers.len()).sum();
            if kept.len() < MOST_KEPT && held + now.1.layers.len() <= MOST_LAYERS {
                kept.push(now);
            } else {
                kept.remove(0);
            }
        });
    }
}

#[must_use]
pub fn settled<'a>(doc: &Arc<Document>, comp: &'a Composition, t: f64) -> Settled<'a> {
    KEPT.with_borrow_mut(|kept| {
        kept.retain(|(of, _)| std::ptr::eq(of.as_ptr(), Arc::as_ptr(doc)));
    });
    let driven = driven_in(doc, comp.id);
    let Some(stored) = doc.comp(comp.id).filter(|_| !driven.is_empty()) else {
        return Settled {
            stored: comp,
            now: None,
        };
    };
    let clocks = GroupClocks::new(comp);
    let own = std::ptr::eq(stored, comp);
    let before = KEPT.with_borrow_mut(|kept| {
        let at = kept.iter().position(|(_, c)| own && c.id == comp.id)?;
        Some(kept.remove(at))
    });
    let (of, mut now) = before.unwrap_or_else(|| {
        let of = if own {
            Arc::downgrade(doc)
        } else {
            Weak::new()
        };
        (of, comp.clone())
    });
    for layer in now.layers.iter_mut().filter(|l| driven.contains(&l.id)) {
        let Some(from) = stored.layers.iter().find(|l| l.id == layer.id) else {
            continue;
        };
        let offset = layer.start_offset.0.to_f64();
        let at = |p: &Property, lt: f64| {
            let context = ExpressionContext {
                document: Arc::clone(doc),
                comp: Some(comp.id),
                layer: Some(from.id),
                comp_time: lt + offset,
                current_depth: 0,
                inputs: None,
            };
            p.value_at_with_context(lt, Arc::new(context))
        };
        let lt = clocks.local_time(layer, t);
        let read = |p: &Property| Property::fixed(at(p, lt));
        layer.masks.clone_from(&from.masks);
        settle(&mut layer.masks, &read);
        layer.paint.clone_from(&from.paint);
        settle(&mut layer.paint, &read);
        layer.puppet.clone_from(&from.puppet);
        if let Some(puppet) = &mut layer.puppet {
            let start = puppet.reference_time.to_f64();
            for pin in &mut puppet.pins {
                pin.rest
                    .get_or_insert_with(|| [at(&pin.x, start), at(&pin.y, start)]);
            }
            settle(puppet, &read);
        }
        if let (LayerKind::Text { document }, LayerKind::Text { document: from }) =
            (&mut layer.kind, &from.kind)
        {
            document.animators.clone_from(&from.animators);
            settle_letters(&mut document.animators, &read);
            document.number.clone_from(&from.number);
            settle(&mut document.number, &read);
            document.keys.clone_from(&from.keys);
            settle(&mut document.keys, &read);
            document.path_offset = from.path_offset.clone();
            settle(&mut document.path_offset, &read);
        }
    }
    Settled {
        stored: comp,
        now: Some((of, now)),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::anim::Animation;
    use crate::edits::{new_comp_ops, null_layer, CompSettings};
    use crate::mask::Mask;
    use crate::time::Rational;

    #[test]
    fn a_kept_copy_shows_the_moment_it_is_asked_for() {
        let mut doc = Document::new();
        let (id, ops) = new_comp_ops(&doc, CompSettings::default(), None);
        for op in &ops {
            crate::ops::apply(&mut doc, op).unwrap();
        }
        let comp = doc.comp_mut(id).unwrap();
        for _ in 0..3 {
            let mut layer = null_layer(comp);
            layer.masks.push(Mask::rectangle(0.0, 0.0, 10.0, 10.0));
            comp.layers.push(layer);
        }
        comp.layers[1].masks[0]
            .opacity
            .set_animation(Animation::Expression("time * 10.0".into()));
        let doc = Arc::new(doc);
        let comp = doc.comp(id).unwrap();
        let at = |t: f64| {
            let mut want = comp.clone();
            want.layers[1].masks[0].opacity = Property::fixed(t * 10.0);
            want
        };
        for t in [1.0, 2.0, 1.0] {
            assert_eq!(*settled(&doc, comp, t), at(t));
        }
        let (first, second) = (settled(&doc, comp, 3.0), settled(&doc, comp, 4.0));
        assert_eq!((&*first, &*second), (&at(3.0), &at(4.0)));
        drop((first, second));

        let mut seen = comp.clone();
        seen.layers.pop();
        let mut want = at(5.0);
        want.layers.pop();
        assert_eq!(*settled(&doc, &seen, 5.0), want);
        assert_eq!(*settled(&doc, comp, 6.0), at(6.0));
    }

    #[test]
    fn a_text_box_keeps_its_room_while_an_expression_hides_it() {
        let mut animator = TextAnimator::new("A");
        let hidden = Animation::Expression("0.0".into());
        animator.box_opacity.set_animation(hidden);
        let mut held = vec![animator];
        settle_letters(&mut held, &|_| Property::fixed(0.0));
        assert!(held[0].has_box());
        assert_eq!(held[0].box_opacity.value_at(0.0) as f32, 0.0);
    }

    #[test]
    fn a_stagger_reads_an_expression_on_amount_one_letter_after_another() {
        let mut doc = Document::new();
        let (id, ops) = new_comp_ops(&doc, CompSettings::default(), None);
        for op in &ops {
            crate::ops::apply(&mut doc, op).unwrap();
        }
        let comp = doc.comp_mut(id).unwrap();
        let mut animator = TextAnimator::new("A");
        animator.position_y = Property::fixed(100.0);
        animator.selector.kind = SelectorKind::Stagger;
        animator.selector.delay = Property::fixed(0.25);
        animator
            .selector
            .amount
            .set_animation(Animation::Expression("time * 10.0".into()));
        let words = serde_json::json!({
            "text": "abc",
            "size": 72.0,
            "fill": [1.0, 1.0, 1.0, 1.0],
            "animators": [animator],
        });
        let mut layer = null_layer(comp);
        layer.start_offset = crate::time::CompTime(Rational::new(1, 1).unwrap());
        layer.kind = LayerKind::Text {
            document: serde_json::from_value(words).unwrap(),
        };
        comp.layers.push(layer);
        let doc = Arc::new(doc);
        let comp = doc.comp(id).unwrap();
        let now = settled(&doc, comp, 2.0);
        let layer = &now.layers[0];
        let LayerKind::Text { document } = &layer.kind else {
            panic!("{:?}", layer.kind);
        };
        let letters = crate::text::ports::layer_glyph_xforms(
            &doc,
            &now,
            layer,
            document,
            "abc",
            (2.0, 2.0),
            &[],
        );
        let down: Vec<f32> = letters.iter().map(|x| x.position[1]).collect();
        for (got, want) in down.iter().zip([20.0, 17.5, 15.0]) {
            assert!((got - want).abs() < 1e-3, "{down:?}");
        }
        assert_eq!(down.len(), 3);
    }
}
