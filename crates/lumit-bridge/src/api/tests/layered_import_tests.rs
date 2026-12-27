//! Photoshop and Illustrator documents imported as comps of their layers.

use super::*;
#[cfg(feature = "media")]
use lumit_core::file_layer::AiPart;

// A Photoshop document comes in as a comp of its layers and a folder of layer
// items, in one undo step, and anything else is left to the footage import.
#[cfg(feature = "media")]
#[test]
fn a_photoshop_document_imports_as_a_comp_of_its_layers_in_one_undo_step() {
    use lumit_core::model::{BlendMode, EffectValue, LayerKind};
    use lumit_media::psd::fixture::{described, document, vector_mask, Layer, Value};

    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("poster.psd");
    let mut hat = Layer::solid("Hat", [8, 8, 16, 16], [0, 0, 255, 255]);
    hat.opacity = 128;
    hat.blend = *b"mul ";
    // At half Fill as well, behind a vector mask over the document's left
    // half that the file has not drawn into the layer.
    let half = [128, 0, 0, 0];
    let left = [(0.0, 0.0), (0.5, 0.0), (0.5, 1.0), (0.0, 1.0)];
    let mut outline = vector_mask(&left);
    let mut hole = vector_mask(&[(0.1, 0.1), (0.2, 0.1), (0.2, 0.2)]).1;
    hole[12..14].copy_from_slice(&(-1i16).to_be_bytes());
    outline.1.extend_from_slice(&hole[8..]);
    hat.blocks = vec![(*b"iOpa", half.to_vec()), outline];
    let mut props = Layer::group("Props", true);
    props.visible = false;
    // A drop shadow lit from 120 degrees, which is Photoshop's own default.
    let mut title = Layer::solid("Title", [4, 4, 12, 28], [255, 255, 255, 255]);
    let black = ["Rd  ", "Grn ", "Bl  "].map(|key| (key, Value::Number(0.0)));
    let shadow = Value::Object(vec![
        ("enab", Value::Switch(true)),
        ("Clr ", Value::Object(black.to_vec())),
        ("Opct", Value::Number(40.0)),
        ("lagl", Value::Number(120.0)),
    ]);
    title.blocks = vec![
        described(*b"lfx2", &[("DrSh", shadow)]),
        (*b"iOpa", half.to_vec()),
    ];
    // Threshold at 128 of 255, with a mask over the left half.
    let mut threshold = Layer::solid("Threshold", [0, 0, 0, 0], [0; 4]);
    threshold.blocks = vec![(*b"thrs", vec![0, 128, 0, 0])];
    threshold.mask = Some(([0, 0, 32, 16], 0, vec![255; 32 * 16]));
    // Bottom first, as the file lists them. "Empty" has no picture, "Sky" is
    // a fill layer, and "Brim" is a group inside "Props".
    let layers = [
        Layer::solid("Background", [0, 0, 32, 32], [255, 0, 0, 255]),
        Layer::group("</Layer group>", false),
        hat,
        Layer::group("</Layer group>", false),
        Layer::solid("Feather", [0, 0, 4, 4], [255, 255, 0, 255]),
        Layer::group("Brim", true),
        Layer::solid("Scarf", [0, 0, 8, 8], [0, 255, 0, 255]),
        props,
        Layer::solid("Empty", [0, 0, 0, 0], [0; 4]),
        Layer::fill("Sky", [0.0, 0.0, 255.0]),
        threshold,
        title,
    ];
    std::fs::write(&path, document(32, 32, 8, &layers)).expect("the fixture writes");

    let project = LumitBridgeState::new_project(None).expect("a new project");
    let snapshot = || {
        let state = project.state().expect("state");
        let state = state.read().expect("read");
        state.store.snapshot()
    };
    let before = snapshot().items.len();

    let left_out = project
        .import_layers(path.to_string_lossy().into_owned())
        .expect("the document imports");
    assert_eq!(left_out, Some(1), "the layer with no picture is counted");

    let doc = snapshot();
    let comp = doc
        .items
        .iter()
        .find_map(|i| match i {
            ProjectItem::Composition(c) if c.name == "poster" => Some(c),
            _ => None,
        })
        .expect("a comp named for the file");
    assert_eq!((comp.width, comp.height), (32, 32));
    let names: Vec<&str> = comp.layers.iter().map(|l| l.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "Title",
            "Threshold",
            "Threshold",
            "Sky",
            "Scarf",
            "Brim",
            "Hat",
            "Background"
        ],
        "top first"
    );

    // Each layer reads its own record of the file, by its place in the list.
    let picks: Vec<Option<u32>> = comp
        .layers
        .iter()
        .map(|l| match &l.kind {
            LayerKind::Footage { item } => match doc.item(*item) {
                Some(ProjectItem::Footage(f)) => f.source_layer.map(|l| l.place),
                _ => None,
            },
            _ => None,
        })
        .collect();
    assert_eq!(
        picks,
        [
            Some(11),
            None,
            Some(10),
            None,
            Some(6),
            None,
            Some(2),
            Some(0)
        ]
    );

    // An adjustment layer is an Adjustment layer carrying the nearest effect.
    // Its mask is the record read as a picture, on a hidden layer under it
    // that it takes as its matte.
    let (threshold, mask) = (&comp.layers[1], &comp.layers[2]);
    assert_eq!(threshold.kind, LayerKind::Adjustment);
    assert!(!threshold.switches.visible, "it arrives switched off");
    assert_eq!(threshold.matte.map(|m| m.layer), Some(mask.id));
    assert!(!mask.switches.visible);
    let [effect] = threshold.effects.as_slice() else {
        panic!("the adjustment carries one effect");
    };
    assert_eq!(effect.effect.match_name, "threshold");
    let level = effect.params.iter().find(|p| p.id == "level");
    let Some(EffectValue::Float(level)) = level.map(|p| &p.value) else {
        panic!("Threshold has a level");
    };
    assert!((level.value_at(0.0) - 50.2).abs() < 0.1, "128 of 255");

    let hat = &comp.layers[6];
    assert_eq!(hat.blend, BlendMode::Multiply);
    // Fill is one more opacity on a layer with no style: 128 of 255, twice.
    let opacity = hat.transform.opacity.value_at(0.0);
    assert!((opacity - 25.2).abs() < 0.1, "a quarter is {opacity}");
    // Its vector mask is a mask on the layer, in the document's pixels.
    let [mask, hole] = hat.masks.as_slice() else {
        panic!("the vector mask comes across");
    };
    let corners: Vec<(f64, f64)> = mask.path.vertices.iter().map(|v| v.pos).collect();
    assert_eq!(
        corners,
        [(0.0, 0.0), (16.0, 0.0), (16.0, 32.0), (0.0, 32.0)]
    );
    assert!(mask.path.closed && !mask.inverted);
    assert_eq!(hole.mode, lumit_core::mask::MaskMode::Difference);
    assert!(!hat.switches.visible, "a hidden group hides its members");
    assert!(comp.layers[0].switches.visible);

    assert_eq!(comp.groups.len(), 1);
    assert_eq!(comp.groups[0].name, "Props");
    let members: Vec<_> = comp.layers[4..7].iter().map(|l| l.id).collect();
    assert_eq!(comp.groups[0].members, members);

    // A group inside a group is a composition of its own, placed in the outer
    // group as a Precomp layer that lets its layers blend through.
    let brim = &comp.layers[5];
    let LayerKind::Precomp { comp: inner } = brim.kind else {
        panic!("the inner group is a Precomp layer");
    };
    assert!(brim.switches.collapse);
    let inner = doc.comp(inner).expect("the inner group's composition");
    let names: Vec<&str> = inner.layers.iter().map(|l| l.name.as_str()).collect();
    assert_eq!(names, ["Feather"]);

    // A fill layer is a Solid layer of its colour.
    let LayerKind::Solid { def } = comp.layers[3].kind else {
        panic!("the fill is a Solid layer");
    };
    let Some(ProjectItem::Solid(sky)) = doc.item(def) else {
        panic!("the fill has a solid");
    };
    assert_eq!(sky.colour.0, [0.0, 0.0, 1.0, 1.0]);

    // A layer style is the Lumit style of the same name. Light from 120
    // degrees throws a shadow at 150.
    let [shadow] = comp.layers[0].styles.as_slice() else {
        panic!("the title wears one style");
    };
    assert_eq!(shadow.effect.match_name, "style_drop_shadow");
    // Fill would fade the shadow with the picture, so a layer that wears a
    // style keeps its opacity.
    let opacity = comp.layers[0].transform.opacity.value_at(0.0);
    assert!(
        (opacity - 100.0).abs() < 0.1,
        "the title stays at {opacity}"
    );
    let row = |id: &str| match shadow.params.iter().find(|p| p.id == id) {
        Some(param) => match &param.value {
            EffectValue::Float(value) => value.value_at(0.0),
            _ => f64::NAN,
        },
        None => f64::NAN,
    };
    assert_eq!((row("opacity"), row("direction")), (40.0, 150.0));

    let folder = doc
        .items
        .iter()
        .find_map(|i| match i {
            ProjectItem::Folder(f) if f.name == "poster layers" => Some(f),
            _ => None,
        })
        .expect("a folder for the layer items");
    // Five pictures, the adjustment's mask, the fill's solid and the inner
    // group's composition.
    assert_eq!(folder.children.len(), 8);

    project.undo().expect("one import, one step");
    assert_eq!(snapshot().items.len(), before, "undo takes all of it back");

    // A document with one layer is a still, and a still is not a document.
    let flat = dir.path().join("flat.psd");
    let one = [Layer::solid("Background", [0, 0, 32, 32], [255, 0, 0, 255])];
    std::fs::write(&flat, document(32, 32, 8, &one)).expect("the fixture writes");
    for plain in [flat, dir.path().join("photo.png")] {
        let answer = project.import_layers(plain.to_string_lossy().into_owned());
        assert_eq!(answer.expect("no error"), None);
    }
    assert_eq!(snapshot().items.len(), before, "and nothing was added");

    // The adjustment kinds whose numbers are reshaped on the way in. Over two
    // pictures, bottom first: Photoshop's own Warming Filter (85), a green
    // curve turned upside down, a tinted Black and White, a Vibrance with a
    // Saturation, a negative Vibrance, which is left out, and a Colour
    // Balance.
    let adjust = |name: &str, block: ([u8; 4], Vec<u8>)| {
        let mut layer = Layer::solid(name, [0, 0, 0, 0], [0; 4]);
        layer.blocks = vec![block];
        layer
    };
    let words = |lead: &[u8], words: &[i16], tail: &[u8]| {
        let words = words.iter().flat_map(|w| w.to_be_bytes());
        [lead, &words.collect::<Vec<u8>>(), tail].concat()
    };
    let white = ["Rd  ", "Grn ", "Bl  "].map(|key| (key, Value::Number(255.0)));
    let grey = [
        ("Rd  ", Value::Number(-10.0)),
        ("Yllw", Value::Number(60.0)),
        ("Grn ", Value::Number(40.0)),
        ("Cyn ", Value::Number(60.0)),
        ("Bl  ", Value::Number(20.0)),
        ("Mgnt", Value::Number(80.0)),
        ("useTint", Value::Switch(true)),
        ("tintColor", Value::Object(white.to_vec())),
    ];
    let vibrance = |vibrance: f64| {
        let items = [("vibrance", vibrance), ("Strt", -20.0)].map(|(k, v)| (k, Value::Number(v)));
        described(*b"vibA", &items)
    };
    let curve = words(&[0], &[1, 0, 4, 2, 255, 0, 0, 255], &[0]);
    let balance = words(&[], &[0, 0, 0, 100, 0, -100, 0, 0, 100], &[1, 0, 0, 0]);
    // The older layout, in Lab: 67.06, 32 and 120, then 25 per cent.
    let glass = words(&[], &[2, 7, 6706, 3200, 12000, 0, 0, 25], &[1, 0, 0, 0]);
    let layers = [
        Layer::solid("Background", [0, 0, 32, 32], [255, 0, 0, 255]),
        Layer::solid("Hat", [8, 8, 16, 16], [0, 0, 255, 255]),
        adjust("Glass", (*b"phfl", glass)),
        adjust("Curves", (*b"curv", curve)),
        adjust("Grey", described(*b"blwh", &grey)),
        adjust("Vibrance", vibrance(30.0)),
        adjust("Faded", vibrance(-30.0)),
        adjust("Balance", (*b"blnc", balance)),
    ];
    let grade = dir.path().join("grade.psd");
    std::fs::write(&grade, document(32, 32, 8, &layers)).expect("the fixture writes");
    let left_out = project.import_layers(grade.to_string_lossy().into_owned());
    assert_eq!(left_out.expect("the document imports"), Some(1));
    let doc = snapshot();
    let comp = doc
        .items
        .iter()
        .find_map(|i| match i {
            ProjectItem::Composition(c) if c.name == "grade" => Some(c),
            _ => None,
        })
        .expect("a comp named for the file");
    let carried: Vec<Vec<&str>> = comp
        .layers
        .iter()
        .map(|l| l.effects.iter().map(|e| &*e.effect.match_name).collect())
        .collect();
    assert_eq!(
        carried,
        [
            vec!["colour_balance"],
            vec!["vibrancy", "saturation"],
            vec!["black_and_white"],
            vec!["srgb_curve", "curves", "srgb_curve"],
            vec!["photo_filter"],
            vec![],
            vec![]
        ]
    );
    let row = |layer: usize, effect: usize, id: &str| -> Vec<f64> {
        let params = &comp.layers[layer].effects[effect].params;
        match params.iter().find(|p| p.id == id).map(|p| &p.value) {
            Some(EffectValue::Float(v)) => vec![v.value_at(0.0)],
            Some(EffectValue::Colour(c)) => c.iter().map(|v| v.value_at(0.0)).collect(),
            Some(EffectValue::Bool(on)) => vec![f64::from(u8::from(*on))],
            Some(EffectValue::Curve(points)) => {
                points.iter().flatten().map(|v| f64::from(*v)).collect()
            }
            _ => Vec::new(),
        }
    };
    assert_eq!(
        row(3, 1, "green"),
        [0.0, 1.0, 1.0, 0.0],
        "input, then output"
    );
    assert_eq!(row(3, 1, "master"), [0.0, 0.0, 1.0, 1.0]);
    assert_eq!(
        (row(2, 0, "reds"), row(2, 0, "tint")),
        (vec![-10.0], vec![1.0])
    );
    assert_eq!(row(2, 0, "tint_colour"), [1.0; 4]);
    assert_eq!(
        (row(1, 0, "amount"), row(1, 1, "saturation")),
        (vec![30.0], vec![80.0])
    );
    assert_eq!(row(0, 0, "lift"), [0.0, 0.0, 0.0, 1.0]);
    assert_eq!(
        row(0, 0, "gamma"),
        [2.0, 1.0, 0.5, 1.0],
        "a stop a full slider"
    );
    assert_eq!(row(0, 0, "gain"), [1.0, 1.0, 2.0, 1.0]);
    // That filter is the orange Photoshop shows as 236, 138, 0.
    let glass = row(4, 0, "colour");
    assert!((glass[0] - 0.84).abs() < 0.01 && (glass[1] - 0.255).abs() < 0.01);
    assert_eq!((glass[2], row(4, 0, "density")), (0.0, vec![25.0]));
    assert_eq!(row(4, 0, "preserve_luminosity"), [1.0]);
}

#[cfg(feature = "media")]
#[test]
fn a_layer_clipped_to_a_group_takes_the_group_as_its_matte() {
    use lumit_core::model::{BlendMode, EffectValue, LayerKind};
    use lumit_media::psd::fixture::{described, document, Layer, Value};

    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("card.psd");
    let mut text = Layer::solid("Text", [0, 0, 8, 8], [255, 255, 255, 255]);
    text.clipped = true;
    let overlay = |on: bool| {
        let red = [("Rd  ", 255.0), ("Grn ", 0.0), ("Bl  ", 0.0)];
        Value::Object(vec![
            ("enab", Value::Switch(on)),
            ("Md  ", Value::Code("multiply")),
            (
                "Clr ",
                Value::Object(red.map(|(k, v)| (k, Value::Number(v))).to_vec()),
            ),
        ])
    };
    let listed = Value::Object(vec![("0", overlay(false)), ("1", overlay(true))]);
    let mut card = Layer::group("Card", true);
    card.blocks = vec![described(*b"lfxs", &[("solidFillMulti", listed)])];
    let layers = [
        Layer::solid("Background", [0, 0, 16, 16], [255, 0, 0, 255]),
        Layer::group("</Layer group>", false),
        Layer::solid("Shape", [4, 4, 12, 12], [0, 0, 255, 255]),
        card,
        text,
    ];
    std::fs::write(&path, document(16, 16, 8, &layers)).expect("the fixture writes");

    let project = LumitBridgeState::new_project(None).expect("a new project");
    project
        .import_layers(path.to_string_lossy().into_owned())
        .expect("the document imports");
    let state = project.state().expect("state");
    let doc = state.read().expect("read").store.snapshot();
    let comp = doc
        .items
        .iter()
        .find_map(|i| match i {
            ProjectItem::Composition(c) if c.name == "card" => Some(c),
            _ => None,
        })
        .expect("a comp named for the file");
    let [text, card, _] = comp.layers.as_slice() else {
        panic!("three layers");
    };
    assert!(matches!(card.kind, LayerKind::Precomp { .. }));
    assert!(comp.groups.is_empty());
    assert_eq!(text.matte.map(|m| m.layer), Some(card.id));
    let [style] = card.styles.as_slice() else {
        panic!("the group keeps its style");
    };
    assert_eq!(style.effect.match_name, "style_colour_overlay");
    let blend = lumit_core::fx::schema::BLEND_PARAM;
    let Some(EffectValue::Choice(blend)) = style
        .params
        .iter()
        .find(|p| p.id == blend)
        .map(|p| &p.value)
    else {
        panic!("the overlay blends");
    };
    assert_eq!(BlendMode::ALL[*blend as usize], BlendMode::Multiply);
}

#[cfg(feature = "media")]
#[test]
fn a_clipped_layer_takes_its_base_as_its_matte_and_reads_whole() {
    use lumit_core::model::{FootageItem, LayerKind};
    use lumit_media::psd::fixture::{document, Layer};

    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("badge.psd");
    let mut text = Layer::solid("Text", [0, 0, 8, 8], [255, 255, 255, 255]);
    text.clipped = true;
    let mut base = Layer::solid("Shape", [4, 4, 8, 8], [0, 0, 255, 255]);
    base.visible = false;
    let layers = [base, text];
    std::fs::write(&path, document(8, 8, 8, &layers)).expect("the fixture writes");

    let project = LumitBridgeState::new_project(None).expect("a new project");
    project
        .import_layers(path.to_string_lossy().into_owned())
        .expect("the document imports");
    let state = project.state().expect("state");
    let doc = state.read().expect("read").store.snapshot();
    let comp = doc
        .items
        .iter()
        .find_map(|i| match i {
            ProjectItem::Composition(c) if c.name == "badge" => Some(c),
            _ => None,
        })
        .expect("a comp named for the file");
    let [text, shape] = comp.layers.as_slice() else {
        panic!("two layers");
    };
    assert_eq!(text.matte.map(|m| m.layer), Some(shape.id));
    assert!(!text.switches.visible, "its base is hidden");
    let Some(ProjectItem::Footage(item)) = (match text.kind {
        LayerKind::Footage { item } => doc.item(item),
        _ => None,
    }) else {
        panic!("the text is footage");
    };
    let saved = serde_json::to_string(item).expect("the item saves");
    let back: FootageItem = serde_json::from_str(&saved).expect("the item loads");
    let layer = back.source_layer.expect("a file layer");
    let frame = lumit_media::psd::read_layer(&path, (layer.place, layer.id, layer.matted), None)
        .expect("the layer reads");
    assert_eq!(frame.rgba[3], 255, "the matte clips it, not its picture");
    let layer = crate::api::layer::LayerReference::new(project.id, comp.id, text.id);
    let mut matte = layer.get_info().expect("info").matte.expect("a matte");
    matte.inverted = true;
    layer.set_matte(Some(matte)).expect("inverted");
    let now = layer.item().expect("the layer").matte.expect("a matte");
    assert_eq!(now.source, text.matte.expect("a matte").source);
}

// An Illustrator document comes in the same way: a comp the artboard's size
// with a layer for each top-level layer, top first, and a hidden layer hidden.
// One with a single layer is footage, and is still read by its own reader.
#[cfg(feature = "media")]
#[test]
fn an_illustrator_document_imports_as_a_comp_of_its_layers() {
    use lumit_core::model::LayerKind;
    use lumit_media::ai::fixture::{artboards, document, Layer};

    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("logo.ai");
    let mut guide = Layer::solid("Guide", [0, 0, 4, 4], [0, 255, 0]);
    guide.visible = false;
    let layers = [
        Layer::solid("Background", [0, 0, 32, 48], [255, 0, 0]),
        Layer::solid("Mark", [8, 8, 16, 16], [0, 0, 255]),
        guide,
    ];
    std::fs::write(&path, document(48, 32, &layers)).expect("the fixture writes");

    let project = LumitBridgeState::new_project(None).expect("a new project");
    let snapshot = || {
        let state = project.state().expect("state");
        let state = state.read().expect("read");
        state.store.snapshot()
    };
    let before = snapshot().items.len();

    let left_out = project
        .import_layers(path.to_string_lossy().into_owned())
        .expect("the document imports");
    assert_eq!(left_out, Some(0));

    let doc = snapshot();
    let comp = doc
        .items
        .iter()
        .find_map(|i| match i {
            ProjectItem::Composition(c) if c.name == "logo" => Some(c),
            _ => None,
        })
        .expect("a comp named for the file");
    assert_eq!((comp.width, comp.height), (48, 32));
    let layers: Vec<(&str, bool, Option<u32>)> = comp
        .layers
        .iter()
        .map(|l| {
            let pick = match &l.kind {
                LayerKind::Footage { item } => match doc.item(*item) {
                    Some(ProjectItem::Footage(f)) => f.source_layer.map(|l| l.place),
                    _ => None,
                },
                _ => None,
            };
            (l.name.as_str(), l.switches.visible, pick)
        })
        .collect();
    assert_eq!(
        layers,
        [
            ("Guide", false, Some(2)),
            ("Mark", true, Some(1)),
            ("Background", true, Some(0))
        ],
        "top first, each reading its own layer of the file"
    );
    assert!(doc.items.iter().any(|i| match i {
        ProjectItem::Folder(f) => f.name == "logo layers" && f.children.len() == 3,
        _ => false,
    }));

    project.undo().expect("one import, one step");
    assert_eq!(snapshot().items.len(), before, "undo takes all of it back");

    // One layer is a picture, not a document. ffmpeg can't open it, so the
    // footage item it becomes has to probe through the file's own reader.
    let flat = dir.path().join("flat.ai");
    let one = [Layer::solid("Layer 1", [0, 0, 32, 48], [255, 0, 0])];
    std::fs::write(&flat, document(48, 32, &one)).expect("the fixture writes");
    let answer = project.import_layers(flat.to_string_lossy().into_owned());
    assert_eq!(answer.expect("no error"), None);
    let probe = crate::probe::ensure_probed(flat.as_path()).expect("the document probes");
    let video = probe.video.as_ref().expect("a picture");
    assert_eq!((video.width, video.height), (48, 32));

    let cards = dir.path().join("cards.ai");
    let back = [Layer::solid("Back", [0, 0, 32, 48], [255, 0, 0])];
    let dot = [Layer::solid("Dot", [0, 0, 4, 4], [0, 0, 255])];
    let boards = artboards(&[(48, 32, &back), (16, 24, &dot)]);
    std::fs::write(&cards, boards).expect("the fixture writes");
    project
        .import_layers(cards.to_string_lossy().into_owned())
        .expect("the document imports");
    let doc = snapshot();
    let artboard = |layer: &lumit_core::model::Layer| match &layer.kind {
        LayerKind::Footage { item } => match doc.item(*item) {
            Some(ProjectItem::Footage(f)) => f.source_layer.map(|l| l.artboard),
            _ => None,
        },
        _ => None,
    };
    let comps: Vec<(&str, u32, u32, Option<u32>)> = doc
        .items
        .iter()
        .filter_map(|i| match i {
            ProjectItem::Composition(c) if c.name.starts_with("cards") => {
                let read = c.layers.first().and_then(artboard);
                Some((c.name.as_str(), c.width, c.height, read))
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        comps,
        [
            ("cards artboard 1", 48, 32, Some(0)),
            ("cards artboard 2", 16, 24, Some(1))
        ]
    );
    assert!(doc.items.iter().any(|i| match i {
        ProjectItem::Folder(f) => f.name == "cards" && f.children.len() == 4,
        _ => false,
    }));
    let second = lumit_media::sequence::MediaSource {
        path: cards,
        source_layer: Some(lumit_core::file_layer::FileLayer {
            artboard: 1,
            ..Default::default()
        }),
        ..Default::default()
    };
    let probe = crate::probe::ensure_probed(&second).expect("the artboard probes");
    let video = probe.video.as_ref().expect("a picture");
    assert_eq!((video.width, video.height), (16, 24));
}

#[cfg(feature = "media")]
#[test]
fn an_illustrator_layer_of_two_blend_modes_comes_in_as_a_layer_for_each() {
    use lumit_core::model::{BlendMode, LayerKind};
    use lumit_media::ai::fixture::{document, Layer};

    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("badge.ai");
    let mut shine = Layer::solid("Shine", [8, 8, 16, 16], [0, 0, 255]);
    shine.screen = true;
    let layers = [
        Layer::solid("Background", [0, 0, 32, 48], [255, 0, 0]),
        shine,
    ];
    std::fs::write(&path, document(48, 32, &layers)).expect("the fixture writes");

    let project = LumitBridgeState::new_project(None).expect("a new project");
    project
        .import_layers(path.to_string_lossy().into_owned())
        .expect("the document imports");
    let state = project.state().expect("state");
    let state = state.read().expect("read");
    let doc = state.store.snapshot();
    let comp = doc
        .items
        .iter()
        .find_map(|i| match i {
            ProjectItem::Composition(c) if c.name == "badge" => Some(c),
            _ => None,
        })
        .expect("a comp named for the file");
    type Read<'a> = (&'a str, BlendMode, Option<(u32, Option<AiPart>)>);
    let layers: Vec<Read> = comp
        .layers
        .iter()
        .map(|l| {
            let pick = match &l.kind {
                LayerKind::Footage { item } => match doc.item(*item) {
                    Some(ProjectItem::Footage(f)) => f.source_layer.map(|l| (l.place, l.ai)),
                    _ => None,
                },
                _ => None,
            };
            (l.name.as_str(), l.blend, pick)
        })
        .collect();
    assert_eq!(
        layers,
        [
            (
                "Shine 2",
                BlendMode::Screen,
                Some((1, Some(AiPart::BlendRun(1))))
            ),
            (
                "Shine 1",
                BlendMode::Normal,
                Some((1, Some(AiPart::BlendRun(0))))
            ),
            ("Background", BlendMode::Normal, Some((0, None))),
        ]
    );
}

#[cfg(feature = "media")]
fn figure_document(dir: &std::path::Path) -> std::path::PathBuf {
    use lumit_media::ai::fixture::{document, Layer, Sublayer};
    let sub = |name: &str, rect, colour, visible| Sublayer {
        name: name.to_owned(),
        rect,
        colour,
        visible,
    };
    let mut figure = Layer::solid("Figure", [0, 0, 8, 8], [255, 0, 0]);
    figure.sublayers = vec![
        sub("Body", [8, 16, 24, 40], [0, 0, 255], true),
        sub("Hat", [2, 20, 6, 30], [0, 255, 0], false),
    ];
    let layers = [Layer::solid("Back", [0, 0, 32, 48], [255, 0, 0]), figure];
    let path = dir.join("figure.ai");
    std::fs::write(&path, document(48, 32, &layers)).expect("the fixture writes");
    path
}

#[cfg(feature = "media")]
fn imported_as(
    how: crate::api::project::BridgeAiImport,
) -> (
    std::sync::Arc<lumit_core::model::Document>,
    tempfile::TempDir,
) {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = figure_document(dir.path());
    let project = LumitBridgeState::new_project(None).expect("a new project");
    let done = project
        .import_while(
            vec![path.to_string_lossy().into_owned()],
            Vec::new(),
            None,
            how,
            &mut |_, _| true,
        )
        .expect("the document imports");
    assert!(!done.cancelled);
    let state = project.state().expect("state");
    let state = state.read().expect("read");
    (state.store.snapshot(), dir)
}

#[cfg(feature = "media")]
fn comp_named<'a>(
    doc: &'a lumit_core::model::Document,
    name: &str,
) -> &'a lumit_core::model::Composition {
    doc.items
        .iter()
        .find_map(|i| match i {
            ProjectItem::Composition(c) if c.name == name => Some(c),
            _ => None,
        })
        .expect("the comp")
}

#[cfg(feature = "media")]
#[test]
fn an_illustrator_layer_comes_in_as_a_comp_of_its_sublayers() {
    use crate::api::project::BridgeAiImport;
    type Way = (BridgeAiImport, fn(u32) -> AiPart);
    let ways: [Way; 2] = [
        (
            BridgeAiImport::LayersAndSublayers,
            lumit_media::ai::sublayer_piece,
        ),
        (
            BridgeAiImport::LayersSublayersAndGroups,
            lumit_media::ai::piece,
        ),
    ];
    for (how, run_of) in ways {
        comes_in_as_a_comp_of_its_sublayers(how, run_of);
    }
}

#[cfg(feature = "media")]
fn comes_in_as_a_comp_of_its_sublayers(
    how: crate::api::project::BridgeAiImport,
    run_of: fn(u32) -> AiPart,
) {
    use lumit_core::model::LayerKind;
    let (doc, _dir) = imported_as(how);
    let main = comp_named(&doc, "figure");
    let top: Vec<(&str, bool)> = main
        .layers
        .iter()
        .map(|l| (l.name.as_str(), matches!(l.kind, LayerKind::Precomp { .. })))
        .collect();
    assert_eq!(top, [("Figure", true), ("Back", false)]);
    assert!(main.layers[0].switches.collapse);

    let inner = comp_named(&doc, "Figure");
    assert_eq!((inner.width, inner.height), (48, 32));
    type Read<'a> = (&'a str, bool, Option<(u32, Option<AiPart>)>);
    let layers: Vec<Read> = inner
        .layers
        .iter()
        .map(|l| {
            let pick = match &l.kind {
                LayerKind::Footage { item } => match doc.item(*item) {
                    Some(ProjectItem::Footage(f)) => f.source_layer.map(|l| (l.place, l.ai)),
                    _ => None,
                },
                _ => None,
            };
            (l.name.as_str(), l.switches.visible, pick)
        })
        .collect();
    let piece = |n| Some((1, Some(run_of(n))));
    assert_eq!(
        layers,
        [
            ("Hat", false, piece(2)),
            ("Body", true, piece(1)),
            ("Figure", true, piece(0)),
        ],
        "top first, the switched-off sublayer switched off"
    );

    for layer in &inner.layers {
        let LayerKind::Footage { item } = &layer.kind else {
            panic!("a piece is footage");
        };
        let Some(ProjectItem::Footage(footage)) = doc.item(*item) else {
            panic!("a piece is footage");
        };
        let path = std::path::Path::new(&footage.media.absolute_path);
        let (index, run) = footage
            .source_layer
            .and_then(|l| Some((l.place, l.ai?)))
            .unwrap();
        let [left, top, width, height] = lumit_media::ai::piece_box(path, 0, index, run).unwrap();
        assert!(
            width < 48 || height < 32,
            "{} is cut to its box",
            layer.name
        );
        let frame = lumit_media::ai::read_layer(path, 0, Some(index), Some(run), None).unwrap();
        assert_eq!((frame.width, frame.height), (width, height));
        let anchor = (
            layer.transform.anchor_x.value_at(0.0),
            layer.transform.anchor_y.value_at(0.0),
        );
        assert_eq!(anchor, (24.0 - f64::from(left), 16.0 - f64::from(top)));
    }
}

#[cfg(feature = "media")]
#[test]
fn an_illustrator_layer_comes_in_whole_by_default() {
    use crate::api::project::BridgeAiImport;
    let (doc, _dir) = imported_as(BridgeAiImport::Layers);
    let names: Vec<&str> = comp_named(&doc, "figure")
        .layers
        .iter()
        .map(|l| l.name.as_str())
        .collect();
    assert_eq!(names, ["Figure", "Back"]);
    assert!(!doc
        .items
        .iter()
        .any(|i| matches!(i, ProjectItem::Composition(c) if c.name == "Figure")));
}

#[cfg(feature = "media")]
#[test]
fn an_illustrator_document_comes_in_as_shape_layers() {
    use crate::api::project::BridgeAiImport;
    use lumit_core::model::LayerKind;
    let (doc, _dir) = imported_as(BridgeAiImport::Shapes);
    let listed = |comp: &lumit_core::model::Composition| -> Vec<(String, bool, bool)> {
        comp.layers
            .iter()
            .map(|l| {
                let precomp = matches!(l.kind, LayerKind::Precomp { .. });
                (l.name.clone(), precomp, l.switches.visible)
            })
            .collect()
    };
    let owned = |list: &[(&str, bool, bool)]| -> Vec<(String, bool, bool)> {
        list.iter()
            .map(|(n, p, v)| ((*n).to_owned(), *p, *v))
            .collect()
    };
    let main = comp_named(&doc, "figure");
    assert_eq!(
        listed(main),
        owned(&[("Figure", true, true), ("Back", true, true)])
    );
    assert_eq!(
        listed(comp_named(&doc, "Back")),
        owned(&[("Path 1", false, true)])
    );
    assert_eq!(
        listed(comp_named(&doc, "Figure")),
        owned(&[
            ("Hat", true, false),
            ("Body", true, true),
            ("Path 1", false, true)
        ]),
        "top first, the switched-off sublayer switched off"
    );
    let body = comp_named(&doc, "Body")
        .layers
        .first()
        .expect("the Body comp's path");
    assert_eq!(body.name, "Path 1");
    let LayerKind::Shape { contents } = &body.kind else {
        panic!("a shape layer");
    };
    let bounds = lumit_core::shape::contents_bounds(contents, 0.0).expect("art");
    assert_eq!(bounds, (16.0, 8.0, 40.0, 24.0), "in the artboard's pixels");
    let anchor = (
        body.transform.anchor_x.value_at(0.0),
        body.transform.anchor_y.value_at(0.0),
    );
    assert_eq!(anchor, (24.0 - 16.0, 16.0 - 8.0));
    assert!(
        !doc.items
            .iter()
            .any(|i| matches!(i, ProjectItem::Footage(_))),
        "no footage to read"
    );
}

#[cfg(feature = "media")]
#[test]
fn a_cancelled_import_leaves_the_project_as_it_was() {
    use lumit_media::psd::fixture::{document, Layer};

    let dir = tempfile::tempdir().expect("temp dir");
    let layers = [
        Layer::solid("Background", [0, 0, 32, 32], [255, 0, 0, 255]),
        Layer::solid("Hat", [8, 8, 16, 16], [0, 0, 255, 255]),
    ];
    let paths: Vec<String> = ["one.psd", "two.psd"]
        .into_iter()
        .map(|name| {
            let path = dir.path().join(name);
            std::fs::write(&path, document(32, 32, 8, &layers)).expect("the fixture writes");
            path.to_string_lossy().into_owned()
        })
        .collect();

    let project = LumitBridgeState::new_project(None).expect("a new project");
    let snapshot = || {
        let state = project.state().expect("state");
        let state = state.read().expect("read");
        state.store.snapshot()
    };
    let before = snapshot();

    for stop_at in [1, 2] {
        let ended = project
            .import_while(
                paths.clone(),
                Vec::new(),
                None,
                crate::api::project::BridgeAiImport::Layers,
                &mut |read, _| read < stop_at,
            )
            .expect("a cancel is not an error");
        assert!(ended.cancelled);
        assert!(
            std::sync::Arc::ptr_eq(&before, &snapshot()),
            "nothing was committed"
        );
        assert!(!project.history().expect("history").can_undo);
    }

    let ended = project
        .import_while(
            paths,
            vec!["Shoot/Art".into(), String::new()],
            None,
            crate::api::project::BridgeAiImport::Layers,
            &mut |_, _| true,
        )
        .expect("the files import");
    assert!(!ended.cancelled);
    let filed = snapshot();
    let folder = filed.items.iter().find_map(|item| match item {
        ProjectItem::Folder(folder) if folder.name == "Art" => Some(&folder.children),
        _ => None,
    });
    assert_eq!(folder.map(Vec::len), Some(1), "its layers' folder");
    project.undo().expect("one import, one step");
    assert_eq!(snapshot().items.len(), before.items.len());
    assert!(!project.history().expect("history").can_undo);
}
