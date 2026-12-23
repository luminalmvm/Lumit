use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::HashMap;
use std::io;
use std::sync::{Arc, Weak};

use serde::{de::DeserializeOwned, Serialize};
use serde_json::Value;
use uuid::Uuid;

use super::ExpressionContext;
use crate::anim::Property;
use crate::group::retime::GroupClocks;
use crate::model::{Composition, Document, Layer, LayerKind};

type Found = (Weak<Document>, HashMap<Uuid, Arc<[Uuid]>>);

struct Finder;

impl io::Write for Finder {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        match bytes {
            b"Expression" => Err(io::ErrorKind::Other.into()),
            _ => Ok(bytes.len()),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn expressed(value: &impl Serialize) -> bool {
    serde_json::to_writer(Finder, value).is_err()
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
            settle(&mut document.animators, read);
            settle(&mut document.path_offset, read);
        }
        LayerKind::Shape { contents } => settle(contents, read),
        _ => {}
    }
    Some(layer)
}

#[must_use]
pub fn settled<'a>(doc: &Arc<Document>, comp: &'a Composition, t: f64) -> Cow<'a, Composition> {
    let driven = driven_in(doc, comp.id);
    let Some(stored) = doc.comp(comp.id).filter(|_| !driven.is_empty()) else {
        return Cow::Borrowed(comp);
    };
    let clocks = GroupClocks::new(comp);
    let mut now = comp.clone();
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
            settle(&mut document.animators, &read);
            document.number.clone_from(&from.number);
            settle(&mut document.number, &read);
            document.keys.clone_from(&from.keys);
            settle(&mut document.keys, &read);
            document.path_offset = from.path_offset.clone();
            settle(&mut document.path_offset, &read);
        }
    }
    Cow::Owned(now)
}
