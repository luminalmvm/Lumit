use super::*;
use lumit_core::edits::null_layer;
use lumit_core::model::{CacheLocation, Composition, PackedMedia, ProjectItem};
use serde_json::json;
use uuid::Uuid;

const THEIRS: &str = "theirs";

pub(crate) const THEIR_PATHS: [&str; 4] = [
    r"D:\theirs\look.cube",
    "C:theirs/look.cube",
    r"..\theirs\look.cube",
    "/theirs/look.cube",
];

fn media(path: &str) -> Value {
    json!({
        "relative_path": path,
        "absolute_path": path,
        "fingerprint": { "size": 1, "mtime_secs": 1, "head_tail_hash": "00" },
    })
}

fn effect(path: &str) -> Value {
    let index = json!({ "animation": { "Static": 0.0 } });
    json!({
        "id": Uuid::from_u128(5),
        "effect": { "namespace": "Builtin", "match_name": "lut", "version": 1 },
        "enabled": true,
        "params": [{ "id": "file", "value": { "File": { "paths": [path], "index": index } } }],
    })
}

fn layer(path: &str) -> Value {
    let comp: Composition = serde_json::from_value(comp(&[])).unwrap();
    let mut layer = serde_json::to_value(null_layer(&comp)).unwrap();
    layer["effects"] = json!([effect(path)]);
    layer["styles"] = json!([effect(path)]);
    layer["graph_inputs"] = effect(path);
    layer
}

fn comp(layers: &[Value]) -> Value {
    json!({
        "id": Uuid::from_u128(1),
        "name": "comp",
        "width": 1920,
        "height": 1080,
        "frame_rate": lumit_core::time::FrameRate::new(60, 1).unwrap(),
        "duration": lumit_core::time::Duration(lumit_core::time::Rational::new(30, 1).unwrap()),
        "background": lumit_core::model::LinearColour([0.0, 0.0, 0.0, 1.0]),
        "layers": layers,
    })
}

fn items(path: &str) -> [Value; 2] {
    let footage = json!({ "id": Uuid::from_u128(2), "name": "clip", "media": media(path) });
    [
        json!({ "Footage": footage }),
        json!({ "Composition": comp(&[layer(path)]) }),
    ]
}
pub(crate) fn edits(path: &str) -> Vec<Value> {
    let id = Uuid::from_u128(1);
    let [footage, comp] = items(path);
    let proxy = json!({ "media": media(path), "enabled": true });
    let folder = json!({ "kind": "custom", "folder": path });
    let data = json!({ "file": path, "table": { "columns": [], "rows": [] } });
    let effects = json!([effect(path)]);
    vec![
        json!({ "op_type": "SetMediaRef", "id": id, "media": media(path) }),
        json!({ "op_type": "SetItemProxy", "id": id, "proxy": proxy }),
        json!({ "op_type": "SetColourConfig", "config": media(path) }),
        json!({ "op_type": "SetGradeMemories", "memories": [grade(&effect(path))] }),
        json!({ "op_type": "SetCacheLocation", "location": folder }),
        json!({ "op_type": "SetLayerEffects", "comp": id, "layer": id, "effects": effects }),
        json!({ "op_type": "SetLayerStyles", "comp": id, "layer": id, "styles": effects }),
        json!({ "op_type": "SetLayerGraphInputs", "comp": id, "layer": id, "inputs": effect(path) }),
        json!({ "op_type": "SetGroupEffects", "comp": id, "group": id, "effects": effects }),
        json!({ "op_type": "SetLayerGeometry", "comp": id, "layer": id, "geometry": effects }),
        json!({ "op_type": "AddLayer", "comp": id, "index": 0, "layer": layer(path) }),
        json!({ "op_type": "AddItem", "index": 0, "item": footage }),
        json!({ "op_type": "AddItem", "index": 0, "item": comp }),
        json!({ "op_type": "SetCompTemplateData", "comp": id, "data": data }),
    ]
}

pub(crate) fn document(path: &str) -> Value {
    let mut document = Document::new();
    document.cache_location = Some(CacheLocation::Custom {
        folder: path.to_owned(),
    });
    let packed: PackedMedia = serde_json::from_value(json!({
        "entry": "media/0/look.cube",
        "fingerprint": media(path)["fingerprint"],
        "original": path,
    }))
    .unwrap();
    document.packed.insert(Uuid::from_u128(3), packed);
    document.ui_state = Some(json!({ "folder": path }));
    let mut document = serde_json::to_value(&document).unwrap();
    document["items"] = json!(items(path));
    let proxy = json!({ "media": media(path), "enabled": true });
    document["proxies"] = json!({ Uuid::from_u128(2).to_string(): proxy });
    document["colour"] = json!({ "config": media(path) });
    document["grade_memories"] = json!([grade(&effect(path))]);
    document
}

fn grade(effect: &Value) -> Value {
    let kept = json!({ "format": 1, "name": "warm", "effects": [effect] });
    json!({ "slot": 1, "grade": kept.to_string() })
}

fn orders(of: &[Value]) -> Vec<Vec<Value>> {
    let Some((last, rest)) = of.split_last() else {
        return vec![Vec::new()];
    };
    let mut all = Vec::new();
    for order in orders(rest) {
        for at in 0..=order.len() {
            let mut order = order.clone();
            order.insert(at, last.clone());
            all.push(order);
        }
    }
    all
}
pub(crate) fn other_forms(whole: &Value) -> Vec<Value> {
    fn small(value: &Value, at: &str, found: &mut Vec<String>) {
        if !value.to_string().contains(THEIRS) {
            return;
        }
        match value {
            Value::Object(map) => {
                if map.len() <= 4 {
                    found.push(at.to_owned());
                }
                for (key, value) in map {
                    small(value, &format!("{at}/{key}"), found);
                }
            }
            Value::Array(items) => {
                for (n, value) in items.iter().enumerate() {
                    small(value, &format!("{at}/{n}"), found);
                }
            }
            _ => {}
        }
    }
    let mut found = Vec::new();
    small(whole, "", &mut found);
    let mut all = Vec::new();
    for at in found {
        let held = whole.pointer(&at).and_then(Value::as_object).unwrap();
        let held: Vec<Value> = held.values().cloned().collect();
        for order in orders(&held) {
            let mut other = whole.clone();
            *other.pointer_mut(&at).unwrap() = Value::Array(order);
            all.push(other);
        }
    }
    all
}

pub(crate) fn has_folder(read: &impl std::fmt::Debug) -> bool {
    format!("{read:?}").contains(THEIRS)
}

fn read(message: &Value) -> Result<Message, ShareError> {
    decode(
        &serde_json::to_vec(message).unwrap(),
        &Names::default(),
        None,
    )
}

#[test]
fn files_go_by_name_in_every_message() {
    let mut kept = Vec::new();
    let mut try_all = |what: &str, inside: &dyn Fn(Value) -> Value, usual: Value| {
        let message = read(&inside(usual.clone())).unwrap();
        if has_folder(&message) {
            kept.push(what.to_owned());
        }
        let mut lists = 0;
        for other in other_forms(&usual) {
            if read(&inside(other)).is_ok_and(|message| has_folder(&message)) {
                lists += 1;
            }
        }
        if lists > 0 {
            kept.push(format!("{what} in another form"));
        }
    };
    let nothing = json!({ "op_type": "Batch", "ops": [] });
    for path in THEIR_PATHS {
        for edit in edits(path) {
            let what = format!("{} {path}", edit["op_type"]);
            let sent = |op| json!({ "Submit": { "id": 1, "op": op, "was": nothing } });
            try_all(&what, &sent, edit.clone());
            let told = |op| json!({ "Applied": { "peer": 1, "id": 1, "op": op } });
            try_all(&what, &told, edit.clone());
            let batch = |op| json!({ "Applied": { "peer": 1, "id": 1, "op": { "op_type": "Batch", "ops": [op] } } });
            try_all(&what, &batch, edit);
        }
        let welcome = |document| json!({ "Welcome": { "you": 1, "heard": 0, "document": document, "people": [] } });
        try_all(&format!("the document {path}"), &welcome, document(path));
    }
    assert!(kept.is_empty(), "{kept:#?}");
}

#[test]
fn each_machine_keeps_its_own_folders() {
    let mut told = Vec::new();
    for path in THEIR_PATHS {
        let mut sent = |what: &str, message: Message| {
            let packet = encode(&message, &Names::default()).unwrap();
            let text = String::from_utf8(packet.plain.clone()).unwrap();
            if text.contains(THEIRS) {
                told.push(format!("{what} {path}"));
            }
        };
        for edit in edits(path) {
            let op: Op = serde_json::from_value(edit.clone()).unwrap();
            let (id, was) = (1, Box::new(op.clone()));
            sent(
                &edit["op_type"].to_string(),
                Message::Submit { id, op, was },
            );
        }
        let document: Document = serde_json::from_value(document(path)).unwrap();
        assert!(matches!(document.items[0], ProjectItem::Footage(_)));
        let document = Box::new(document);
        let (you, heard, people) = (1, 0, Vec::new());
        sent(
            "the document",
            Message::Welcome {
                refused: Vec::new(),
                you,
                heard,
                document,
                people,
            },
        );
    }
    assert!(told.is_empty(), "{told:#?}");
}

#[test]
fn a_file_both_have_is_read_from_this_machines_folder() {
    let names = Names::default();
    let mine = r"C:\mine\look.cube";
    let known = ("look.cube".to_owned(), mine.to_owned());
    names.lock().here.extend([known]);
    let edits = edits(THEIR_PATHS[0]);
    let mut edits = edits.iter();
    let edit = edits.find(|edit| edit["op_type"] == "SetLayerEffects");
    let edit = edit.unwrap();
    let all = [vec![edit.clone()], other_forms(edit)].concat();
    let mut read = 0;
    for op in all {
        let message = json!({ "Applied": { "peer": 1, "id": 1, "op": op } });
        let bytes = serde_json::to_vec(&message).unwrap();
        let Ok(Message::Applied { op, .. }) = decode(&bytes, &names, None) else {
            continue;
        };
        let Op::SetLayerEffects { effects, .. } = op else {
            continue;
        };
        let lumit_core::model::EffectValue::File(file) = &effects[0].params[0].value else {
            panic!("a file");
        };
        assert_eq!(file.paths, [mine]);
        read += 1;
    }
    assert!(read > 1, "another form reads too");
}

#[test]
fn two_effects_keep_their_own_files_of_one_name() {
    let names = Names::default();
    let mut effects = [r"C:\warm\look.cube", r"C:\cold\look.cube"].map(effect);
    effects[1]["id"] = json!(Uuid::from_u128(6));
    let op = |effects: &[Value]| {
        let id = Uuid::from_u128(1);
        json!({ "op_type": "SetLayerEffects", "comp": id, "layer": id, "effects": effects })
    };
    let mine: Op = serde_json::from_value(op(&effects)).unwrap();
    let sent = Message::Applied {
        peer: 0,
        id: 1,
        op: mine.clone(),
    };
    let packet = encode(&sent, &names).unwrap();
    let Message::Applied { op, .. } = decode(&packet.plain, &names, None).unwrap() else {
        panic!("an edit");
    };
    assert_eq!(op, mine);
}

#[test]
fn a_saved_grade_goes_with_the_names_of_its_files() {
    let wrong = [
        json!("a grade"),
        json!([1, "warm", [effect(THEIR_PATHS[0])]]),
    ];
    let forms = other_forms(&effect(THEIR_PATHS[0]))
        .into_iter()
        .chain(wrong);
    for form in forms.chain([effect(THEIR_PATHS[0])]) {
        let op = json!({ "op_type": "SetGradeMemories", "memories": [grade(&form)] });
        let message = json!({ "Applied": { "peer": 1, "id": 1, "op": op } });
        let Message::Applied { op, .. } = read(&message).unwrap() else {
            panic!("an edit");
        };
        assert!(!has_folder(&op), "{form}");
        let packet = encode(&Message::Applied { peer: 1, id: 1, op }, &Names::default()).unwrap();
        assert!(!String::from_utf8_lossy(&packet.plain).contains(THEIRS));
    }

    let effects: Vec<_> = [effect("look.cube")]
        .into_iter()
        .map(|effect| serde_json::from_value(effect).unwrap())
        .collect();
    let kept = lumit_core::preset::to_json("warm", &effects).unwrap();
    let grade = json!({ "slot": 2, "grade": kept, "picture": "cGljdHVyZQ==" });
    let mut crossed = grade.clone();
    for looking in [false, true] {
        let mut looking = looking.then_some(Looking {
            root: None,
            under: None,
            room: PATHS_MAY_TAKE,
        });
        scrub(&mut crossed, &Names::default(), &mut looking, "");
        assert_eq!(crossed, grade, "one with only names stays as it is");
    }
}

#[test]
fn a_saved_grade_too_large_to_share_goes_empty() {
    let nested = format!(
        "{{\"format\":1,\"name\":\"\",\"effects\":[],\"x\":[{}0]}}",
        "[],".repeat(1 << 16)
    );
    let mut grade = json!({ "slot": 1, "grade": nested });
    scrub(&mut grade, &Names::default(), &mut None, "");
    assert_eq!(grade["grade"], "");
}

#[test]
fn a_file_name_is_the_last_part_of_a_path() {
    for named in ["..", ".", "a/..", r"a\..", "", "a/"] {
        assert_eq!(file_name(named), "", "{named}");
    }
    assert_eq!(file_name("..a"), "..a");
}

#[test]
fn a_message_keeps_to_its_size_when_written_again() {
    let op = Op::Batch { ops: Vec::new() };
    let again = |most| cleaned(op.clone(), most, &Names::default(), None);
    assert_eq!(again(1 << 20).unwrap(), op);
    assert!(matches!(again(8), Err(ShareError::TooLarge { .. })));
}

#[test]
fn every_kind_of_edit_goes_by_name() {
    let folder = json!({ "kind": "custom", "folder": THEIR_PATHS[0] });
    let mut read_as_it_was = 0;
    for kind in 0..400 {
        for op in [
            json!({ "op_type": kind, "location": folder }),
            json!([kind, folder]),
        ] {
            let batch = json!({ "op_type": "Batch", "ops": [op] });
            let message = json!({ "Applied": { "peer": 1, "id": 1, "op": batch } });
            if let Ok(message) = read(&message) {
                assert!(!has_folder(&message), "{op}");
                read_as_it_was += 1;
            }
        }
    }
    assert!(read_as_it_was > 0, "another form reads too");
}

#[test]
fn a_clip_with_only_a_name_waits_to_be_linked() {
    let folder = std::env::temp_dir().join(format!("lumit-by-name-{}", Uuid::now_v7()));
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("mine.txt"), b"mine").unwrap();
    let print = lumit_project::fingerprint_path(&folder.join("mine.txt")).unwrap();
    let clip = |id: u128, fingerprint: Value| {
        let media = json!({ "relative_path": "mine.txt", "fingerprint": fingerprint });
        json!({ "Footage": { "id": Uuid::from_u128(id), "name": "clip", "media": media } })
    };
    let proxy = json!({ "media": { "relative_path": "mine.txt" }, "enabled": true });
    let mut said = serde_json::to_value(Document::new()).unwrap();
    said["items"] = json!([clip(1, Value::Null), clip(2, json!(print))]);
    said["proxies"] = json!({ Uuid::from_u128(2).to_string(): proxy });
    said["colour"] = json!({ "config": { "relative_path": "mine.txt" } });
    let welcome = json!({ "Welcome": { "you": 1, "heard": 0, "document": said, "people": [] } });
    let bytes = serde_json::to_vec(&welcome).unwrap();
    let decoded = decode(&bytes, &Names::default(), Some(&folder)).unwrap();
    let Message::Welcome { mut document, .. } = decoded else {
        panic!("a document");
    };
    let places = |document: &Document| {
        let clips = document.items.iter().filter_map(|item| match item {
            ProjectItem::Footage(clip) => Some(clip.media.absolute_path.is_empty()),
            _ => None,
        });
        let proxies = document.proxies.values();
        let proxies = proxies.map(|proxy| proxy.media.absolute_path.is_empty());
        let config = document.colour.config.iter();
        let config = config.map(|config| config.absolute_path.is_empty());
        clips.chain(proxies).chain(config).collect::<Vec<bool>>()
    };
    let only_the_one_it_is = [true, false, true, true];
    crate::local::settle(&mut document, None, Some(&folder));
    assert_eq!(places(&document), only_the_one_it_is);
    lumit_project::resolve_all_media(&mut document, &folder, &[]);
    assert_eq!(places(&document), only_the_one_it_is, "looked for again");

    let file = folder.join("cut.lum");
    lumit_project::save(&lumit_project::rebase_for_save(&document, &folder), &file).unwrap();
    let (mut reopened, _) = lumit_project::open(&file).unwrap();
    lumit_project::resolve_all_media(&mut reopened, &folder, &[]);
    assert_eq!(places(&reopened), only_the_one_it_is, "saved and opened");
    std::fs::remove_dir_all(&folder).unwrap();
}
