use std::collections::VecDeque;
use std::sync::{Arc, Mutex, Weak};

use uuid::Uuid;

use super::sources::{on_own_clock, wearing};
use crate::fx::effects::{cloud, smoke};
use crate::group::retime::GroupClocks;
use crate::model::{Composition, Document, EffectInstance, Layer, LayerKind};
use crate::sequence::Clip;

type Picks = Vec<(Uuid, Uuid)>;

struct Kept {
    from: Weak<Document>,
    comp: Uuid,
    picks: Picks,
    doc: Arc<Document>,
}

const KEPT: usize = 8;

static MADE: Mutex<VecDeque<Kept>> = Mutex::new(VecDeque::new());

fn walks(e: &EffectInstance) -> bool {
    e.enabled && e.effect.match_name == "particulate" || smoke::is_smoke(e) || cloud::is_cloud(e)
}

fn clips(layer: &Layer) -> &[Clip] {
    match &layer.kind {
        LayerKind::Sequence { clips } if !layer.audio_only && layer.switches.fx => clips,
        _ => &[],
    }
}

fn walking(layer: &Layer) -> impl Iterator<Item = &Clip> {
    let live = |c: &&Clip| c.fx && c.effects.iter().any(walks);
    clips(layer).iter().filter(live)
}

#[must_use]
pub fn holds_gas(layer: &Layer) -> bool {
    let gas = |e: &EffectInstance| smoke::is_smoke(e) || cloud::is_cloud(e);
    layer.switches.three_d && walking(layer).any(|c| c.effects.iter().any(gas))
}

fn playing(layer: &Layer, lt: f64) -> Option<&Clip> {
    let on = |c: &&Clip| (c.place_start.to_f64()..c.place_end().to_f64()).contains(&lt);
    walking(layer).filter(on).last()
}

fn picks(comp: &Composition, chosen: impl Fn(&Layer) -> Option<Uuid>) -> Picks {
    let only = |l| {
        let mut all = walking(l);
        all.next().filter(|_| all.next().is_none()).map(|c| c.id)
    };
    let picked = |l| Some((l, chosen(l).or_else(|| only(l))?));
    let all = comp.layers.iter().filter_map(picked);
    all.map(|(l, clip)| (l.id, clip)).collect()
}

fn dress(comp: &mut Composition, picks: &Picks) {
    for (id, clip) in picks {
        let Some(layer) = comp.layers.iter_mut().find(|l| l.id == *id) else {
            continue;
        };
        let worn = clips(layer).iter().find(|c| c.id == *clip);
        if let Some(own) = worn.and_then(|c| on_own_clock(layer, c)) {
            *layer = own;
        }
    }
}

fn made(doc: &Arc<Document>, comp: Uuid, picks: Picks) -> Option<Arc<Document>> {
    let mut kept = MADE.lock().ok()?;
    kept.retain(|k| k.from.strong_count() > 0);
    let same = |k: &Kept| {
        k.comp == comp && k.picks == picks && std::ptr::eq(k.from.as_ptr(), Arc::as_ptr(doc))
    };
    if let Some(at) = kept.iter().position(same) {
        let known = kept.remove(at)?;
        let out = Arc::clone(&known.doc);
        kept.push_front(known);
        return Some(out);
    }
    let mut out = Document::clone(doc);
    dress(out.comp_mut(comp)?, &picks);
    let out = Arc::new(out);
    kept.push_front(Kept {
        from: Arc::downgrade(doc),
        comp,
        picks,
        doc: Arc::clone(&out),
    });
    kept.truncate(KEPT);
    Some(out)
}

#[must_use]
pub fn around(doc: &Arc<Document>, comp: Uuid, effect: Uuid) -> Arc<Document> {
    let find = |c: &Composition| {
        c.layers
            .iter()
            .any(|l| wearing(l, effect).is_some())
            .then(|| {
                let own = |l: &Layer| wearing(l, effect).map(|c| c.id);
                picks(c, own)
            })
    };
    let picked = doc.comp(comp).and_then(find);
    picked
        .and_then(|picks| made(doc, comp, picks))
        .unwrap_or_else(|| Arc::clone(doc))
}

#[must_use]
pub fn under(doc: &Arc<Document>, comp: Uuid, layer: Uuid, own: f64) -> Arc<Document> {
    let find = |c: &Composition| {
        let l = c.layers.iter().find(|l| l.id == layer)?;
        let lt = crate::time::layer_time(own, l.start_offset.0);
        let mut worn = playing(l, lt)?.effects.iter();
        worn.find(|e| walks(e)).map(|e| e.id)
    };
    let effect = doc.comp(comp).and_then(find);
    effect.map_or_else(|| Arc::clone(doc), |id| around(doc, comp, id))
}

#[must_use]
pub fn at(doc: &Arc<Document>, comp: &Composition, t: f64) -> Option<(Arc<Document>, Composition)> {
    comp.layers
        .iter()
        .any(|l| walking(l).next().is_some())
        .then_some(())?;
    let clocks = GroupClocks::new(comp);
    let picks = picks(comp, |l| playing(l, clocks.local_time(l, t)).map(|c| c.id));
    if picks.is_empty() {
        return None;
    }
    let mut seen = comp.clone();
    dress(&mut seen, &picks);
    Some((made(doc, comp.id, picks)?, seen))
}
