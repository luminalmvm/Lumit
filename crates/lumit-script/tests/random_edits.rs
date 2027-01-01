#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use lumit_core::model::{Composition, Document, Layer};
use lumit_core::ops::Op;
use lumit_core::store::{DocumentStore, Moved, RemoteTag};
use lumit_script::{dispatch, ExportStatus, FootageInfo, Host, ScriptError};
use serde_json::{json, Map, Value};
use uuid::Uuid;

struct Person(Arc<DocumentStore>);

fn no<T>() -> Result<T, ScriptError> {
    Err(ScriptError::Failed("not here".into()))
}

impl Host for Person {
    fn store(&self) -> &DocumentStore {
        &self.0
    }
    fn path(&self) -> Option<PathBuf> {
        None
    }
    fn save(&self, _: Option<&Path>) -> Result<PathBuf, ScriptError> {
        no()
    }
    fn render_frame(&self, _: Uuid, _: u64, _: f32, _: &Path) -> Result<(u32, u32), ScriptError> {
        no()
    }
    fn import_footage(&self, _: &[PathBuf]) -> Result<Vec<Uuid>, ScriptError> {
        no()
    }
    fn footage_layers(&self, _: &Composition, _: Uuid) -> Result<Vec<Layer>, ScriptError> {
        no()
    }
    fn layer_has_audio(&self, _: &Document, _: &Layer) -> bool {
        false
    }
    fn export_start(&self, _: Uuid, _: Option<&Path>) -> Result<u64, ScriptError> {
        no()
    }
    fn export_status(&self, _: u64) -> Result<ExportStatus, ScriptError> {
        no()
    }
    fn export_cancel(&self, _: u64) -> Result<(), ScriptError> {
        no()
    }
    fn footage_info(&self, _: Uuid) -> Option<FootageInfo> {
        None
    }
}

struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
    fn yes(&mut self) -> bool {
        self.below(2) == 0
    }
    fn one_in(&mut self, n: usize) -> bool {
        self.below(n) == 0
    }
    fn between(&mut self, a: f64, b: f64) -> f64 {
        a + (b - a) * self.below(10_000) as f64 / 10_000.0
    }
    fn of<'a, T>(&mut self, all: &'a [T]) -> Option<&'a T> {
        all.get(self.below(all.len()))
    }
    fn one(&mut self, all: &[&str]) -> String {
        (*self.of(all).unwrap()).to_owned()
    }
    fn any(&mut self, mut all: Vec<Value>) -> Value {
        let at = self.below(all.len());
        all.swap_remove(at)
    }
    fn time(&mut self) -> Value {
        json!({ "num": self.below(130) as i64 - 10, "den": 30 })
    }
    fn colour(&mut self) -> Value {
        let mut part = || self.between(0.0, 1.0);
        json!([part(), part(), part(), 1.0])
    }
    fn property(&mut self, a: f64, b: f64) -> Value {
        match self.below(5) {
            0 | 1 => json!({ "animation": { "Static": self.between(a, b) } }),
            2 => {
                let words = ["time * 10", "wiggle(2, 10)", "value", "1 / 0", "bogus("];
                json!({ "animation": { "Expression": self.one(&words) } })
            }
            _ => {
                let mut at = self.below(20);
                let mut keys = Vec::new();
                for _ in 0..=self.below(5) {
                    let bent = json!({ "Bezier": { "speed": self.between(-90.0, 90.0), "influence": 0.3 } });
                    let sides = vec![json!("Linear"), json!("Hold"), bent];
                    keys.push(json!({
                        "time": [at, 30], "value": self.between(a, b),
                        "interp_in": self.any(sides.clone()), "interp_out": self.any(sides),
                    }));
                    at += 1 + self.below(30);
                }
                json!({ "animation": { "Keyframed": keys } })
            }
        }
    }
    fn path(&mut self) -> Value {
        let mut point = |by: f64| json!([self.between(-by, by), self.between(-by, by)]);
        let corners: Vec<Value> = (0..4)
            .map(|_| json!({ "pos": point(300.0), "tan_in": point(50.0), "tan_out": point(50.0) }))
            .collect();
        json!({ "vertices": corners, "closed": self.yes() })
    }
}

const WORDS: [&str; 5] = ["Mg", "", "Two\nlines", "\u{1F600} \u{e9}", "  "];

struct Seen {
    items: Vec<Value>,
    comps: Vec<Value>,
    comp: Value,
    layers: Vec<Value>,
    layer: Value,
}

fn seen(random: &mut Random, doc: &Document) -> Option<Seen> {
    let doc = serde_json::to_value(doc).unwrap();
    let items: Vec<Value> = doc["items"].as_array()?.clone();
    let comps = items.iter().filter_map(|i| i.get("Composition"));
    let comps: Vec<Value> = comps.cloned().collect();
    let comp = random.of(&comps)?.clone();
    let layers = comp["layers"].as_array().cloned().unwrap_or_default();
    let layer = random.of(&layers).cloned().unwrap_or_default();
    Some(Seen {
        items,
        comps,
        comp,
        layers,
        layer,
    })
}

fn id_of(value: Option<&Value>) -> Value {
    let one = value.and_then(|v| match v.get("id") {
        Some(id) => Some(id.clone()),
        None => v.as_object()?.values().next()?.get("id").cloned(),
    });
    one.unwrap_or_default()
}

fn list(value: &Value) -> Vec<Value> {
    value.as_array().cloned().unwrap_or_default()
}

fn with(mut base: Value, more: Value) -> Value {
    if let (Some(base), Value::Object(more)) = (base.as_object_mut(), more) {
        base.extend(more);
    }
    base
}

fn next_edit(random: &mut Random, doc: &Document) -> Option<(&'static str, Value)> {
    let s = seen(random, doc)?;
    let comp = json!({ "comp": s.comp["id"] });
    if s.layer.is_null() || random.one_in(9) {
        return Some(new_thing(random, &s, comp));
    }
    let on = with(comp.clone(), json!({ "layer": s.layer["id"] }));
    let other = id_of(random.of(&s.layers));
    let groups = list(&s.comp["groups"]);
    let effects = list(&s.layer["effects"]);
    let clips = list(&s.layer["kind"]["Sequence"]["clips"]);
    let some = |random: &mut Random, of: &[Value]| -> Vec<Value> {
        let mut out: Vec<Value> = of.iter().map(|l| l["id"].clone()).collect();
        out.retain(|_| random.one_in(3));
        out
    };
    Some(match random.below(26) {
        0..=3 => {
            let to = vec![
                json!({ "name": format!("L{}", random.below(99)) }),
                json!({ "parent": other }),
                json!({ "parent": null }),
                json!({ "parent": other, "jump": true }),
                json!({ "in": random.time() }),
                json!({ "out": random.time() }),
                json!({ "start_offset": random.time() }),
                json!({ "three_d": random.yes() }),
                json!({ "index": random.below(s.layers.len()) }),
                json!({ "index": random.below(s.layers.len()) }),
                json!({ "curved_path": random.yes() }),
            ];
            ("layer.set", with(on, random.any(to)))
        }
        4 => {
            let names = [
                "visible",
                "audible",
                "solo",
                "shy",
                "guide",
                "motion_blur",
                "fx",
                "collapse",
                "locked",
            ];
            let switches = Map::from_iter([(random.one(&names), json!(random.yes()))]);
            ("layer.set", with(on, json!({ "switches": switches })))
        }
        5..=9 => {
            let names = [
                "position_x",
                "position_y",
                "position_z",
                "scale_x",
                "rotation",
                "opacity",
                "anchor_x",
            ];
            let moved = Map::from_iter([(random.one(&names), random.property(-200.0, 500.0))]);
            let mask = Uuid::now_v7();
            let to = vec![
                json!({ "transform": moved }),
                json!({ "transform": moved }),
                json!({ "transform": moved }),
                json!({ "masks": [{ "id": mask, "name": "M", "path": random.path(), "inverted": false, "opacity": 50.0 }] }),
                json!({ "masks": [] }),
                json!({ "retime": random.property(0.0, 4.0) }),
                json!({ "retime": null }),
                json!({ "volume_db": random.property(-40.0, 6.0) }),
                json!({ "label": random.below(16) }),
                json!({ "out_point": [1 + random.below(200), 30] }),
                json!({ "start_offset": [random.below(90) as i64 - 30, 30] }),
            ];
            ("layer.write", with(on, json!({ "fields": random.any(to) })))
        }
        10 if s.layer["kind"].get("Text").is_some() => {
            let to = vec![
                json!({ "text": random.one(&WORDS) }),
                json!({ "size": random.between(0.0, 300.0) }),
                json!({ "fill": random.colour() }),
                json!({ "expression": "\"a\" + time" }),
                json!({ "style": { "faux_bold": random.yes() } }),
            ];
            let fields = json!({ "kind": { "Text": { "document": random.any(to) } } });
            ("layer.write", with(on, json!({ "fields": fields })))
        }
        10 | 11 => {
            let name = random.one(&["rotation", "opacity", "retime", "rotation_x"]);
            let mut at = 0;
            let mut keys = Vec::new();
            for _ in 0..random.below(5) {
                at += 1 + random.below(30);
                keys.push(json!({ "time": at, "value": random.between(0.0, 4.0) }));
            }
            (
                "layer.keys",
                with(on, json!({ "property": name, "keys": keys })),
            )
        }
        12 => ("layer.delete", on),
        13 => {
            let to = vec![
                json!({ "blend": random.one(&["Normal", "Add", "Multiply", "Screen"]) }),
                json!({ "matte": other, "luma": random.yes() }),
                json!({ "matte": null }),
            ];
            ("layer.composite", with(on, random.any(to)))
        }
        14 | 15 => {
            let names = [
                "blur",
                "drop_shadow",
                "echo",
                "twirl",
                "fill",
                "particulate",
                "node_graph",
                "glow",
                "stroke",
                "motion_blur",
            ];
            let to = match random.of(&groups).filter(|_| random.one_in(4)) {
                Some(group) => with(comp, json!({ "group": group["id"] })),
                None => on,
            };
            (
                "effect.add",
                with(to, json!({ "effect": random.one(&names) })),
            )
        }
        16..=18 if !effects.is_empty() => {
            let effect = random.of(&effects)?;
            let on = with(on, json!({ "effect": effect["id"] }));
            if random.one_in(5) {
                return Some(("effect.remove", on));
            }
            if random.one_in(5) {
                let to = vec![
                    json!({ "enabled": random.yes() }),
                    json!({ "index": random.below(effects.len()) }),
                ];
                return Some(("effect.set", with(on, random.any(to))));
            }
            let param = random.of(effect["params"].as_array()?)?;
            let value = param["value"].as_object()?.keys().next()?.clone();
            let at = random.below(60);
            let to = match value.as_str() {
                "Float" if random.yes() => {
                    let keys =
                        json!([{ "time": at, "value": 1.0 }, { "time": at + 9, "value": 5.0 }]);
                    json!({ "keys": keys })
                }
                "Float" => json!({ "value": random.between(0.0, 50.0) }),
                "Bool" => json!({ "value": random.yes() }),
                "Colour" => json!({ "value": random.colour() }),
                "Choice" => json!({ "value": random.below(3) }),
                "Layer" => json!({ "value": other }),
                _ => json!({ "value": random.below(9) }),
            };
            (
                "effect.set",
                with(with(on, json!({ "param": param["id"] })), to),
            )
        }
        16..=19 if !clips.is_empty() => {
            let clip = random.of(&clips)?;
            let on = with(on, json!({ "clip": clip["id"] }));
            let frames = json!({ "num": 1 + random.below(60), "den": 30 });
            let to = vec![
                json!({ "at": frames }),
                json!({ "trim_start": frames }),
                json!({ "trim_end": frames }),
                json!({ "duration": frames }),
            ];
            match random.one_in(5) {
                true => ("clip.delete", on),
                false => ("clip.set", with(on, random.any(to))),
            }
        }
        16..=20 if s.layer["kind"].get("Sequence").is_some() => {
            let frames = json!({ "num": 1 + random.below(60), "den": 30 });
            let at = json!({ "num": random.below(100), "den": 30 });
            let item = id_of(random.of(&s.comps));
            (
                "clip.add",
                with(on, json!({ "item": item, "at": at, "duration": frames })),
            )
        }
        20 | 21 => {
            let layers = some(random, &s.layers);
            ("group.new", with(comp, json!({ "layers": layers })))
        }
        22 if !groups.is_empty() => {
            let group = json!({ "group": random.of(&groups)?["id"] });
            let to = vec![
                json!({ "name": "G" }),
                json!({ "pass_through": random.yes() }),
                json!({ "retime": random.property(0.0, 4.0) }),
                json!({ "retime": null }),
            ];
            match random.one_in(4) {
                true => ("group.delete", with(comp, group)),
                false => ("group.set", with(with(comp, group), random.any(to))),
            }
        }
        23 if s.comps.len() < 9 => {
            let mut layers = some(random, &s.layers);
            layers.push(s.layer["id"].clone());
            layers.dedup();
            ("comp.precompose", with(comp, json!({ "layers": layers })))
        }
        _ => {
            let count = random.below(4);
            let marks: Vec<Value> = (0..count)
                .map(|_| json!({ "time": random.time(), "label": random.one(&WORDS) }))
                .collect();
            let on = if random.yes() { on } else { comp };
            ("markers.set", with(on, json!({ "markers": marks })))
        }
    })
}

fn new_thing(random: &mut Random, s: &Seen, comp: Value) -> (&'static str, Value) {
    let item = json!({ "item": id_of(random.of(&s.items)) });
    match random.below(12) {
        0 if s.comps.len() < 9 => {
            let size = json!({ "width": 320, "height": 180, "frame_rate": 30, "duration": { "num": 4, "den": 1 } });
            (
                "comp.new",
                with(size, json!({ "node_graph": random.one_in(5) })),
            )
        }
        1 => {
            let to = vec![
                json!({ "name": "C" }),
                json!({ "width": 16 + random.below(600) }),
                json!({ "frame_rate": 24 + random.below(3) }),
                json!({ "duration": { "num": 1 + random.below(200), "den": 30 } }),
                json!({ "background": random.colour() }),
            ];
            ("comp.set", with(comp, random.any(to)))
        }
        2 => {
            let to = vec![
                json!({ "motion_blur": { "enabled": random.yes() } }),
                json!({ "work_area": [[random.below(20), 30], [40 + random.below(20), 30]] }),
                json!({ "work_area": null }),
                json!({ "master_volume_db": random.between(-20.0, 6.0) }),
            ];
            (
                "comp.write",
                with(comp, json!({ "fields": random.any(to) })),
            )
        }
        3 => ("folder.new", json!({ "name": "F" })),
        4 => (
            "item.set",
            with(item, json!({ "name": format!("I{}", random.below(99)) })),
        ),
        5 => {
            let folders = s.items.iter().filter(|i| i.get("Folder").is_some());
            let folders: Vec<&Value> = folders.collect();
            let into = id_of(random.of(&folders).copied());
            ("item.set", with(item, json!({ "folder": into })))
        }
        6 => (
            "project.set",
            json!({ "colour_depth": 8 << random.below(3) }),
        ),
        _ => {
            let kinds = [
                "solid",
                "text",
                "null",
                "camera",
                "light",
                "adjustment",
                "sequence",
                "precomp",
                "shape",
            ];
            let kind = random.one(&kinds);
            let made = match kind.as_str() {
                "text" => json!({ "text": random.one(&WORDS), "size": 40 }),
                "precomp" => json!({ "item": id_of(random.of(&s.comps)) }),
                _ => json!({}),
            };
            let made = with(
                made,
                json!({ "kind": kind, "index": random.below(s.layers.len() + 1) }),
            );
            ("layer.add", with(comp, made))
        }
    }
}

fn text(doc: &Document) -> String {
    serde_json::to_string(doc).unwrap()
}

fn apart(a: &str, b: &str) -> String {
    let at = a.bytes().zip(b.bytes()).take_while(|(a, b)| a == b).count();
    let cut = |s: &str| -> String {
        let bytes = s.as_bytes();
        let from = at.saturating_sub(200);
        String::from_utf8_lossy(&bytes[from..(at + 200).min(bytes.len())]).into_owned()
    };
    format!("\n  {}\n  {}", cut(a), cut(b))
}

fn started() -> Document {
    let person = Person(Arc::new(DocumentStore::new(Document::new())));
    let comp = json!({ "name": "Main", "width": 320, "height": 180, "frame_rate": 30, "duration": { "num": 4, "den": 1 } });
    dispatch(&person, "comp.new", comp).unwrap();
    Document::clone(&person.0.snapshot())
}

fn number(name: &str, otherwise: u64) -> u64 {
    let said = std::env::var(name).ok().and_then(|n| n.parse().ok());
    said.unwrap_or(otherwise)
}

fn seeds(from: u64) -> std::ops::Range<u64> {
    let first = number("LUMIT_RANDOM_FROM", from);
    first..first + number("LUMIT_RANDOM_SEEDS", 2)
}

#[test]
fn random_edits_undo_redo_and_reopen_as_they_were() {
    for seed in seeds(1) {
        let mut random = Random(seed);
        let person = Person(Arc::new(DocumentStore::new(started())));
        let store = &person.0;
        for step in 0..number("LUMIT_RANDOM_STEPS", 150) {
            let before = store.snapshot();
            let Some((name, args)) = next_edit(&mut random, &before) else {
                continue;
            };
            let at = format!("seed {seed}, step {step}: {name} {args}");
            let was = text(&before);
            let answer = dispatch(&person, name, args);
            let after = text(&store.snapshot());
            if answer.is_err() {
                assert!(was == after, "{at} was refused, {}", apart(&was, &after));
                continue;
            }
            if was == after {
                continue;
            }
            store.undo().unwrap().expect("a step to undo");
            let back = text(&store.snapshot());
            assert!(was == back, "{at} undone{}", apart(&was, &back));
            store.redo().unwrap().expect("a step to redo");
            let again = text(&store.snapshot());
            assert!(after == again, "{at} redone{}", apart(&after, &again));
            let opened: Document = serde_json::from_str(&after).unwrap();
            let opened = text(&opened);
            assert!(after == opened, "{at} opened{}", apart(&after, &opened));
        }
        let end = text(&store.snapshot());
        let mut steps = 0;
        while store.undo().unwrap().is_some() {
            steps += 1;
        }
        for _ in 0..steps {
            store.redo().unwrap().expect("each step comes back");
        }
        let again = text(&store.snapshot());
        assert!(end == again, "seed {seed}{}", apart(&end, &again));
    }
}

enum Told {
    Applied(u32, u64, String),
    Accepted(u64),
    Rejected(u64),
}

type Sent = (u64, String, String);

struct Guest {
    person: Person,
    here: bool,
    out: Arc<Mutex<VecDeque<Sent>>>,
    inbox: VecDeque<Told>,
    heard: u64,
    refused: Vec<u64>,
}

type Said = (u32, u64, String, bool);

struct Room {
    host: Person,
    said: Arc<Mutex<Vec<Said>>>,
    guests: Vec<Guest>,
    dropped: BTreeMap<String, usize>,
    landed: usize,
}

fn written(op: &Op) -> String {
    serde_json::to_string(op).unwrap()
}

fn read(op: &str) -> Op {
    serde_json::from_str(op).unwrap()
}

impl Room {
    fn new(people: usize) -> Self {
        let doc = started();
        let said = Arc::new(Mutex::new(Vec::new()));
        let host = Arc::new(DocumentStore::new(doc.clone()));
        let heard = said.clone();
        host.share(
            false,
            Arc::new(move |moved| {
                let one = match moved {
                    Moved::Local { op, .. } => (0, 0, written(op), false),
                    Moved::Remote {
                        tag, op, as_sent, ..
                    } => (tag.peer, tag.id, written(op), as_sent),
                };
                heard.lock().unwrap().push(one);
            }),
        );
        let guests = (1..people).map(|_| {
            let out = Arc::new(Mutex::new(VecDeque::new()));
            let store = Arc::new(DocumentStore::new(doc.clone()));
            let sink = out.clone();
            store.share(
                true,
                Arc::new(move |moved| {
                    if let Moved::Local { id, op, was } = moved {
                        sink.lock()
                            .unwrap()
                            .push_back((id, written(op), written(was)));
                    }
                }),
            );
            Guest {
                person: Person(store),
                here: true,
                out,
                inbox: VecDeque::new(),
                heard: 0,
                refused: Vec::new(),
            }
        });
        Self {
            guests: guests.collect(),
            host: Person(host),
            said,
            dropped: BTreeMap::new(),
            landed: 0,
        }
    }

    fn pass_on(&mut self) {
        for (peer, id, op, as_sent) in std::mem::take(&mut *self.said.lock().unwrap()) {
            for (n, guest) in self.guests.iter_mut().enumerate().filter(|(_, g)| g.here) {
                guest
                    .inbox
                    .push_back(match n as u32 + 1 == peer && as_sent {
                        true => Told::Accepted(id),
                        false => Told::Applied(peer, id, op.clone()),
                    });
            }
        }
    }

    fn deliver_to_host(&mut self, n: usize) {
        self.pass_on();
        let guest = &mut self.guests[n];
        let Some((id, op, was)) = guest.out.lock().unwrap().pop_front() else {
            return;
        };
        let (peer, op, was) = (n as u32 + 1, read(&op), read(&was));
        guest.heard = id;
        match self
            .host
            .0
            .commit_remote(&op, Some(&was), RemoteTag { peer, id })
        {
            Ok(()) => self.landed += 1,
            Err(why) => {
                guest.refused.push(id);
                guest.inbox.push_back(Told::Rejected(id));
                *self
                    .dropped
                    .entry(format!("{}: {why}", op.name()))
                    .or_default() += 1;
            }
        }
        self.pass_on();
    }

    fn deliver_to_guest(&mut self, n: usize, at: &str) {
        self.pass_on();
        let (guest, me) = (&mut self.guests[n], n as u32 + 1);
        let store = &guest.person.0;
        match guest.inbox.pop_front() {
            Some(Told::Applied(peer, id, op)) if peer == me => {
                let answered = store.commit_answer(id, &read(&op));
                assert!(
                    answered.is_ok(),
                    "{at}: {me} drifted on its own {op}: {answered:?}"
                );
            }
            Some(Told::Applied(peer, id, op)) => {
                let heard = store.commit_remote(&read(&op), None, RemoteTag { peer, id });
                assert!(heard.is_ok(), "{at}: {me} drifted on {op}: {heard:?}");
            }
            Some(Told::Accepted(id)) => {
                let pending = || store.pending().into_iter().next();
                let first = pending();
                assert!(
                    store.acknowledge(id),
                    "{at}: {me} drifted on {id}, had {first:?}"
                );
            }
            Some(Told::Rejected(id)) => store.reject(id).unwrap(),
            None => {}
        }
    }

    fn lose(&mut self, n: usize) {
        self.pass_on();
        let guest = &mut self.guests[n];
        guest.here = false;
        guest.inbox.clear();
        guest.out.lock().unwrap().clear();
        guest.person.0.cast_adrift();
    }

    fn rejoin(&mut self, n: usize) {
        self.pass_on();
        let guest = &mut self.guests[n];
        let theirs = Document::clone(&self.host.0.snapshot());
        let store = &guest.person.0;
        guest.out.lock().unwrap().clear();
        let (_, refused, _) = store.rejoin(theirs, guest.heard, &guest.refused);
        for op in refused {
            *self
                .dropped
                .entry(format!("{} on return", op.name()))
                .or_default() += 1;
        }
        guest.refused.clear();
        guest.here = true;
    }

    fn settle(&mut self, at: &str) {
        for n in 0..self.guests.len() {
            if !self.guests[n].here {
                self.rejoin(n);
            }
        }
        self.pass_on();
        loop {
            let mut quiet = true;
            for n in 0..self.guests.len() {
                quiet &= self.guests[n].out.lock().unwrap().is_empty()
                    && self.guests[n].inbox.is_empty();
                self.deliver_to_host(n);
                self.deliver_to_guest(n, at);
            }
            if quiet {
                break;
            }
        }
        let ours = text(&self.host.0.snapshot());
        for (n, guest) in self.guests.iter().enumerate() {
            assert_eq!(guest.person.0.unanswered(), 0, "{at}: guest {}", n + 1);
            let theirs = text(&guest.person.0.snapshot());
            assert!(
                ours == theirs,
                "{at}: guest {} differs{}",
                n + 1,
                apart(&ours, &theirs)
            );
        }
    }
}

#[test]
fn people_editing_one_project_at_random_end_on_one_document() {
    let mut dropped: BTreeMap<String, usize> = BTreeMap::new();
    let mut landed = 0;
    for seed in seeds(1000) {
        let mut random = Random(seed);
        let mut room = Room::new(2 + (seed % 2) as usize);
        for step in 0..number("LUMIT_RANDOM_STEPS", 400) {
            let at = format!("seed {seed}, step {step}");
            let n = random.below(room.guests.len());
            match random.below(20) {
                0..=8 => {
                    let who = random.below(room.guests.len() + 1);
                    let person = match who {
                        0 => &room.host,
                        n => &room.guests[n - 1].person,
                    };
                    let doc = person.0.snapshot();
                    if let Some((name, args)) = next_edit(&mut random, &doc) {
                        if number("LUMIT_RANDOM_TRACE", 0) == 1 {
                            eprintln!("{at}: {who} {name} {args}");
                        }
                        let _ = dispatch(person, name, args);
                    }
                }
                9 => {
                    let who = random.below(room.guests.len() + 1);
                    let person = match who {
                        0 => &room.host,
                        n => &room.guests[n - 1].person,
                    };
                    if number("LUMIT_RANDOM_TRACE", 0) == 1 {
                        eprintln!("{at}: {who} undo or redo");
                    }
                    let _ = if random.yes() {
                        person.0.undo()
                    } else {
                        person.0.redo()
                    };
                }
                10..=13 => room.deliver_to_host(n),
                14..=17 => room.deliver_to_guest(n, &at),
                18 if room.guests[n].here && random.one_in(4) => room.lose(n),
                19 if !room.guests[n].here => room.rejoin(n),
                _ => {}
            }
            if step % 100 == 99 {
                room.settle(&at);
            }
        }
        landed += room.landed;
        for (what, count) in room.dropped {
            *dropped.entry(what).or_default() += count;
        }
    }
    eprintln!("{landed} landed, turned away: {dropped:#?}");
}
