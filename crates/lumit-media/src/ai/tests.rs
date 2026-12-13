#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use super::fixture::{artboards, document, Layer};
use super::framing::*;
use super::pieces::*;
use super::*;

const RED: [u8; 3] = [255, 0, 0];
const BLUE: [u8; 3] = [0, 0, 255];

fn px(frame: &DecodedFrame, x: usize, y: usize) -> [u8; 4] {
    let at = (y * frame.width as usize + x) * 4;
    [
        frame.rgba[at],
        frame.rgba[at + 1],
        frame.rgba[at + 2],
        frame.rgba[at + 3],
    ]
}

fn sample() -> Vec<u8> {
    let mut hidden = Layer::solid("Guide", [0, 0, 2, 2], [0, 255, 0]);
    hidden.visible = false;
    let layers = [
        Layer::solid("Background", [0, 0, 6, 8], RED),
        Layer::solid("Hat \u{00e9}", [1, 2, 3, 6], BLUE),
        hidden,
    ];
    document(8, 6, &layers)
}

pub(super) fn with_sublayers() -> Vec<u8> {
    use super::fixture::Sublayer;
    let sub = |name: &str, rect, colour, visible| Sublayer {
        name: name.to_owned(),
        rect,
        colour,
        visible,
    };
    let mut figure = Layer::solid("Figure", [0, 0, 2, 2], RED);
    figure.sublayers = vec![
        sub("Body", [1, 2, 3, 6], BLUE, true),
        sub("Hat", [4, 0, 6, 3], [0, 255, 0], false),
    ];
    document(8, 6, &[Layer::solid("Back", [0, 0, 6, 8], RED), figure])
}

#[test]
fn a_layer_is_cut_along_its_sublayers_and_each_piece_drawn_alone() {
    let bytes = with_sublayers();
    let (pdf, mut doc) = parse(bytes.clone()).unwrap();
    assert!(
        doc.artboards[0].layers.iter().all(|l| l.pieces.is_empty()),
        "only when asked"
    );
    describe_sublayers(&pdf, &mut doc, true);
    let figure = &doc.artboards[0].layers[1];
    let names: Vec<(&str, bool, Option<u32>)> = figure
        .sublayers
        .iter()
        .map(|s| (s.name.as_str(), s.visible, s.parent))
        .collect();
    assert_eq!(names, [("Body", true, None), ("Hat", false, None)]);
    let owners: Vec<Option<u32>> = figure.pieces.iter().map(|p| p.sublayer).collect();
    assert_eq!(
        owners,
        [None, Some(0), Some(1)],
        "its own square, then each sublayer"
    );
    assert!(
        doc.artboards[0].layers[0].pieces.is_empty(),
        "a layer with no sublayers"
    );

    let own = draw(bytes.clone(), 0, Some(1), Some(piece(0)), None).unwrap();
    assert_eq!(px(&own, 0, 0), [255, 0, 0, 255]);
    assert_eq!(px(&own, 3, 2), [0; 4], "the body is another piece");
    let body = draw(bytes.clone(), 0, Some(1), Some(piece(1)), None).unwrap();
    assert_eq!(px(&body, 3, 2), [0, 0, 255, 255]);
    assert_eq!(px(&body, 0, 0), [0; 4]);
    let hat = draw(bytes.clone(), 0, Some(1), Some(piece(2)), None).unwrap();
    assert_eq!(
        (hat.width, hat.height),
        (6, 5),
        "drawn on its box, a row down"
    );
    assert_eq!(px(&hat, 1, 4), [0, 255, 0, 255]);
    assert_eq!(px(&hat, 3, 1), [0; 4]);
    assert!(draw(bytes.clone(), 0, Some(1), Some(piece(3)), None).is_err());
    assert!(
        draw(bytes, 0, Some(0), Some(piece(0)), None).is_err(),
        "Back is not cut"
    );
}

#[test]
fn a_layer_of_sublayers_alone_cuts_the_same_either_way() {
    let bytes = with_sublayers();
    let (pdf, doc) = parse(bytes.clone()).unwrap();
    let (mut deep, mut shallow) = (doc.clone(), doc);
    describe_sublayers(&pdf, &mut deep, true);
    describe_sublayers(&pdf, &mut shallow, false);
    assert_eq!(deep, shallow);
    for p in 0..3 {
        let a = draw(bytes.clone(), 0, Some(1), Some(piece(p)), None).unwrap();
        let b = draw(bytes.clone(), 0, Some(1), Some(sublayer_piece(p)), None).unwrap();
        assert_eq!(a.rgba, b.rgba, "piece {p}");
    }
    assert_eq!(piece_index(sublayer_piece(2)), 2);
    assert!(!opens_groups(sublayer_piece(2)) && opens_groups(piece(2)));
    assert!(is_piece(sublayer_piece(0)));
}

#[test]
fn without_a_private_copy_nothing_is_cut() {
    let (pdf, mut doc) = parse(sample()).unwrap();
    describe_sublayers(&pdf, &mut doc, true);
    assert!(doc.artboards[0].layers.iter().all(|l| l.pieces.is_empty()));
}

#[test]
fn the_layer_list_carries_names_and_switches_bottom_first() {
    let (_, doc) = parse(sample()).unwrap();
    let doc = &doc.artboards[0];
    assert_eq!((doc.width, doc.height), (8, 6));
    let layers: Vec<(&str, bool)> = doc
        .layers
        .iter()
        .map(|l| (l.name.as_str(), l.visible))
        .collect();
    assert_eq!(
        layers,
        [
            ("Background", true),
            ("Hat \u{00e9}", true),
            ("Guide", false)
        ]
    );
}

#[test]
fn a_layer_is_drawn_alone_where_it_sat() {
    let frame = draw(sample(), 0, Some(1), None, None).unwrap();
    assert_eq!((frame.width, frame.height), (8, 6));
    assert_eq!(px(&frame, 2, 1), [0, 0, 255, 255]);
    assert_eq!(px(&frame, 5, 2), [0, 0, 255, 255]);
    assert_eq!(px(&frame, 0, 0), [0; 4], "the background is another layer");
    assert_eq!(px(&frame, 2, 3), [0; 4], "below the square is empty");

    let hidden = draw(sample(), 0, Some(2), None, None).unwrap();
    assert_eq!(px(&hidden, 1, 1), [0, 255, 0, 255]);
    assert_eq!(px(&hidden, 4, 4), [0; 4]);

    assert!(matches!(
        draw(sample(), 0, Some(3), None, None),
        Err(MediaError::Ai(_))
    ));
}

#[test]
fn the_whole_artboard_is_drawn_as_the_file_has_it() {
    let frame = draw(sample(), 0, None, None, None).unwrap();
    assert_eq!(px(&frame, 2, 1), [0, 0, 255, 255]);
    assert_eq!(
        px(&frame, 0, 0),
        [255, 0, 0, 255],
        "the hidden layer stays hidden"
    );
}

#[test]
fn each_artboard_is_listed_and_drawn_on_its_own() {
    let small = [Layer::solid("Dot", [1, 1, 3, 3], BLUE)];
    let wide = [Layer::solid("Sky", [0, 0, 6, 8], RED)];
    let bytes = artboards(&[(8, 6, &wide), (4, 4, &small)]);
    let (_, doc) = parse(bytes.clone()).unwrap();
    let boards: Vec<(u32, u32, &str)> = doc
        .artboards
        .iter()
        .map(|a| (a.width, a.height, a.layers[0].name.as_str()))
        .collect();
    assert_eq!(boards, [(8, 6, "Sky"), (4, 4, "Dot")]);

    let frame = draw(bytes.clone(), 1, Some(0), None, None).unwrap();
    assert_eq!((frame.width, frame.height), (4, 4));
    assert_eq!(px(&frame, 1, 1), [0, 0, 255, 255]);
    assert_eq!(px(&frame, 0, 0), [0; 4]);
    assert!(matches!(
        draw(bytes, 2, None, None, None),
        Err(MediaError::Ai(_))
    ));
}

#[test]
fn a_layer_of_two_blend_modes_is_drawn_a_run_at_a_time() {
    let mut hat = Layer::solid("Hat", [1, 2, 3, 6], BLUE);
    hat.screen = true;
    let layers = [Layer::solid("Background", [0, 0, 6, 8], RED), hat];
    let bytes = document(8, 6, &layers);
    let (_, doc) = parse(bytes.clone()).unwrap();
    let blends: Vec<&[String]> = doc.artboards[0]
        .layers
        .iter()
        .map(|l| l.blends.as_slice())
        .collect();
    assert_eq!(
        blends,
        [
            &["Normal".to_owned()][..],
            &["Normal".to_owned(), "Screen".to_owned()]
        ]
    );

    let normal = draw(bytes.clone(), 0, Some(1), Some(0), None).unwrap();
    assert_eq!(
        px(&normal, 2, 1),
        [0, 255, 0, 255],
        "the square is the first run"
    );
    assert_eq!(px(&normal, 4, 2), [0; 4], "the Screen run is left out");

    let screen = draw(bytes.clone(), 0, Some(1), Some(1), None).unwrap();
    assert_eq!(
        px(&screen, 4, 2),
        [0, 0, 255, 255],
        "on its own it is its own colour"
    );
    assert_eq!(
        px(&screen, 2, 1),
        [0, 0, 255, 255],
        "and the square is left out"
    );

    let whole = draw(bytes, 0, Some(1), None, None).unwrap();
    assert_eq!(px(&whole, 4, 2), [0, 0, 255, 255]);
}

#[test]
fn a_narrower_frame_is_drawn_small_and_keeps_its_shape() {
    let frame = draw(sample(), 0, Some(0), None, Some(4)).unwrap();
    assert_eq!((frame.width, frame.height), (4, 3));
    assert_eq!(px(&frame, 3, 2), [255, 0, 0, 255]);
    assert_eq!(draw(sample(), 0, Some(0), None, Some(64)).unwrap().width, 8);
}

#[test]
fn a_file_with_no_layers_to_tell_apart_is_one_picture() {
    let bytes = String::from_utf8(sample())
        .unwrap()
        .replace("/Properties", "/Propertiez");
    let (_, doc) = parse(bytes.clone().into_bytes()).unwrap();
    assert!(doc.artboards[0].layers.is_empty());
    let frame = draw(bytes.into_bytes(), 0, Some(0), None, None).unwrap();
    assert_eq!(px(&frame, 0, 5), [255, 0, 0, 255]);
}

#[test]
fn what_is_not_read_is_refused_by_name() {
    assert!(matches!(
        parse(b"%!PS-Adobe-3.0\n%%Creator: Adobe Illustrator(R) 8.0\n".to_vec()),
        Err(MediaError::Ai(_))
    ));
    let huge = document(40_000, 6, &[Layer::solid("Wide", [0, 0, 6, 8], RED)]);
    assert!(matches!(parse(huge), Err(MediaError::Ai(_))));
}

#[test]
fn a_damaged_file_errors_and_never_panics() {
    let good = sample();
    let read_all = |bytes: &[u8]| {
        for index in [None, Some(0), Some(2)] {
            let _ = guarded(|| draw(bytes.to_vec(), 0, index, None, None));
        }
    };
    for cut in (0..good.len()).step_by(7) {
        read_all(&good[..cut]);
    }
    for at in (0..good.len()).step_by(3) {
        for value in [0x00, b'9', b'/', 0xff] {
            let mut bytes = good.clone();
            bytes[at] = value;
            read_all(&bytes);
        }
    }
}

#[test]
fn the_file_probes_and_indexes_as_a_still_of_its_own_size() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("art.AI");
    std::fs::write(&path, sample()).unwrap();
    assert!(is_ai(&path));

    let probe = crate::probe::probe(path.as_path()).unwrap();
    let video = probe.video.as_ref().unwrap();
    assert_eq!((video.width, video.height), (8, 6));
    assert!(!probe.runs_as_video());
    let index = crate::index::build_frame_index(path.as_path()).unwrap();
    assert_eq!(index.frame_count(), 1);

    assert_eq!(open(&path).unwrap().artboards[0].layers.len(), 3);
    let frame = crate::read_own(&crate::sequence::MediaSource::file(&path), 0, None).unwrap();
    assert_eq!(frame.unwrap().rgba.len(), 8 * 6 * 4);
}

#[test]
#[ignore = "needs a document named by LUMIT_AI_SAMPLE"]
#[allow(clippy::unwrap_used, clippy::print_stdout)]
fn a_sample_document_is_cut_along_its_sublayers() {
    let path = std::env::var("LUMIT_AI_SAMPLE").unwrap();
    let doc = open_sublayers_here(Path::new(&path), true).unwrap();
    for layer in &doc.artboards[0].layers {
        println!("{} runs {:?}", layer.name, layer.blends);
        for s in &layer.sublayers {
            println!("    sub {} {} {:?}", s.name, s.visible, s.parent);
        }
        for p in &layer.pieces {
            println!("    piece {:?} {}", p.sublayer, p.blend);
        }
    }
}

#[test]
#[ignore = "needs a document named by LUMIT_AI_SAMPLE"]
#[allow(clippy::unwrap_used, clippy::print_stdout)]
fn a_sample_document_s_pieces_make_up_its_layers() {
    let path = std::env::var("LUMIT_AI_SAMPLE").unwrap();
    let out = std::env::var("LUMIT_AI_OUT").unwrap();
    let groups = std::env::var_os("LUMIT_AI_SHALLOW").is_none();
    let run_of = if groups { piece } else { sublayer_piece };
    let doc = open_sublayers_here(Path::new(&path), groups).unwrap();
    let save = |name: &str, frame: &DecodedFrame| {
        let mut pam = format!(
            "P7\nWIDTH {}\nHEIGHT {}\nDEPTH 4\nMAXVAL 255\nTUPLTYPE RGB_ALPHA\nENDHDR\n",
            frame.width, frame.height
        )
        .into_bytes();
        pam.extend_from_slice(&frame.rgba);
        std::fs::write(Path::new(&out).join(format!("{name}.pam")), pam).unwrap();
    };
    for (index, layer) in doc.artboards[0].layers.iter().enumerate() {
        let i = u32::try_from(index).unwrap();
        let whole = read_layer_here(Path::new(&path), 0, Some(i), None, Some(960)).unwrap();
        save(&format!("layer-{index}"), &whole);
        let mut sum = vec![0f32; whole.rgba.len()];
        for (p, record) in layer.pieces.iter().enumerate() {
            let run = run_of(u32::try_from(p).unwrap());
            let frame =
                read_layer_here(Path::new(&path), 0, Some(i), Some(run), Some(960)).unwrap();
            save(&format!("piece-{index}-{p}"), &frame);
            let [x, y, w, h] = region_of(
                record.bounds.unwrap(),
                &doc.artboards[0],
                (whole.width, whole.height),
            );
            assert_eq!(
                (frame.width, frame.height),
                (w, h),
                "piece {p} of {}",
                layer.name
            );
            for (k, px) in frame.rgba.chunks_exact(4).enumerate() {
                let k = u32::try_from(k).unwrap();
                let at = ((y + k / w) * whole.width + x + k % w) as usize * 4;
                let s = &mut sum[at..at + 4];
                let a = f32::from(px[3]) / 255.0;
                for c in 0..3 {
                    s[c] = f32::from(px[c]) * a + s[c] * (1.0 - a);
                }
                s[3] = a + s[3] * (1.0 - a);
            }
        }
        if layer.pieces.is_empty() {
            continue;
        }
        let worst = whole
            .rgba
            .chunks_exact(4)
            .zip(sum.chunks_exact(4))
            .map(|(w, s)| {
                let a = f32::from(w[3]) / 255.0;
                (0..3)
                    .map(|c| (f32::from(w[c]) * a - s[c]).abs())
                    .fold((a - s[3]).abs() * 255.0, f32::max)
            })
            .enumerate()
            .fold(
                (0.0, 0),
                |(m, at), (k, d)| if d > m { (d, k) } else { (m, at) },
            );
        let (worst, at) = worst;
        let at = u32::try_from(at).unwrap();
        println!("  worst at {}, {}", at % whole.width, at / whole.width);
        let far = whole
            .rgba
            .chunks_exact(4)
            .zip(sum.chunks_exact(4))
            .filter(|(w, s)| (f32::from(w[3]) / 255.0 - s[3]).abs() > 0.1)
            .count();
        println!(
            "{}: {} pieces, worst {worst:.1}, {far} pixels off",
            layer.name,
            layer.pieces.len()
        );
    }
}

#[test]
#[ignore = "needs a document named by LUMIT_AI_SAMPLE"]
#[allow(clippy::unwrap_used, clippy::print_stdout)]
fn a_sample_document_s_paths_are_told_what_holds_them() {
    let path = std::env::var("LUMIT_AI_SAMPLE").unwrap();
    let doc = open_sublayers_here(Path::new(&path), true).unwrap();
    for (index, layer) in doc.artboards[0].layers.iter().enumerate() {
        let i = u32::try_from(index).unwrap();
        let paths = read_paths_here(Path::new(&path), 0, Some(i), Some(OBJECTS)).unwrap();
        let mut count = std::collections::BTreeMap::<Option<u32>, usize>::new();
        for p in &paths {
            *count.entry(p.owner).or_default() += 1;
        }
        let kinds = |k: AiKind| layer.sublayers.iter().filter(|s| s.kind == k).count();
        println!(
            "{}: {} paths, {} layers, {} groups, {} Live Paint; held {:?}",
            layer.name,
            paths.len(),
            kinds(AiKind::Layer),
            kinds(AiKind::Group),
            kinds(AiKind::LivePaint),
            count
                .iter()
                .map(|(o, n)| {
                    let what = o.and_then(|o| layer.sublayers.get(o as usize));
                    let name = what.map_or("-".to_owned(), |s| format!("{}{:?}", s.name, s.kind));
                    format!("{name}:{n}")
                })
                .collect::<Vec<_>>()
                .join(" ")
        );
    }
}
