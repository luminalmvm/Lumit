//! Buses and sends of a nested comp, in the audio jobs walk. At the comp
//! being mixed they are the desk's ([`crate::mix::graph`]), unless the walk
//! is asked to fold them in.
//!
//! A Bus layer makes no sound of its own. What is routed to it arrives as
//! jobs carrying one more [`Carrier`] for each bus on the way to the master:
//! its Volume and Pan, and its rack. The bus stage that already sums a
//! Precomp layer's sound for its rack ([`crate::mix::stage::bus_runs`]) then
//! sums the bus too, so playback and export hear it the same way. A send is a
//! copy of the layer's jobs with its level as one more carrier inside the
//! bus's. Mute, solo and the order are the desk's own ([`crate::mix::order`]).

use crate::mix::bake::moves;
use crate::mix::jobs::{AudioChain, AudioJob, BusRetime, Carrier, ExpressionScope};
use crate::mix::order::{edges_on, order, Edges};
use lumit_core::anim::Property;
use lumit_core::model::{Composition, Document, Layer};
use lumit_core::routes::AudioSend;
use std::collections::HashMap;
use std::sync::Arc;
use uuid::Uuid;

const MOST_WAYS: usize = 256;

#[derive(Clone, Default)]
struct Way {
    carriers: Vec<Carrier>,
    row: Option<Uuid>,
    before_fader: bool,
}

/// The comp's buses. A bus passes sound for the whole comp, whatever its in
/// and out points. A bus with its audible switch off still routes, and
/// silences what goes into it.
pub(super) struct Routes {
    ways: HashMap<Uuid, Vec<Way>>,
}

impl Routes {
    pub(super) fn new(
        doc: &Arc<Document>,
        comp: &Composition,
        base_s: f64,
        named: Option<Uuid>,
        end: Option<Uuid>,
        sounds: &mut dyn FnMut(&Layer) -> bool,
    ) -> Self {
        let layers = &comp.layers;
        let bus = |id: Uuid, me: usize| {
            layers
                .iter()
                .position(|l| l.id == id && l.is_bus())
                .filter(|&b| b != me)
        };
        let mut edges: Vec<Edges> = Vec::with_capacity(layers.len());
        for (me, l) in layers.iter().enumerate() {
            let routes = &l.audio_routes;
            let named = named == Some(l.id);
            let last = end == Some(l.id);
            let solo = last || l.switches.solo && (l.audio_only || sounds(l));
            edges.push(Edges {
                out: routes.output.filter(|_| !last).and_then(|id| bus(id, me)),
                sends: (routes.sends.iter().filter(|_| !last))
                    .filter_map(|s| bus(s.bus, me))
                    .collect(),
                quiet: routes
                    .sends
                    .iter()
                    .filter(|s| s.muted)
                    .filter_map(|s| bus(s.bus, me))
                    .collect(),
                sidechains: routes
                    .sidechains
                    .iter()
                    .filter_map(|s| {
                        layers
                            .iter()
                            .position(|l| l.id == s.source)
                            .filter(|&i| i != me)
                    })
                    .collect(),
                key: None,
                marked: solo || l.switches.solo_safe || named,
                solo,
                muted: !l.switches.audible && !named,
                rank: (l.is_bus(), me),
            });
        }
        let order = order(&mut edges);
        let mut at = vec![0usize; layers.len()];
        for (i, &l) in order.iter().enumerate() {
            at[l] = i;
        }
        let ordered: Vec<Edges> = order
            .iter()
            .map(|&l| {
                let e = &edges[l];
                Edges {
                    out: e.out.map(|o| at[o]),
                    sends: e.sends.iter().map(|&w| at[w]).collect(),
                    quiet: e.quiet.iter().map(|&w| at[w]).collect(),
                    sidechains: e.sidechains.iter().map(|&w| at[w]).collect(),
                    ..e.clone()
                }
            })
            .collect();
        let on = edges_on(&ordered);

        let mut ways: HashMap<Uuid, Vec<Way>> = HashMap::new();
        for (i, &l) in order.iter().enumerate().rev() {
            let layer = &layers[l];
            let beyond = |to: usize| {
                ways.get(&layers[to].id)
                    .map(Vec::as_slice)
                    .unwrap_or_default()
            };
            let mut out: Vec<Way> = Vec::new();
            if on[i].0 {
                match edges[l].out {
                    Some(to) => out.extend_from_slice(beyond(to)),
                    None if end.is_none_or(|id| id == layer.id) => out.push(Way::default()),
                    None => {}
                }
            }
            for (k, &to) in edges[l].sends.iter().enumerate() {
                let send = layer
                    .audio_routes
                    .sends
                    .iter()
                    .find(|s| s.bus == layers[to].id);
                let Some(send) = send.filter(|_| on[i].1.get(k).copied().unwrap_or(false)) else {
                    continue;
                };
                for way in beyond(to) {
                    let mut way = way.clone();
                    way.carriers.push(level_of(doc, comp, layer, send, base_s));
                    way.before_fader = send.pre;
                    way.row = way.row.or(Some(layers[to].id));
                    out.push(way);
                }
            }
            out.truncate(MOST_WAYS);
            if layer.is_bus() {
                through(doc, comp, layer, base_s, &mut out);
            }
            ways.insert(layer.id, out);
        }
        Self { ways }
    }

    pub(super) fn silences(&self, layer: &Layer) -> bool {
        self.ways.get(&layer.id).is_none_or(Vec::is_empty)
    }

    /// Route the jobs `layer` has just added (`jobs[from..]`) to its buses.
    ///
    /// `depth` is how many carriers the comp's own jobs arrive with:
    /// everything a layer adds goes in there, ahead of the layer's own Precomp
    /// carrier, which is the one at `own`. `top` is the comp being mixed, where a send meters on the
    /// bus's own row, and so does a bus's rack, which sums what it is given
    /// into one run.
    pub(super) fn route(
        &self,
        layer: &Layer,
        depth: usize,
        own: usize,
        top: bool,
        from: usize,
        jobs: &mut Vec<AudioJob>,
    ) {
        if layer.is_bus() || from >= jobs.len() {
            return;
        }
        let dry: Vec<AudioJob> = jobs.drain(from..).collect();
        let ways = self.ways.get(&layer.id).into_iter().flatten();
        for (nth, way) in ways.enumerate() {
            let mut renewed = Renewed::default();
            for job in &dry {
                let mut job = if nth == 0 {
                    job.clone()
                } else {
                    renewed.job(job, depth)
                };
                if way.before_fader {
                    before_fader(&mut job, own);
                }
                job.carriers
                    .splice(depth..depth, way.carriers.iter().cloned());
                if let Some(row) = way.row.filter(|_| top) {
                    job.layer = row;
                }
                jobs.push(job);
            }
        }
    }
}

fn through(doc: &Arc<Document>, comp: &Composition, bus: &Layer, base_s: f64, ways: &mut [Way]) {
    let offset_s = bus.start_offset.0.to_f64() + base_s;
    let carrier = Carrier {
        driven: super::sound::driven_volume_of(doc, comp, bus, offset_s, base_s),
        volume: bus.volume_db.clone(),
        pan: bus.pan.clone(),
        offset_s,
        fade: None,
        chain: super::sound::bus_chain_of(doc, comp, bus, offset_s, base_s),
        retime: None,
        scope: ExpressionScope::of(doc, comp.id, bus.id, base_s),
    };
    for (nth, way) in ways.iter_mut().enumerate() {
        let mut carrier = carrier.clone();
        if nth > 0 {
            Renewed::default().carrier(&mut carrier);
        }
        if std::mem::take(&mut way.before_fader) {
            carrier.volume = Property::zero();
            carrier.pan = Property::zero();
            carrier.driven = None;
        }
        way.row = way.row.or(carrier.chain.is_some().then_some(bus.id));
        way.carriers.push(carrier);
    }
}

fn level_of(
    doc: &Arc<Document>,
    comp: &Composition,
    layer: &Layer,
    send: &AudioSend,
    base_s: f64,
) -> Carrier {
    Carrier {
        volume: send.level_db.clone(),
        pan: Property::zero(),
        // Keyed in layer time, as the layer's own Volume is.
        offset_s: layer.start_offset.0.to_f64() + base_s,
        fade: None,
        driven: None,
        chain: None,
        retime: None,
        // The send's level is the sending layer's row, so an expression on it
        // reads that layer.
        scope: ExpressionScope::of(doc, comp.id, layer.id, base_s),
    }
}

/// Copies of racks and retimes, one for each it is shown. The bus stage takes
/// carriers holding the same rack for one bus, so a send that shared them with
/// the layer's own sound would be summed in with it.
#[derive(Default)]
struct Renewed {
    chains: Vec<(Arc<AudioChain>, Arc<AudioChain>)>,
    retimes: Vec<(Arc<BusRetime>, Arc<BusRetime>)>,
}

impl Renewed {
    fn job(&mut self, job: &AudioJob, depth: usize) -> AudioJob {
        let mut job = job.clone();
        for c in job.carriers.iter_mut().skip(depth) {
            self.carrier(c);
        }
        job
    }

    fn carrier(&mut self, c: &mut Carrier) {
        if let Some(chain) = &mut c.chain {
            *chain = copy_of(&mut self.chains, chain, |chain| AudioChain {
                doc: Arc::clone(&chain.doc),
                comp: chain.comp,
                layer: chain.layer,
                effects: chain.effects.clone(),
                graph: chain.graph.clone(),
                offset_s: chain.offset_s,
                base_s: chain.base_s,
                clock_s: chain.clock_s,
                jobs: Default::default(),
            });
        }
        if let Some(retime) = &mut c.retime {
            *retime = copy_of(&mut self.retimes, retime, BusRetime::clone);
        }
    }
}

fn copy_of<T>(made: &mut Vec<(Arc<T>, Arc<T>)>, of: &Arc<T>, copy: impl Fn(&T) -> T) -> Arc<T> {
    if let Some((_, held)) = made.iter().find(|(was, _)| Arc::ptr_eq(was, of)) {
        return Arc::clone(held);
    }
    let new = Arc::new(copy(of));
    made.push((Arc::clone(of), Arc::clone(&new)));
    new
}

/// Give the jobs `layer` has just added inside a nested comp the strip the
/// desk builds for a layer of the comp being mixed: its Gain first, then its
/// rack over the whole row, then its Volume and Pan on the layer's own clock.
pub(super) fn strip(
    doc: &Arc<Document>,
    comp: &Composition,
    layer: &Layer,
    base_s: f64,
    own: usize,
    jobs: &mut [AudioJob],
) {
    let gain = layer.audio_gain_db;
    let offset_s = layer.start_offset.0.to_f64() + base_s;
    let carrier = |volume: Property, pan: Property, chain| Carrier {
        volume,
        pan,
        offset_s,
        fade: None,
        driven: None,
        chain,
        retime: None,
        scope: ExpressionScope::of(doc, comp.id, layer.id, base_s),
    };
    let stacked = layer.switches.fx && !layer.effects.is_empty();
    let mut made: Option<Option<Arc<AudioChain>>> = None;
    let mut rack = || {
        made.get_or_insert_with(|| super::sound::audio_chain_of(doc, comp, layer, offset_s, base_s))
            .clone()
    };
    let row = matches!(layer.kind, lumit_core::model::LayerKind::Sequence { .. });
    for job in jobs {
        if let Some(clip) = job.carriers.get_mut(own) {
            if row && clip.chain.take().is_some() {
                let whole = Carrier {
                    driven: clip.driven.take(),
                    ..carrier(
                        std::mem::replace(&mut clip.volume, Property::fixed(gain)),
                        std::mem::replace(&mut clip.pan, Property::zero()),
                        rack(),
                    )
                };
                job.carriers.insert(own, whole);
            } else if gain != 0.0 {
                let level = carrier(Property::fixed(gain), Property::zero(), None);
                job.carriers.insert(own + 1, level);
            }
            continue;
        }
        let keyed = stacked || moves(&job.volume) || moves(&job.pan);
        if job.driven.is_none() && gain == 0.0 && !(job.clip.is_some() && keyed) {
            continue;
        }
        job.carriers.push(Carrier {
            driven: job.driven.take(),
            ..carrier(
                std::mem::replace(&mut job.volume, Property::fixed(gain)),
                std::mem::replace(&mut job.pan, Property::zero()),
                job.chain.take().and_then(|_| rack()),
            )
        });
    }
}

/// Take the layer's Volume, Pan and duck out of a send. They sit on the job
/// itself, or on the layer's own carrier where the sound comes through a
/// nested comp. A clip's fades and level stay: they are the clip's.
fn before_fader(job: &mut AudioJob, own: usize) {
    match job.carriers.get_mut(own) {
        Some(own) => {
            own.volume = Property::zero();
            own.pan = Property::zero();
            own.driven = None;
        }
        None => {
            job.volume = Property::zero();
            job.pan = Property::zero();
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::super::tests::{push_comp, push_footage_item, push_layer, seed_has_audio};
    use super::super::AudioJobsBuilder;
    use crate::mix::graph::build_graph;
    use crate::mix::live::RackBakes;
    use lumit_core::anim::{Animation, Keyframe, Property, SideInterp};
    use lumit_core::model::{Document, LayerKind};
    use lumit_core::routes::{AudioRoutes, AudioSend};
    use lumit_core::time::Rational;
    use std::sync::atomic::AtomicBool;
    use std::sync::Arc;
    use uuid::Uuid;

    fn desk(layers: usize, buses: usize) -> (Document, Uuid, Vec<Uuid>) {
        let mut doc = Document::new();
        let song = push_footage_item(&mut doc, "song.wav");
        seed_has_audio(&doc, song);
        let comp = push_comp(&mut doc, "mix", 32, 32);
        for _ in 0..layers {
            push_layer(&mut doc, comp, LayerKind::Footage { item: song });
        }
        for _ in 0..buses {
            push_layer(&mut doc, comp, LayerKind::Null);
        }
        let Some(c) = doc.comp_mut(comp) else {
            unreachable!()
        };
        for l in &mut c.layers[layers..] {
            l.audio_only = true;
        }
        let ids = c.layers.iter().map(|l| l.id).collect();
        (doc, comp, ids)
    }

    fn heard(doc: &Document, comp: Uuid) -> f32 {
        heard_at(doc, comp, 24_000)
    }

    fn heard_at(doc: &Document, comp: Uuid, frame: usize) -> f32 {
        let doc = Arc::new(doc.clone());
        let c = doc.comp(comp).unwrap().clone();
        let jobs = AudioJobsBuilder::new().audio_jobs(&doc, &c);
        let level = lumit_audio::stream::Source::whole(Arc::new(lumit_media::audio::AudioBuffer {
            rate: 48_000,
            samples: vec![0.1; 96_000],
        }));
        let (plan, _) = build_graph(
            &doc,
            &c,
            jobs,
            &|_| Some(Arc::clone(&level)),
            48_000,
            5.0,
            &mut RackBakes::default(),
            None,
            true,
            &AtomicBool::new(false),
            None,
        )
        .unwrap();
        assert!(plan.prepare(frame, frame + 1, true, &AtomicBool::new(false)));
        plan.frame_at(frame).0
    }

    fn db(db: f64) -> f32 {
        lumit_audio::mix::db_to_gain(db)
    }

    fn keyed(keys: &[(i64, f64)]) -> Property {
        let key = |&(quarters, value): &(i64, f64)| Keyframe {
            time: Rational::new(quarters, 4).unwrap(),
            value,
            interp_in: SideInterp::Linear,
            interp_out: SideInterp::Linear,
        };
        Property {
            animation: Animation::Keyframed(keys.iter().map(key).collect()),
            ..Property::zero()
        }
    }

    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-5
    }

    fn wired(db: f64) -> lumit_core::graph::LayerGraph {
        use lumit_core::graph::{Edge, InputRef, LayerGraph, NodeRef, OutputRef, OUT_VOLUME_PORT};
        let mut remap = lumit_core::fx::builtins::instantiate("remap").unwrap();
        for p in &mut remap.params {
            if p.id == "out_low" || p.id == "out_high" {
                p.value = lumit_core::model::EffectValue::Float(Property::fixed(db));
            }
        }
        LayerGraph {
            edges: vec![Edge {
                from: OutputRef::Driver {
                    node: remap.id,
                    port: "value".into(),
                },
                to: InputRef::Param {
                    node: NodeRef::Out,
                    port: OUT_VOLUME_PORT.id.to_owned(),
                },
            }],
            nodes: vec![remap],
            ..LayerGraph::default()
        }
    }

    #[test]
    fn a_wired_volume_drives_a_bus_and_a_layer_that_plays_a_comp() {
        let (mut doc, comp, ids) = desk(1, 1);
        doc.comp_mut(comp).unwrap().layers[0].audio_routes.output = Some(ids[1]);
        let outer = push_comp(&mut doc, "outer", 32, 32);
        push_layer(&mut doc, outer, LayerKind::Precomp { comp });
        let clips = vec![lumit_core::sequence::Clip::new(
            lumit_core::sequence::ClipSource::Comp(comp),
            Rational::new(0, 1).unwrap(),
            Rational::new(3, 1).unwrap(),
            Rational::new(0, 1).unwrap(),
            Rational::new(3, 1).unwrap(),
        )];
        let cut = push_comp(&mut doc, "cut", 32, 32);
        push_layer(
            &mut doc,
            cut,
            LayerKind::Sequence {
                clips: clips.into(),
            },
        );
        let last = push_comp(&mut doc, "last", 32, 32);
        push_layer(&mut doc, last, LayerKind::Precomp { comp: outer });

        let mut want = 0.1;
        for (what, on, at) in [("the bus", comp, 1), ("the Precomp layer", outer, 0)] {
            doc.comp_mut(on).unwrap().layers[at].graph = wired(-6.0);
            want *= db(-6.0);
            for (place, seen) in [("alone", on), ("nested", last)] {
                let got = heard(&doc, seen);
                assert!(near(got, want), "{what}, {place}: {got} for {want}");
            }
        }
        doc.comp_mut(cut).unwrap().layers[0].graph = wired(-6.0);
        let got = heard(&doc, cut);
        assert!(near(got, want), "a composition clip: {got} for {want}");
    }

    #[test]
    fn effects_over_a_row_of_compositions_hear_the_clips_summed_and_faded() {
        use lumit_core::sequence::{Clip, ClipSource};
        let (mut doc, comp, _) = desk(1, 0);
        let LayerKind::Footage { item } = doc.comp(comp).unwrap().layers[0].kind else {
            unreachable!()
        };
        let mut clipped = lumit_core::fx::builtins::instantiate("audio_distortion").unwrap();
        for p in &mut clipped.params {
            if p.id == "drive" {
                p.value = lumit_core::model::EffectValue::Float(Property::fixed(24.0));
            }
        }
        let mut nested = |source: ClipSource| {
            let clip = |from: i64, to: i64, gain: f64| {
                let at = |n: i64| Rational::new(n, 4).unwrap();
                let mut clip = Clip::new(source, at(0), at(to - from), at(from), at(to - from));
                clip.gain_db = Property::fixed(gain);
                clip
            };
            let clips = vec![clip(0, 3, 12.0), clip(1, 6, 0.0)];
            let row = push_comp(&mut doc, "row", 32, 32);
            push_layer(
                &mut doc,
                row,
                LayerKind::Sequence {
                    clips: clips.into(),
                },
            );
            doc.comp_mut(row).unwrap().layers[0].effects = vec![clipped.clone()];
            let outer = push_comp(&mut doc, "outer", 32, 32);
            push_layer(&mut doc, outer, LayerKind::Precomp { comp: row });
            [6_000, 24_000, 60_000].map(|frame| heard_at(&doc, outer, frame))
        };
        let (file, comps) = (
            nested(ClipSource::Footage(item)),
            nested(ClipSource::Comp(comp)),
        );
        assert!(
            file.iter().zip(&comps).all(|(a, b)| near(*a, *b)),
            "{file:?} from the file, {comps:?} from compositions"
        );
    }

    #[test]
    fn a_late_echo_reaches_a_bus_that_hears_its_whole_input() {
        let (mut doc, comp, ids) = desk(1, 1);
        let effect = |name: &str, over: &[(&str, f64)]| {
            let mut made = lumit_core::fx::builtins::instantiate(name).unwrap();
            for p in &mut made.params {
                if let Some((_, v)) = over.iter().find(|(id, _)| *id == p.id) {
                    p.value = lumit_core::model::EffectValue::Float(Property::fixed(*v));
                }
            }
            made
        };
        let layers = &mut doc.comp_mut(comp).unwrap().layers;
        layers[0].out_point.0 = Rational::new(1, 2).unwrap();
        layers[0].audio_routes.output = Some(ids[1]);
        layers[0].effects = vec![effect("audio_delay", &[("time", 1_800.0), ("wet", 50.0)])];
        layers[1].effects = vec![effect("audio_dehum", &[("reduction", 0.0)])];
        let first = heard_at(&doc, comp, 12_000).abs();
        let echo = heard_at(&doc, comp, 98_400).abs();
        assert!(first > 0.02, "the sound: {first}");
        assert!(echo > 0.02, "its echo at 2.05 s: {echo}");
    }

    #[test]
    fn a_layer_in_a_retimed_group_is_heard_at_its_volume_once() {
        let (mut doc, comp, ids) = desk(1, 0);
        let c = doc.comp_mut(comp).unwrap();
        c.groups.push(lumit_core::group::LayerGroup {
            id: Uuid::now_v7(),
            name: "Slow".into(),
            label: 0,
            position: None,
            pass_through: false,
            retime: Some(keyed(&[(0, 0.0), (8, 1.0)])),
            members: vec![ids[0]],
            effects: Vec::new(),
        });
        let outer = push_comp(&mut doc, "outer", 32, 32);
        push_layer(&mut doc, outer, LayerKind::Precomp { comp });
        let mut check = |what: &str, change: &dyn Fn(&mut lumit_core::model::Layer), want: f32| {
            change(&mut doc.comp_mut(comp).unwrap().layers[0]);
            for (place, seen) in [("alone", comp), ("nested", outer)] {
                let got = heard(&doc, seen);
                assert!(
                    (got - want).abs() < 1e-3,
                    "{what}, {place}: {got} for {want}"
                );
            }
        };
        check(
            "a Volume",
            &|l| l.volume_db = Property::fixed(-6.0),
            0.1 * db(-6.0),
        );
        check("a Gain", &|l| l.audio_gain_db = -6.0, 0.1 * db(-12.0));
        check(
            "a keyed Volume",
            &|l| {
                l.audio_gain_db = 0.0;
                l.volume_db = keyed(&[(0, -12.0), (4, 0.0)]);
            },
            0.1 * db(-9.0),
        );
        check("a wired Volume", &|l| l.graph = wired(-6.0), 0.1 * db(-6.0));
    }

    #[test]
    fn the_last_layer_of_a_large_mix_still_obeys_its_bus() -> Result<(), &'static str> {
        let (mut doc, comp, ids) = desk(256, 1);
        let edit = |doc: &mut Document, audible| {
            let Some(lumit_core::model::ProjectItem::Composition(c)) = doc.item_mut(comp) else {
                return Err("missing mix");
            };
            let c = std::sync::Arc::make_mut(c);
            for layer in &mut c.layers[..255] {
                layer.switches.audible = false;
            }
            c.layers[255].audio_routes.output = Some(ids[256]);
            c.layers[256].switches.audible = audible;
            c.layers[256].volume_db = Property::fixed(-12.0);
            Ok(())
        };
        edit(&mut doc, false)?;
        let level = heard(&doc, comp);
        assert!(near(level, 0.0), "muted bus leaked {level}");
        edit(&mut doc, true)?;
        assert!(near(heard(&doc, comp), 0.1 * db(-12.0)));
        Ok(())
    }

    #[test]
    fn output_and_sends_reach_the_master_through_the_bus() {
        let (mut doc, comp, ids) = desk(2, 1);
        let Some(c) = doc.comp_mut(comp) else {
            unreachable!()
        };
        let bus = ids[2];
        c.layers[2].volume_db = Property::fixed(-6.0);
        c.layers[0].audio_routes.output = Some(bus);
        c.layers[1].volume_db = Property::fixed(-20.0);
        c.layers[1].audio_routes = AudioRoutes {
            output: None,
            sends: vec![AudioSend {
                bus,
                level_db: Property::fixed(-6.0),
                pre: true,
                muted: false,
            }],
            ..Default::default()
        };
        let want = 0.1 * (db(-6.0) + db(-20.0) + db(-12.0));
        let got = heard(&doc, comp);
        assert!(near(got, want), "{got} for {want}");

        let Some(c) = doc.comp_mut(comp) else {
            unreachable!()
        };
        c.layers[1].audio_routes.sends[0].muted = true;
        let got = heard(&doc, comp);
        let want = 0.1 * (db(-6.0) + db(-20.0));
        assert!(near(got, want), "a muted send: {got} for {want}");
        let Some(c) = doc.comp_mut(comp) else {
            unreachable!()
        };
        c.layers[1].audio_routes.sends[0].muted = false;

        let Some(c) = doc.comp_mut(comp) else {
            unreachable!()
        };
        c.layers[2].switches.audible = false;
        let got = heard(&doc, comp);
        assert!(
            near(got, 0.1 * db(-20.0)),
            "only the dry sound is left: {got}"
        );
    }

    #[test]
    fn a_bus_feeds_a_bus_and_a_solo_keeps_its_buses() {
        let (mut doc, comp, ids) = desk(3, 3);
        let (x, z, y) = (ids[3], ids[4], ids[5]);
        let Some(c) = doc.comp_mut(comp) else {
            unreachable!()
        };
        c.layers[0].volume_db = Property::fixed(-6.0);
        c.layers[0].audio_routes.output = Some(x);
        c.layers[3].volume_db = Property::fixed(-6.0);
        c.layers[3].audio_routes.output = Some(z);
        c.layers[4].volume_db = Property::fixed(-6.0);
        c.layers[2].audio_routes.sends = vec![AudioSend {
            bus: y,
            level_db: Property::fixed(-12.0),
            pre: false,
            muted: false,
        }];
        let got = heard(&doc, comp);
        let want = 0.1 * (db(-18.0) + 1.0 + 1.0 + db(-12.0));
        assert!(near(got, want), "everything: {got} for {want}");

        let Some(c) = doc.comp_mut(comp) else {
            unreachable!()
        };
        c.layers[0].switches.solo = true;
        c.layers[2].switches.solo = true;
        let got = heard(&doc, comp);
        let want = 0.1 * (db(-18.0) + 1.0 + db(-12.0));
        assert!(
            near(got, want),
            "the soloed two and their buses: {got} for {want}"
        );

        let Some(c) = doc.comp_mut(comp) else {
            unreachable!()
        };
        c.layers[2].switches.solo = false;
        c.layers[5].switches.solo_safe = true;
        let got = heard(&doc, comp);
        let want = 0.1 * db(-18.0);
        assert!(
            near(got, want),
            "nothing sent into the safe bus: {got} for {want}"
        );
    }

    #[test]
    fn a_nested_comp_sounds_as_it_does_on_its_own() {
        let (mut doc, comp, ids) = desk(3, 3);
        let (x, z, y) = (ids[3], ids[4], ids[5]);
        let outer = push_comp(&mut doc, "outer", 32, 32);
        push_layer(&mut doc, outer, LayerKind::Precomp { comp });
        let send = |bus, db| AudioSend {
            bus,
            level_db: Property::fixed(db),
            pre: false,
            muted: false,
        };
        let mut same = |what: &str, change: &dyn Fn(&mut [lumit_core::model::Layer])| {
            change(&mut doc.comp_mut(comp).unwrap().layers);
            let (alone, nested) = (heard(&doc, comp), heard(&doc, outer));
            assert!(
                near(alone, nested),
                "{what}: {alone} alone, {nested} nested"
            );
        };
        same("a layer's Gain", &|l| l[0].audio_gain_db = -6.0);
        same("a bus into a bus", &|l| {
            l[0].audio_routes.output = Some(x);
            l[3].audio_routes.output = Some(z);
            l[4].volume_db = Property::fixed(-9.0);
        });
        same("a bus sent to a bus", &|l| {
            l[1].audio_routes.output = Some(x);
            l[3].audio_routes.sends = vec![send(y, -12.0)];
            l[5].volume_db = Property::fixed(-3.0);
        });
        same("solo safe", &|l| {
            l[0].switches.solo = true;
            l[2].switches.solo_safe = true;
        });
        same("a soloed bus and what goes round it", &|l| {
            l[0].switches.solo = false;
            l[2].switches.solo_safe = false;
            l[2].audio_routes.sends = vec![send(z, -6.0)];
            l[4].switches.solo = true;
        });
        same("a Sequence layer's keyed Volume", &|l| {
            l[4].switches.solo = false;
            let LayerKind::Footage { item } = l[0].kind else {
                unreachable!()
            };
            let at = |n: i64| Rational::new(n, 4).unwrap();
            l[0].kind = LayerKind::Sequence {
                clips: vec![lumit_core::sequence::Clip::new(
                    lumit_core::sequence::ClipSource::Footage(item),
                    at(0),
                    at(3),
                    at(1),
                    at(3),
                )]
                .into(),
            };
            l[0].volume_db = keyed(&[(0, -40.0), (4, 0.0)]);
        });
        same("a muted bus at the end", &|l| {
            l[4].switches.solo = false;
            l[4].switches.audible = false;
        });
    }
}
