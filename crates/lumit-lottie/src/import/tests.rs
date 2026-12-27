#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::Path;

use lumit_core::anim::{evaluate, Animation, Keyframe, SideInterp};
use lumit_core::model::{Composition, EffectValue, LayerKind, MatteChannel, ProjectItem};
use lumit_core::shape::modifier::ShapeEntry;
use lumit_core::time::Rational;
use serde_json::{json, Value};

use super::import;

/// A small deterministic generator, so the cases are the same every run.
struct Lcg(u64);
impl Lcg {
    fn next(&mut self) -> f64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        ((self.0 >> 11) as f64) / ((1u64 << 53) as f64)
    }
}

fn main_comp(items: &[ProjectItem]) -> &Composition {
    match items.first() {
        Some(ProjectItem::Composition(c)) => c,
        _ => panic!("the main comp comes first"),
    }
}

/// The whole promise of the key maths, both ways: Lumit keys written as a
/// Lottie's keyframes, read back in, evaluate as the keys did, for eased,
/// straight, held, automatic and bumped spans alike. Two layers in three
/// start late, and their keys are written in the comp's frames, as a Lottie
/// has them, so they must land on the layer's own clock.
#[test]
fn eased_keys_come_back_as_they_went_out() {
    let fps = 30.0;
    let mut rng = Lcg(11);
    let mut cases: Vec<Vec<Keyframe>> = Vec::new();
    let mut layers = Vec::new();
    for case in 0..120 {
        let n = 2 + (rng.next() * 5.0) as usize;
        let mut t = 0.0;
        let keys: Vec<Keyframe> = (0..n)
            .map(|i| {
                t += 0.1 + (rng.next() * 2.0 * 1000.0).round() / 1000.0;
                let v = if case % 4 == 0 && i % 2 == 0 {
                    10.0
                } else {
                    (rng.next() - 0.5) * 400.0
                };
                let mut side = || {
                    let r = rng.next();
                    match (r * 6.0) as u32 {
                        0 => SideInterp::Linear,
                        1 => SideInterp::Hold,
                        2 => SideInterp::Auto {
                            clamped: r > 0.4,
                            speed: 0.0,
                            influence: 0.2 + r * 0.5,
                        },
                        _ => SideInterp::Bezier {
                            speed: (rng.next() - 0.5) * 300.0,
                            influence: 0.01 + rng.next() * 0.99,
                        },
                    }
                };
                let (interp_in, interp_out) = (side(), side());
                Keyframe {
                    time: Rational::new((t * 1000.0_f64).round() as i64, 1000).unwrap(),
                    value: v,
                    interp_in,
                    interp_out,
                }
            })
            .collect();
        let track = crate::keys::track(&[crate::keys::curve(&keys)]).unwrap();
        let st = f64::from(case % 3) * 7.5;
        let k: Vec<Value> = track
            .keys
            .iter()
            .map(|key| {
                let mut out = json!({"t": key.seconds * fps + st, "s": key.value});
                if key.hold {
                    out["h"] = json!(1);
                } else if let (Some(o), Some(i)) = (key.out.first(), key.inn.first()) {
                    out["o"] = json!({"x": [o[0]], "y": [o[1]]});
                    out["i"] = json!({"x": [i[0]], "y": [i[1]]});
                }
                out
            })
            .collect();
        layers.push(json!({
            "ty": 3, "ind": case + 1, "ip": 0, "op": 600, "st": st,
            "ks": {"r": {"a": 1, "k": k}}
        }));
        cases.push(keys);
    }
    let file =
        json!({"v": "5.12.2", "fr": fps, "ip": 0, "op": 600, "w": 100, "h": 100, "layers": layers});
    let imported = import(file.to_string().as_bytes(), Path::new("keys.json")).unwrap();
    let comp = main_comp(&imported.items);
    for (n, (keys, layer)) in cases.iter().zip(&comp.layers).enumerate() {
        let st = (n % 3) as f64 * 7.5 / fps;
        assert!((layer.start_offset.0.to_f64() - st).abs() < 1e-12);
        let (t0, t1) = (keys[0].time.to_f64(), keys[keys.len() - 1].time.to_f64());
        for s in 0..=300 {
            let at = t0 - 0.5 + (t1 - t0 + 1.0) * f64::from(s) / 300.0;
            let want = evaluate(keys, at).unwrap();
            let got = layer.transform.rotation.value_at(at);
            assert!(
                (want - got).abs() <= 1e-6 * (1.0 + want.abs()),
                "{}: at {at} Lumit {want} imported {got}",
                layer.name
            );
        }
    }
}

#[test]
fn a_small_lottie_lands_where_it_should() {
    let png = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";
    let rect = json!({"ty": "gr", "it": [
        {"ty": "rc", "p": {"a": 0, "k": [0, 0]}, "s": {"a": 0, "k": [20, 10]}, "r": {"a": 0, "k": 0}},
        {"ty": "fl", "c": {"a": 0, "k": [1, 0, 0, 1]}, "o": {"a": 0, "k": 50}, "r": 1},
        {"ty": "tr", "p": {"a": 0, "k": [10, 5]}, "a": {"a": 0, "k": [0, 0]}, "s": {"a": 0, "k": [100, 100]},
         "r": {"a": 0, "k": 0}, "o": {"a": 0, "k": 100}}
    ]});
    let square = |half: f64, turn: f64| {
        let v: Vec<[f64; 2]> = [[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]]
            .iter()
            .map(|[x, y]| [x * half, y * half * turn])
            .collect();
        let flat = vec![[0.0f64; 2]; 4];
        json!({"ty": "sh", "ks": {"a": 0, "k": {"c": true, "v": v, "i": flat, "o": flat}}})
    };
    let matte = json!({"ty": 4, "ind": 1, "nm": "Matte", "td": 1, "ip": 0, "op": 60, "st": 0, "ks": {},
        "shapes": [square(10.0, -1.0), square(25.0, 1.0),
                   {"ty": "fl", "c": {"a": 0, "k": [1, 1, 1, 1]}, "o": {"a": 0, "k": 100}, "r": 1}]});
    let position = json!({"a": 1, "k": [
        {"t": 0, "s": [0, 0], "e": [100, 50], "o": {"x": 0.3, "y": 0}, "i": {"x": 0.7, "y": 1}},
        {"t": 30}
    ]});
    let retime = json!({"a": 1, "k": [
        {"t": 0, "s": [0], "o": {"x": [0], "y": [0]}, "i": {"x": [1], "y": [1]}},
        {"t": 30, "s": [2]}
    ]});
    let mask = json!({"mode": "s", "inv": false, "o": {"a": 0, "k": 50}, "x": {"a": 0, "k": 0},
        "pt": {"a": 0, "k": {"c": true, "v": [[0, 0], [10, 0], [10, 10]],
                             "i": [[0, 0], [0, 0], [0, 0]], "o": [[0, 0], [0, 0], [0, 0]]}}});
    let pre = json!({"ty": 0, "ind": 2, "nm": "Pre", "refId": "pre", "tt": 1, "tp": 1, "w": 200, "h": 100,
        "ip": 0, "op": 60, "st": 0, "ks": {"p": position}, "tm": retime,
        "hasMask": true, "masksProperties": [mask]});
    let picture = json!({"ty": 2, "ind": 3, "nm": "Picture", "refId": "img", "parent": 2,
        "ip": 0, "op": 60, "st": 0, "ks": {}});
    let inner = json!({"ty": 4, "ind": 1, "ip": 0, "op": 90, "st": 0, "ks": {}, "shapes": [rect]});
    let assets = json!([
        {"id": "img", "w": 1, "h": 1, "u": "", "p": format!("data:image/png;base64,{png}"), "e": 1},
        {"id": "pre", "nm": "Inner", "layers": [inner]}
    ]);
    let file = json!({
        "v": "5.7.4", "fr": 30, "ip": 0, "op": 60.0003, "w": 200, "h": 100, "nm": "Main",
        "assets": assets, "layers": [matte, pre, picture]
    });
    let source = Path::new("C:/somewhere/logo.json");
    let imported = import(file.to_string().as_bytes(), source).unwrap();
    let comp = main_comp(&imported.items);
    assert_eq!(imported.main, comp.id);
    assert_eq!(imported.layers, 4);
    assert_eq!(comp.duration.0.to_f64(), 2.0);
    let [matte, pre, picture] = &comp.layers[..] else {
        panic!("three layers, got {}", comp.layers.len());
    };

    assert!(!matte.switches.visible);
    let LayerKind::Shape { contents } = &matte.kind else {
        panic!("a shape layer");
    };
    let runs: Vec<(usize, u32)> = lumit_core::shape::modifier::items(contents)
        .iter()
        .map(|i| (i.path.vertices.len(), i.combine))
        .collect();
    assert_eq!(runs.len(), 2);
    let outline = lumit_core::shape::modifier::items(contents)[0]
        .path
        .vertices[0]
        .pos;
    assert_eq!((outline, runs[0].1, runs[1].1), ((-25.0, -25.0), 0, 2));
    let m = pre.matte.unwrap();
    assert_eq!(
        (m.layer, m.channel, m.inverted),
        (matte.id, MatteChannel::Alpha, false)
    );

    let x = pre.transform.position_x.value_at(0.25);
    assert!(x > 0.0 && x < 20.0, "position x {x}");
    assert!((pre.transform.position_x.value_at(0.5) - 50.0).abs() < 1e-6);
    assert!((pre.transform.position_x.value_at(1.0) - 100.0).abs() < 1e-9);

    let retime = pre.retime.as_ref().unwrap();
    assert!((retime.value_at(0.5) - 1.0).abs() < 1e-9);

    let mask = &pre.masks[0];
    assert_eq!(mask.mode, lumit_core::mask::MaskMode::Subtract);
    assert!((mask.opacity.value_at(0.0) - 50.0).abs() < 1e-9);
    assert_eq!(mask.path.vertices.len(), 3);

    assert_eq!(picture.parent, Some(pre.id));
    let LayerKind::Footage { item } = picture.kind else {
        panic!("a footage layer");
    };
    let (file, bytes) = &imported.files[0];
    assert_eq!(
        file,
        &Path::new("C:/somewhere")
            .join("logo images")
            .join("img.png")
    );
    assert!(bytes.starts_with(b"\x89PNG"));
    let footage = imported
        .items
        .iter()
        .find_map(|i| match i {
            ProjectItem::Footage(f) if f.id == item => Some(f),
            _ => None,
        })
        .unwrap();
    assert_eq!(footage.media.absolute_path, file.to_string_lossy());

    let LayerKind::Precomp { comp: inner } = pre.kind else {
        panic!("a precomp layer");
    };
    let inner = imported
        .items
        .iter()
        .find_map(|i| match i {
            ProjectItem::Composition(c) if c.id == inner => Some(c),
            _ => None,
        })
        .unwrap();
    assert_eq!(
        (inner.name.as_str(), inner.width, inner.height),
        ("Inner", 200, 100)
    );
    let LayerKind::Shape { contents } = &inner.layers[0].kind else {
        panic!("a shape layer");
    };
    let Some(ShapeEntry::Item(item)) = contents.first() else {
        panic!("one item");
    };
    let prim = item.primitive.as_ref().unwrap();
    assert_eq!(prim.position_x.animation, Animation::Static(10.0));
    assert_eq!(prim.width.animation, Animation::Static(20.0));
    assert!((item.opacity.value_at(0.0) - 50.0).abs() < 1e-9);
    let fill = item.fill.as_ref().unwrap();
    assert!((fill[0].value_at(0.0) - 1.0).abs() < 1e-6 && fill[1].value_at(0.0).abs() < 1e-6);

    let folder = imported
        .items
        .iter()
        .find_map(|i| match i {
            ProjectItem::Folder(f) => Some(f),
            _ => None,
        })
        .unwrap();
    assert_eq!(folder.name, "logo");
    assert!(folder.children.contains(&inner.id) && folder.children.contains(&footage.id));
    assert!(imported.report.is_empty(), "{:?}", imported.report);
}

/// A few thousand paths under a few thousand paints in one group would make
/// millions of items, so the import stops at its budget instead.
#[test]
fn paths_times_paints_stop_at_the_budget() {
    let path = json!({"ty": "sh", "ks": {"a": 0, "k": {"c": true, "v": [[0, 0], [1, 1]],
        "i": [[0, 0], [0, 0]], "o": [[0, 0], [0, 0]]}}});
    let fill = json!({"ty": "fl", "c": {"a": 0, "k": [1, 1, 1, 1]}, "o": {"a": 0, "k": 100}});
    let mut it = vec![path; 3000];
    it.extend(vec![fill; 3000]);
    let layer = json!({"ty": 4, "ind": 1, "ip": 0, "op": 30, "st": 0, "ks": {},
        "shapes": [{"ty": "gr", "it": it}]});
    let file = json!({"v": "5.7.4", "fr": 30, "ip": 0, "op": 30, "w": 100, "h": 100,
        "layers": [layer]});
    let result = import(file.to_string().as_bytes(), Path::new("big.json"));
    assert!(
        matches!(result, Err(crate::LottieError::TooLarge(_))),
        "{result:?}"
    );
}

#[test]
fn a_rounded_star_and_polygon_keep_their_roundness() {
    let still = |k: f64| json!({"a": 0, "k": k});
    let star = |kind: u32| {
        json!({"ty": 4, "ind": kind, "ip": 0, "op": 60, "st": 0, "ks": {}, "shapes": [
            {"ty": "sr", "sy": kind, "p": {"a": 0, "k": [0, 0]}, "r": still(0.0), "pt": still(5.0),
             "or": still(100.0), "os": still(100.0), "ir": still(50.0), "is": still(0.0)},
            {"ty": "fl", "c": {"a": 0, "k": [1, 0, 0]}, "o": still(100.0)}
        ]})
    };
    let file = json!({"v": "5.7.4", "fr": 30, "ip": 0, "op": 60, "w": 200, "h": 200,
        "layers": [star(1), star(2)]});
    let imported = import(file.to_string().as_bytes(), Path::new("star.json")).unwrap();
    for layer in &main_comp(&imported.items).layers {
        let LayerKind::Shape { contents } = &layer.kind else {
            panic!("a shape layer");
        };
        let item = lumit_core::shape::modifier::items(contents)[0];
        let path = item.primitive.as_ref().unwrap().path_at(0.0);
        let reach = path.vertices[0].tan_out.0.abs();
        assert!(
            (reach - std::f64::consts::TAU * 5.0).abs() < 1e-9,
            "{reach}"
        );
    }
}

#[test]
fn a_hidden_layers_moving_group_stays_hidden_and_its_repeater_and_way_round_hold() {
    let still = |k: Value| json!({"a": 0, "k": k});
    let turn = |r: Value, p: Value| {
        json!({"ty": "tr", "p": still(p), "a": still(json!([0, 0])), "s": still(json!([100, 100])),
            "r": r, "o": still(json!(100))})
    };
    let turning = json!({"a": 1, "k": [{"t": 0, "s": [0]}, {"t": 30, "s": [90]}]});
    let rect = json!({"ty": "rc", "d": 3, "p": still(json!([0, 0])), "s": still(json!([20, 10])),
        "r": still(json!(0))});
    let fill = json!({"ty": "fl", "c": still(json!([1, 0, 0, 1])), "o": still(json!(100)), "r": 1});
    let line = json!({"ty": "st", "c": still(json!([0, 1, 0, 1])), "o": still(json!(100)),
        "w": still(json!(2))});
    let copies = json!({"ty": "rp", "c": still(json!(3)), "o": still(json!(0)),
        "tr": {"p": {"a": 1, "k": [{"t": 0, "s": [10, 0]}, {"t": 30, "s": [30, 5]}]},
            "a": still(json!([0, 0])), "s": still(json!([100, 100])), "r": still(json!(0))}});
    let layer = |ind: u32, hidden: bool, r: Value| {
        json!({"ty": 4, "ind": ind, "hd": hidden, "ip": 0, "op": 60, "st": 0, "ks": {}, "shapes": [
            {"ty": "gr", "it": [rect, line, fill, copies, turn(r, json!([7, 9]))]}]})
    };
    let file = json!({"v": "5.7.4", "fr": 30, "ip": 0, "op": 60, "w": 200, "h": 200,
        "layers": [layer(1, true, turning), layer(2, false, still(json!(90)))]});
    let imported = import(file.to_string().as_bytes(), Path::new("rp.json")).unwrap();
    let layers = &main_comp(&imported.items).layers;
    assert!(layers.len() > 2);
    let shown: Vec<_> = layers.iter().filter(|l| l.switches.visible).collect();
    let [shown] = shown[..] else {
        panic!("{} layers show", shown.len());
    };
    let LayerKind::Shape { contents } = &shown.kind else {
        panic!("a shape layer");
    };
    let copies = contents
        .iter()
        .find_map(|entry| match entry {
            ShapeEntry::Modifier(m) => match &m.kind {
                lumit_core::shape::modifier::ModifierKind::Repeat(copies) => Some(copies),
                _ => None,
            },
            _ => None,
        })
        .unwrap();
    let step = |t: f64| (copies.position_x.value_at(t), copies.position_y.value_at(t));
    for (t, want) in [(0.0, (0.0, 10.0)), (1.0, (-5.0, 30.0))] {
        let got = step(t);
        assert!(
            (got.0 - want.0).abs() < 1e-9 && (got.1 - want.1).abs() < 1e-9,
            "{got:?}"
        );
    }
    let [drawn] = lumit_core::shape::modifier::items(contents)[..] else {
        panic!("one shape, filled and outlined");
    };
    assert!(drawn.fill.is_some() && drawn.stroke.is_some());
    let points = &drawn.path.vertices;
    let area: f64 = (0..points.len())
        .map(|i| (points[i].pos, points[(i + 1) % points.len()].pos))
        .map(|(a, b)| a.0 * b.1 - b.0 * a.1)
        .sum();
    assert!(area < 0.0, "{area}");
}

#[test]
fn a_moving_groups_art_keeps_its_place_and_its_layers_fade_and_matte() {
    let still = |k: Value| json!({"a": 0, "k": k});
    let keyed = |a: f64, b: f64| json!({"a": 1, "k": [{"t": 0, "s": [a]}, {"t": 30, "s": [b]}]});
    let group = |name: &str, turn: Value, fade: f64, inside: Value| {
        let mut it = inside.as_array().cloned().unwrap_or_default();
        it.push(json!({"ty": "rc", "nm": name, "p": still(json!([50, 50])),
            "s": still(json!([20, 10])), "r": still(json!(0))}));
        it.push(json!({"ty": "fl", "c": still(json!([1, 0, 0])), "o": still(json!(100))}));
        it.push(json!({"ty": "tr", "r": turn, "o": still(json!(fade))}));
        json!({"ty": "gr", "nm": name, "it": it})
    };
    let rest = || still(json!(0));
    let turning = || keyed(0.0, 90.0);
    let shapes = json!([
        group("Face", rest(), 100.0, json!([])),
        group(
            "Arm",
            turning(),
            50.0,
            json!([group("Hand", turning(), 50.0, json!([]))])
        ),
        group("Body", rest(), 100.0, json!([])),
        group("Shadow", turning(), 100.0, json!([])),
    ]);
    let file = json!({"v": "5.7.4", "fr": 30, "ip": 0, "op": 60, "w": 200, "h": 200, "layers": [
        {"ty": 4, "ind": 1, "nm": "Matte", "td": 1, "ip": 0, "op": 60, "st": 0, "ks": {},
            "shapes": shapes},
        {"ty": 4, "ind": 2, "nm": "Man", "tt": 1, "ip": 0, "op": 60, "st": 0,
            "ks": {"o": keyed(0.0, 100.0)}, "bm": 1, "shapes": shapes}]});
    let imported = import(file.to_string().as_bytes(), Path::new("man.json")).unwrap();
    let layers = &main_comp(&imported.items).layers;
    let drawn: Vec<_> = layers
        .iter()
        .filter(|l| matches!(l.kind, LayerKind::Shape { .. }))
        .collect();
    let names: Vec<_> = drawn.iter().map(|l| l.name.as_str()).collect();
    assert_eq!(
        names,
        ["Hand", "Arm", "Matte", "Shadow", "Face", "Hand", "Arm", "Man", "Shadow"]
    );
    let half = Rational::new(1, 2).unwrap().to_f64();
    let fade: Vec<_> = drawn[4..]
        .iter()
        .map(|l| l.transform.opacity.value_at(half))
        .collect();
    assert_eq!(fade, [50.0, 12.5, 25.0, 50.0, 50.0]);
    for layer in &drawn[4..] {
        assert_eq!(layer.matte.unwrap().layer, drawn[2].id, "{}", layer.name);
        assert_eq!(layer.blend, lumit_core::model::BlendMode::Multiply);
    }
}

#[test]
fn a_resized_picture_a_cut_rectangle_and_effects_land_as_a_player_draws_them() {
    let still = |k: f64| json!({"a": 0, "k": k});
    let png = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";
    let effects = json!([
        {"ty": 29, "nm": "Blur", "ef": [{"ty": 0, "v": still(10.0)}]},
        {"ty": 25, "nm": "Shadow", "ef": [{"ty": 2, "v": {"a": 0, "k": [0, 0, 0, 1]}}, {"ty": 0, "v": still(255.0)},
            {"ty": 0, "v": still(0.0)}, {"ty": 0, "v": still(5.0)}, {"ty": 0, "v": still(8.0)}]}
    ]);
    let picture = json!({"ty": 2, "ind": 1, "refId": "img", "ip": 0, "op": 60, "st": 0, "ks": {}, "ef": effects});
    let cut = json!({"ty": 4, "ind": 2, "ip": 0, "op": 60, "st": 0, "ks": {}, "shapes": [
        {"ty": "rc", "p": {"a": 0, "k": [0, 0]}, "s": {"a": 0, "k": [20, 10]}, "r": still(0.0)},
        {"ty": "st", "c": {"a": 0, "k": [1, 0, 0, 1]}, "o": still(100.0), "w": still(2.0)},
        {"ty": "tm", "s": still(0.0), "e": still(50.0), "o": still(0.0)}
    ]});
    let file = json!({"v": "5.7.4", "fr": 30, "ip": 0, "op": 60, "w": 200, "h": 100,
        "assets": [{"id": "img", "w": 40, "h": 20, "p": format!("data:image/png;base64,{png}"), "e": 1}],
        "layers": [picture, cut]});
    let imported = import(file.to_string().as_bytes(), Path::new("logo.json")).unwrap();
    let main = main_comp(&imported.items);
    let LayerKind::Precomp { comp } = main.layers[0].kind else {
        panic!("a precomp of the stated size");
    };
    let fitted = imported.items.iter().find_map(|i| match i {
        ProjectItem::Composition(c) if c.id == comp => Some(c),
        _ => None,
    });
    let fitted = fitted.unwrap();
    assert_eq!((fitted.width, fitted.height), (40, 20));
    let scale = &fitted.layers[0].transform.scale_x;
    assert!((scale.value_at(0.0) - 4000.0).abs() < 1e-9);

    let number = |fx: usize, id: &str| {
        let params = &main.layers[0].effects[fx].params;
        let value = &params.iter().find(|p| p.id == id).unwrap().value;
        let EffectValue::Float(p) = value else {
            panic!("a number");
        };
        p.value_at(0.0)
    };
    assert!((number(0, "radius") - 6.0).abs() < 1e-9);
    assert!((number(1, "softness") - 4.0).abs() < 1e-9);

    let LayerKind::Shape { contents } = &main.layers[1].kind else {
        panic!("a shape layer");
    };
    let items = lumit_core::shape::modifier::items(contents);
    assert_eq!(items[0].path.vertices[0].pos, (10.0, -5.0));
}

#[test]
fn merged_paths_backwards_trims_and_difference_masks_still_draw() {
    let still = |k: Value| json!({"a": 0, "k": k});
    let rect = |size: f64| {
        json!({"ty": "rc", "p": still(json!([0, 0])), "s": still(json!([size, size])),
            "r": still(json!(0))})
    };
    let fill = json!({"ty": "fl", "c": still(json!([1, 0, 0, 1])), "o": still(json!(100)), "r": 1});
    let trim = json!({"ty": "tm", "s": still(json!(100)), "e": still(json!(0)), "o": still(json!(0)),
        "m": 1});
    let file = json!({"v": "5.7.4", "fr": 30, "ip": 0, "op": 60, "w": 200, "h": 200, "layers": [
        {"ty": 4, "ind": 1, "ip": 0, "op": 60, "st": 0, "ks": {},
         "hasMask": true, "masksProperties": [{"mode": "f"}, {"mode": "f"}], "shapes": [
            rect(100.0), rect(20.0), {"ty": "mm", "mm": 3}, {"ty": "mm", "mm": 4}, fill, trim]},
        {"ty": 1, "ind": 2, "tt": 1, "sw": 9, "sh": 9, "sc": "#fff", "ip": 0, "op": 60, "ks": {}},
        {"ty": 0, "ind": 3, "refId": "big", "w": 20000, "h": 20000, "ip": 0, "op": 60, "ks": {}}],
        "assets": [{"id": "big", "layers": []}]});
    let imported = import(file.to_string().as_bytes(), Path::new("mm.json")).unwrap();
    let layers = &main_comp(&imported.items).layers;
    assert!(layers[2].switches.collapse, "too large to draw whole");
    let layer = &layers[0];
    use lumit_core::mask::MaskMode::{Add, Difference};
    let masks: Vec<_> = layer.masks.iter().map(|m| m.mode).collect();
    assert_eq!(masks, [Add, Difference]);
    assert!(!layer.switches.visible, "a matte is not drawn");
    let LayerKind::Shape { contents } = &layer.kind else {
        panic!("a shape layer");
    };
    let modes: Vec<_> = lumit_core::shape::modifier::items(contents)
        .iter()
        .map(|i| i.combine)
        .collect();
    assert_eq!(modes, [0, 2]);
    let ends = contents.iter().find_map(|entry| match entry {
        ShapeEntry::Modifier(m) => match &m.kind {
            lumit_core::shape::modifier::ModifierKind::Trim(t) => {
                Some((t.start.value_at(0.0), t.end.value_at(0.0)))
            }
            _ => None,
        },
        _ => None,
    });
    assert_eq!(ends, Some((0.0, 100.0)));
}

#[test]
fn keyed_gradients_and_masks_on_growing_art_land_as_a_player_draws_them() {
    let still = |k: Value| json!({"a": 0, "k": k});
    let ramp = |c: f64, at: f64, faded: f64| {
        json!([0, c, 0, 0, at, 0, c, 0, 1, 0, 0, c, 0, faded, at, 1, 1, faded])
    };
    let keyed = |a: Value, b: Value| {
        json!({"a": 1, "k": [
            {"t": 0, "s": a, "o": {"x": 0, "y": 0}, "i": {"x": 1, "y": 1}}, {"t": 60, "s": b}
        ]})
    };
    let gradient = |ty: &str| {
        json!({"ty": ty, "o": still(json!(100)), "t": 2, "w": still(json!(4)),
            "s": still(json!([0, 0])), "e": still(json!([50, 0])),
            "h": still(json!(40)), "a": still(json!(90)),
            "g": {"p": 3, "k": keyed(ramp(0.0, 0.25, 1.0), ramp(1.0, 0.75, 0.0))}})
    };
    let corner = json!({"v": [[10, 10], [30, 10], [30, 30]], "i": [[0, 0], [0, 0], [0, 0]],
        "o": [[0, 0], [0, 0], [0, 0]], "c": true});
    let layer = json!({"ty": 4, "ind": 1, "ip": 0, "op": 60, "st": 0, "ks": {},
    "hasMask": true, "masksProperties": [{"mode": "a", "pt": still(corner), "o": still(json!(100))}],
    "shapes": [
        {"ty": "rc", "p": still(json!([0, 0])), "r": still(json!(0)),
            "s": keyed(json!([100, 100]), json!([300, 200]))},
        gradient("gs"), gradient("gf")
    ]});
    let file =
        json!({"v": "5.7.4", "fr": 30, "ip": 0, "op": 60, "w": 200, "h": 100, "layers": [layer]});
    let imported = import(file.to_string().as_bytes(), Path::new("ramp.json")).unwrap();
    let layer = &main_comp(&imported.items).layers[0];
    let LayerKind::Shape { contents } = &layer.kind else {
        panic!("a shape layer");
    };
    let items = lumit_core::shape::modifier::items(contents);
    let half = crate::colour::srgb_decode(0.5);
    let near = |a: f64, b: f64| assert!((a - b).abs() < 1e-3, "{a} is not {b}");

    let fill = items.iter().find(|i| i.gradient == 2).unwrap();
    let from = fill.fill.as_ref().unwrap();
    let shown = lumit_core::shape::colour::mixed_at(from, 1.0, lumit_core::oklab::OKLAB);
    near(f64::from(shown.0[0]), half);
    let outline = items
        .iter()
        .find_map(|i| i.stroke_gradient.as_ref())
        .unwrap();
    assert_eq!(outline.kind, 2);
    for (stops, start_opacity, highlight, angle) in [
        (
            &fill.gradient_stops,
            &fill.gradient_start_opacity,
            &fill.gradient_highlight,
            &fill.gradient_highlight_angle,
        ),
        (
            &outline.stops,
            &outline.start_opacity,
            &outline.highlight,
            &outline.highlight_angle,
        ),
    ] {
        assert_eq!(stops.len(), 1);
        near(stops[0].position.value_at(1.0), 50.0);
        near(stops[0].colour[1].value_at(2.0), 1.0);
        near(start_opacity.value_at(1.0), 50.0);
        near(highlight.value_at(0.0), 40.0);
        near(angle.value_at(0.0), 90.0);
    }

    for frame in [0.0, 17.0, 30.0, 59.0] {
        let t = frame / 30.0;
        let corner = lumit_core::shape::contents_bounds(contents, t).unwrap();
        let first = layer.masks[0].path_at(t).vertices[0].pos;
        near(first.0 + corner.0, 10.0);
        near(first.1 + corner.1, 10.0);
    }
    assert_eq!(layer.masks[0].path_keys.len(), 2);
}

#[test]
fn two_colours_meeting_in_a_gradient_keep_their_hard_edge() {
    let still = |k: Value| json!({"a": 0, "k": k});
    let ramp = json!([0, 1, 0, 0, 0.5, 1, 0, 0, 0.5, 0, 0, 1, 1, 0, 0, 1]);
    let layer = json!({"ty": 4, "ind": 1, "ip": 0, "op": 60, "st": 0, "ks": {}, "shapes": [
        {"ty": "rc", "p": still(json!([0, 0])), "r": still(json!(0)), "s": still(json!([40, 40]))},
        {"ty": "gf", "o": still(json!(100)), "t": 1, "s": still(json!([-20, 0])),
            "e": still(json!([20, 0])), "g": {"p": 4, "k": still(ramp)}}
    ]});
    let file =
        json!({"v": "5.7.4", "fr": 30, "ip": 0, "op": 60, "w": 200, "h": 100, "layers": [layer]});
    let imported = import(file.to_string().as_bytes(), Path::new("edge.json")).unwrap();
    let LayerKind::Shape { contents } = &main_comp(&imported.items).layers[0].kind else {
        panic!("a shape layer");
    };
    let items = lumit_core::shape::modifier::items(contents);
    let stops: Vec<[f64; 3]> = items[0]
        .gradient_stops
        .iter()
        .map(|s| {
            [
                s.position.value_at(0.0),
                s.colour[0].value_at(0.0),
                s.colour[2].value_at(0.0),
            ]
        })
        .collect();
    assert_eq!(stops, [[50.0, 1.0, 0.0], [50.0, 0.0, 1.0]]);
}
