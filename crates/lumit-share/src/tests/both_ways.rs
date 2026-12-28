use super::*;
use lumit_core::captions::CaptionsEdit;
use lumit_core::edits::null_layer;
use lumit_core::model::{EffectInstance, EffectValue, FootageItem, LayerKind, MediaRef};
use serde_json::json;
use std::path::{Path, PathBuf};

const COMP: Uuid = Uuid::from_u128(1);
const CLIP: Uuid = Uuid::from_u128(2);
const LATER: Uuid = Uuid::from_u128(3);
const FILES: [&str; 7] = [
    "clip.mov",
    "small.mov",
    "again.mov",
    "later.mov",
    "colours.ocio",
    "warm.cube",
    "cold.cube",
];

struct Machine(PathBuf);

impl Machine {
    fn new(root: &Path, name: &str) -> Self {
        let folder = root.join(name);
        std::fs::create_dir_all(&folder).unwrap();
        for file in FILES {
            std::fs::write(folder.join(file), file).unwrap();
        }
        Self(folder)
    }

    fn at(&self, name: &str) -> String {
        self.0.join(name).to_string_lossy().into_owned()
    }

    fn media(&self, name: &str) -> MediaRef {
        MediaRef {
            relative_path: name.into(),
            absolute_path: self.at(name),
            fingerprint: lumit_project::fingerprint_path(&self.0.join(name)).ok(),
            extra: serde_json::Map::new(),
        }
    }

    fn clip(&self, id: Uuid, name: &str) -> ProjectItem {
        let clip = json!({ "id": id, "name": name, "media": { "relative_path": name } });
        let clip: FootageItem = serde_json::from_value(clip).unwrap();
        ProjectItem::Footage(FootageItem {
            media: self.media(name),
            ..clip
        })
    }

    fn lut(&self, name: &str) -> EffectInstance {
        let index = json!({ "animation": { "Static": 0.0 } });
        let file = json!({ "File": { "paths": [self.at(name)], "index": index } });
        serde_json::from_value(json!({
            "id": Uuid::from_u128(5),
            "effect": { "namespace": "Builtin", "match_name": "lut", "version": 1 },
            "enabled": true,
            "params": [{ "id": "file", "value": file }],
        }))
        .unwrap()
    }

    fn project(&self) -> Document {
        let comp = json!({
            "id": COMP,
            "name": "Scene",
            "width": 1920,
            "height": 1080,
            "frame_rate": lumit_core::time::FrameRate::new(60, 1).unwrap(),
            "duration": lumit_core::time::Duration(lumit_core::time::Rational::new(30, 1).unwrap()),
            "background": LinearColour([0.0, 0.0, 0.0, 1.0]),
            "layers": [],
        });
        let mut comp: lumit_core::model::Composition = serde_json::from_value(comp).unwrap();
        let mut picture = null_layer(&comp);
        picture.effects = vec![self.lut("warm.cube")];
        let mut words = null_layer(&comp);
        let document = json!({ "text": "", "size": 72.0, "fill": LinearColour([1.0; 4]) });
        words.kind = LayerKind::Text {
            document: serde_json::from_value(document).unwrap(),
        };
        comp.layers = vec![picture, words];
        let mut doc = Document::new();
        doc.items = vec![
            ProjectItem::Composition(comp.into()),
            self.clip(CLIP, "clip.mov"),
        ];
        let proxy = json!({ "media": { "relative_path": "" }, "enabled": true });
        let mut proxy: lumit_core::model::ProxyRef = serde_json::from_value(proxy).unwrap();
        proxy.media = self.media("small.mov");
        doc.proxies.insert(CLIP, proxy);
        doc.colour.config = Some(self.media("colours.ocio"));
        doc
    }

    fn store(&self, doc: Document) -> Arc<DocumentStore> {
        Arc::new(DocumentStore::new(doc))
    }

    fn reopened(&self, doc: &Document) -> Document {
        let file = self.0.join("cut.lum");
        lumit_project::save(&lumit_project::rebase_for_save(doc, &self.0), &file).unwrap();
        let (mut doc, _) = lumit_project::open(&file).unwrap();
        lumit_project::resolve_all_media(&mut doc, &self.0, &[]);
        doc
    }
}

fn clip_of(doc: &Document, id: Uuid) -> Option<String> {
    match doc.item(id)? {
        ProjectItem::Footage(clip) => Some(clip.media.absolute_path.clone()),
        _ => None,
    }
}

fn missing(doc: &Document, id: Uuid) -> bool {
    clip_of(doc, id).is_some_and(|path| !Path::new(&path).is_file())
}

fn lut_of(doc: &Document) -> String {
    let layer = &doc.comp(COMP).unwrap().layers[0];
    let EffectValue::File(file) = &layer.effects[0].params[0].value else {
        panic!("a file");
    };
    file.paths[0].clone()
}

fn holds(doc: &Document, on: &Machine, clip: &str, lut: &str) -> bool {
    clip_of(doc, CLIP) == Some(on.at(clip))
        && lut_of(doc) == on.at(lut)
        && doc.proxies[&CLIP].media.absolute_path == on.at("small.mov")
        && doc.colour.config.as_ref().unwrap().absolute_path == on.at("colours.ocio")
}

#[test]
fn a_project_shared_both_ways_reads_each_machines_own_files() {
    let root = std::env::temp_dir().join(format!("lumit-both-ways-{}", Uuid::now_v7()));
    let (one, other) = (Machine::new(&root, "one"), Machine::new(&root, "other"));
    let hosted = one.store(one.project());
    let host = host(
        hosted.clone(),
        "Host",
        LOOPBACK,
        0,
        None,
        None,
        Some(one.0.clone()),
        quiet(),
    )
    .unwrap();
    let (document, joining) =
        join(host.invite("127.0.0.1"), "Guest", Some(other.0.clone())).unwrap();
    let joined = other.store(document);
    let _guest = joining.start(joined.clone(), quiet()).unwrap();
    assert!(holds(&joined.snapshot(), &other, "clip.mov", "warm.cube"));

    let both = |what: &str, clip: &str, lut: &str| {
        until(what, || {
            holds(&hosted.snapshot(), &one, clip, lut)
                && holds(&joined.snapshot(), &other, clip, lut)
        });
    };
    let words = hosted.snapshot().comp(COMP).unwrap().layers[1].id;
    let layer = hosted.snapshot().comp(COMP).unwrap().layers[0].id;
    let sides = [(&one, &hosted, "one"), (&other, &joined, "other")];
    for (at, (machine, store, said)) in sides.into_iter().enumerate() {
        let (clip, lut) = [("again.mov", "cold.cube"), ("clip.mov", "warm.cube")][at];
        let media = Box::new(machine.media(clip));
        store.commit(Op::SetMediaRef { id: CLIP, media }).unwrap();
        let effects = vec![machine.lut(lut)];
        let (comp, op) = (COMP, |effects| Op::SetLayerEffects {
            comp: COMP,
            layer,
            effects,
        });
        store.commit(op(effects)).unwrap();
        both(said, clip, lut);

        let second = |n: usize| lumit_core::time::Rational::new(n as i64, 1).unwrap();
        let (start, end) = (second(at), second(at + 1));
        let word = json!({ "text": said, "start": start, "end": end });
        let cue = json!({ "start": start, "end": end, "words": [word] });
        let captions = json!({ "cues": [cue], "language": "en-GB" });
        let captions = serde_json::from_value(captions).unwrap();
        let edit = Box::new(CaptionsEdit::Set(Some(Arc::new(captions))));
        let layer = words;
        store
            .commit(Op::EditCaptions { comp, layer, edit })
            .unwrap();
        let data =
            json!({ "file": "names.csv", "table": { "columns": ["Name"], "rows": [[said]] } });
        let data = Some(Box::new(serde_json::from_value(data).unwrap()));
        store
            .commit(Op::SetCompTemplateData { comp, data })
            .unwrap();
        until("captions and linked data are the same on both", || {
            let made = |doc: &Document| {
                let comp = doc.comp(COMP).unwrap();
                let data = comp.template_data().map(|data| data.table.rows);
                (comp.layers[1].clone(), data)
            };
            let (h, g) = (made(&hosted.snapshot()), made(&joined.snapshot()));
            h == g && h.1 == Some(vec![vec![said.to_owned()]])
        });
    }

    let id = LATER;
    let item = Box::new(other.clip(id, "later.mov"));
    joined.commit(Op::AddItem { index: 0, item }).unwrap();
    until("a clip one adds is found by the other", || {
        clip_of(&hosted.snapshot(), id) == Some(one.at("later.mov"))
    });
    std::fs::write(other.0.join("mine.mov"), "only here").unwrap();
    let mine = Uuid::from_u128(4);
    let item = Box::new(other.clip(mine, "mine.mov"));
    joined.commit(Op::AddItem { index: 0, item }).unwrap();
    until("a clip only one has is missing for the other", || {
        missing(&hosted.snapshot(), mine)
    });
    let (again, _) = join(host.invite("127.0.0.1"), "Late", Some(one.0.clone())).unwrap();
    assert!(holds(&again, &one, "clip.mov", "warm.cube"));
    assert!(missing(&again, mine));

    for (machine, store, _) in sides {
        let doc = machine.reopened(&store.snapshot());
        let own = |name: &str| std::fs::canonicalize(machine.0.join(name)).unwrap();
        let now = |path: &str| std::fs::canonicalize(path).unwrap();
        assert_eq!(now(&clip_of(&doc, CLIP).unwrap()), own("clip.mov"));
        assert_eq!(now(&clip_of(&doc, LATER).unwrap()), own("later.mov"));
        assert_eq!(now(&lut_of(&doc)), own("warm.cube"));
    }
    drop(host);
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn a_change_of_file_on_one_machine_never_loses_the_others_own() {
    let root = std::env::temp_dir().join(format!("lumit-own-files-{}", Uuid::now_v7()));
    let (one, other) = (Machine::new(&root, "one"), Machine::new(&root, "other"));
    let hosted = one.store(one.project());
    let host = host(
        hosted.clone(),
        "Host",
        LOOPBACK,
        0,
        None,
        None,
        None,
        quiet(),
    )
    .unwrap();
    let (document, joining) =
        join(host.invite("127.0.0.1"), "Guest", Some(other.0.clone())).unwrap();
    let joined = other.store(document);
    let _guest = joining.start(joined.clone(), quiet()).unwrap();
    let kept = |what: &str| {
        until(what, || {
            holds(&hosted.snapshot(), &one, "clip.mov", "warm.cube")
                && holds(&joined.snapshot(), &other, "clip.mov", "warm.cube")
        });
    };
    kept("each has its own to begin with");

    let print = |store: &DocumentStore| match store.snapshot().item(CLIP) {
        Some(ProjectItem::Footage(clip)) => clip.media.fingerprint.clone(),
        _ => None,
    };
    for machine in [&one, &other] {
        std::fs::write(machine.0.join("clip.mov"), "rendered again").unwrap();
    }
    let media = Box::new(other.media("clip.mov"));
    joined.commit(Op::SetMediaRef { id: CLIP, media }).unwrap();
    until("the host hears", || print(&hosted) == print(&joined));
    kept("each has its own copy of the new render");
    joined.undo().unwrap();
    until("the host hears", || print(&hosted) == print(&joined));
    kept("each still has it once that is undone");

    for name in ["only here.mov", "only here.ocio"] {
        std::fs::write(other.0.join(name), name).unwrap();
    }
    let media = |name: &str| Box::new(other.media(name));
    let proxy = Box::new(lumit_core::model::ProxyRef {
        media: other.media("only here.mov"),
        ..joined.snapshot().proxies[&CLIP].clone()
    });
    let changes = [
        Op::SetMediaRef {
            id: CLIP,
            media: media("only here.mov"),
        },
        Op::SetItemProxy {
            id: CLIP,
            proxy: Some(proxy),
        },
        Op::SetItemProxy {
            id: CLIP,
            proxy: None,
        },
        Op::SetColourConfig {
            config: Some(media("only here.ocio")),
        },
        Op::SetColourConfig { config: None },
        Op::RemoveItem { id: CLIP },
    ];
    for (n, change) in changes.into_iter().enumerate() {
        let what = format!("{n} {}", change.name());
        joined.commit(change).unwrap();
        joined.undo().unwrap();
        rename(&joined, COMP, &what);
        until("the host has the change and its undo", || {
            hosted.snapshot().item(COMP).map(ProjectItem::name) == Some(&what)
        });
        kept(&what);
    }

    std::fs::create_dir(other.0.join("smaller")).unwrap();
    std::fs::write(other.0.join("smaller/clip.mov"), "smaller").unwrap();
    let media = Box::new(MediaRef {
        relative_path: "smaller/clip.mov".into(),
        ..other.media("smaller/clip.mov")
    });
    joined.commit(Op::SetMediaRef { id: CLIP, media }).unwrap();
    until("the host hears of a smaller copy of the clip", || {
        print(&hosted) == print(&joined)
    });
    assert!(missing(&hosted.snapshot(), CLIP), "it is another clip");
    joined.undo().unwrap();
    kept("each has its own clip back");
    drop(host);
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn footage_a_host_never_saved_comes_back_with_its_file() {
    let root = std::env::temp_dir().join(format!("lumit-never-saved-{}", Uuid::now_v7()));
    let (one, other) = (Machine::new(&root, "one"), Machine::new(&root, "other"));
    let start = |store: &Arc<DocumentStore>, port, key| {
        let store = store.clone();
        crate::host::host(store, "Host", LOOPBACK, port, key, None, None, quiet()).unwrap()
    };
    let hosted = one.store(one.project());
    let shared = start(&hosted, 0, None);
    let file = Document::clone(&shared.saving().0);
    let item = Box::new(one.clip(LATER, "later.mov"));
    hosted.commit(Op::AddItem { index: 0, item }).unwrap();
    let media = Box::new(one.media("again.mov"));
    hosted.commit(Op::SetMediaRef { id: CLIP, media }).unwrap();
    let (key, port) = (shared.key(), shared.port());
    drop(shared);

    let hosted = one.store(file);
    let shared = start(&hosted, port, Some(key));
    assert_eq!(shared.restored(), 2);
    let doc = hosted.snapshot();
    assert_eq!(clip_of(&doc, LATER), Some(one.at("later.mov")));
    assert_eq!(clip_of(&doc, CLIP), Some(one.at("again.mov")));
    let (guests, _) = join(shared.invite("127.0.0.1"), "Guest", Some(other.0.clone())).unwrap();
    assert_eq!(clip_of(&guests, LATER), Some(other.at("later.mov")));
    shared.stop();
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn an_edit_the_host_will_not_take_is_told_to_the_guest_that_made_it() {
    let hosted = Arc::new(DocumentStore::new(Document::new()));
    let shared = add_solid(&hosted, "before");
    let host = host(
        hosted.clone(),
        "Host",
        LOOPBACK,
        0,
        None,
        None,
        None,
        quiet(),
    )
    .unwrap();
    let invite: Invite = host.invite("127.0.0.1").to_string().parse().unwrap();
    let (document, joining) = join(invite, "Guest", None).unwrap();
    let joined = Arc::new(DocumentStore::new(document));
    let told = Arc::new(AtomicUsize::new(0));
    let away = Arc::new(AtomicUsize::new(0));
    let (count, gone) = (told.clone(), away.clone());
    let events: Events = Arc::new(move |event| match event {
        Event::Dropped(what) => {
            count.fetch_add(what.len(), Ordering::Relaxed);
        }
        Event::Away => {
            gone.fetch_add(1, Ordering::Relaxed);
        }
        _ => {}
    });
    let _guest = joining.start(joined.clone(), events).unwrap();

    let name_of = |store: &DocumentStore| {
        let document = store.snapshot();
        document.item(shared).map(|i| i.name().to_owned())
    };
    let mut ops = vec![Op::Batch { ops: Vec::new() }; 100_001];
    ops.push(Op::RenameItem {
        id: shared,
        name: "after".into(),
    });
    joined.commit(Op::Batch { ops }).unwrap();
    until("the guest is told", || told.load(Ordering::Relaxed) == 1);
    assert_eq!(name_of(&joined).as_deref(), Some("before"));

    rename(&joined, shared, &"a".repeat(65 << 20));
    until("one too large to send", || {
        told.load(Ordering::Relaxed) == 2
    });
    assert_eq!(name_of(&joined).as_deref(), Some("before"));
    rename(&joined, shared, "shorter");
    until("the next one goes in", || {
        name_of(&hosted).as_deref() == Some("shorter")
    });
    assert_eq!(away.load(Ordering::Relaxed), 0);
    host.stop();
}
