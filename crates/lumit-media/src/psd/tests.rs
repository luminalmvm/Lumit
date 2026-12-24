use std::io::Cursor;

use super::fixture::{described, document, vector_mask, Layer, Packing, Value};
use super::*;

const RED: [u8; 4] = [255, 0, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];

fn structure(bytes: &[u8]) -> Result<PsdDocument, MediaError> {
    let mut r = Reader::new(Cursor::new(bytes))?;
    parse(&mut r, &mut Budget::new(LIMITS))
}

fn pixels(bytes: &[u8], index: u32) -> DecodedFrame {
    let mut r = Reader::new(Cursor::new(bytes)).unwrap();
    read_layer_from(&mut r, (index, None, false), None).unwrap()
}

fn px(frame: &DecodedFrame, x: usize, y: usize) -> [u8; 4] {
    let at = (y * frame.width as usize + x) * 4;
    [
        frame.rgba[at],
        frame.rgba[at + 1],
        frame.rgba[at + 2],
        frame.rgba[at + 3],
    ]
}

fn sample() -> Vec<Layer> {
    let mut hat = Layer::solid("Hat \u{00e9}", [1, 1, 3, 3], BLUE);
    hat.opacity = 128;
    hat.visible = false;
    hat.blend = *b"mul ";
    vec![
        Layer::solid("Background", [0, 0, 3, 4], RED),
        Layer::group("</Layer group>", false),
        hat,
        Layer::group("Props", true),
    ]
}

#[test]
fn the_layer_list_carries_names_switches_and_groups() {
    let doc = structure(&document(4, 3, 8, &sample())).unwrap();
    assert_eq!((doc.width, doc.height), (4, 3));
    let names: Vec<&str> = doc.layers.iter().map(|l| l.name.as_str()).collect();
    assert_eq!(
        names,
        ["Background", "</Layer group>", "Hat \u{00e9}", "Props"]
    );
    let sections: Vec<Section> = doc.layers.iter().map(|l| l.section).collect();
    assert_eq!(
        sections,
        [
            Section::Layer,
            Section::GroupEnd,
            Section::Layer,
            Section::Group
        ]
    );
    let hat = &doc.layers[2];
    assert_eq!(
        (hat.opacity, hat.visible, &hat.blend),
        (128, false, b"mul ")
    );
    assert!(hat.has_pixels());
    assert!(!doc.layers[3].has_pixels(), "a group header has no picture");
    assert_eq!(&doc.layers[3].blend, b"pass", "a group's own blend key");
}

#[test]
fn a_layer_lands_where_it_sat_on_a_document_sized_frame() {
    let frame = pixels(&document(4, 3, 8, &sample()), 2);
    assert_eq!((frame.width, frame.height), (4, 3));
    assert_eq!(px(&frame, 1, 1), BLUE);
    assert_eq!(px(&frame, 2, 2), BLUE);
    assert_eq!(px(&frame, 0, 0), [0; 4], "outside the layer is empty");
    assert_eq!(px(&frame, 3, 1), [0; 4]);
}

#[test]
fn a_layer_hanging_off_the_document_is_cropped_not_wrapped() {
    let layers = [Layer::solid("Wide", [-1, -2, 2, 2], BLUE)];
    let frame = pixels(&document(4, 3, 8, &layers), 0);
    assert_eq!(px(&frame, 0, 0), BLUE);
    assert_eq!(px(&frame, 1, 1), BLUE);
    assert_eq!(px(&frame, 2, 0), [0; 4]);
    assert_eq!(px(&frame, 0, 2), [0; 4]);
}

#[test]
fn every_packing_reads_the_same_pixels_at_both_depths() {
    let mut layer = Layer::solid("Ramp", [0, 0, 3, 4], RED);
    for (i, px) in layer.rgba.chunks_exact_mut(4).enumerate() {
        px.copy_from_slice(&[i as u8 * 20, 255 - i as u8 * 20, i as u8, 200]);
    }
    let want = layer.rgba.clone();
    for depth in [8, 16] {
        for packing in [
            Packing::Raw,
            Packing::Rle,
            Packing::Zip,
            Packing::ZipPredicted,
        ] {
            layer.packing = packing;
            let frame = pixels(&document(4, 3, depth, std::slice::from_ref(&layer)), 0);
            if depth == 8 {
                assert_eq!(frame.rgba, want, "{packing:?} at {depth} bit");
                continue;
            }
            assert_eq!(frame.format, PixelFormat::LinearF32);
            assert_eq!(frame.rgba.len(), want.len() * 4);
            for (i, (got, byte)) in frame.rgba.chunks_exact(4).zip(&want).enumerate() {
                let got = f32::from_le_bytes(got.try_into().unwrap());
                let encoded = f32::from(*byte) / 255.0;
                let linear = if i % 4 == 3 {
                    encoded
                } else if encoded <= 0.040_45 {
                    encoded / 12.92
                } else {
                    ((encoded + 0.055) / 1.055).powf(2.4)
                };
                assert!((got - linear).abs() < 1e-5, "{packing:?}, sample {i}");
            }
        }
    }
}

#[test]
fn a_layer_mask_is_baked_into_the_alpha() {
    let mut layer = Layer::solid("Masked", [0, 0, 3, 4], RED);
    layer.mask = Some(([0, 0, 3, 1], 0, vec![128; 3]));
    let frame = pixels(&document(4, 3, 8, &[layer.clone()]), 0);
    assert_eq!(px(&frame, 0, 1), [255, 0, 0, 128]);
    assert_eq!(px(&frame, 1, 1)[3], 0, "the default colour hides the rest");

    layer.mask = Some(([0, 0, 3, 1], 255, vec![128; 3]));
    let frame = pixels(&document(4, 3, 8, &[layer]), 0);
    assert_eq!(px(&frame, 0, 1)[3], 128);
    assert_eq!(px(&frame, 1, 1)[3], 255);

    let mut soft = Layer::solid("Soft", [0, 0, 1, 40], RED);
    soft.mask = Some(([0, 0, 1, 20], 0, vec![255; 20]));
    soft.mask_flags = 0x10;
    soft.mask_params = vec![0x01, 128];
    let frame = pixels(&document(40, 1, 8, &[soft.clone()]), 0);
    assert_eq!((px(&frame, 0, 0)[3], px(&frame, 30, 0)[3]), (255, 127));
    soft.mask = Some(([-40, 0, 40, 20], 0, vec![255; 80 * 20]));
    soft.mask_params = [&[0x02][..], &5.0f64.to_be_bytes()].concat();
    let frame = pixels(&document(40, 1, 8, &[soft]), 0);
    let alpha = |x: usize| px(&frame, x, 0)[3];
    assert_eq!((alpha(10), alpha(30)), (255, 0));
    assert!((250..=260).contains(&(u16::from(alpha(19)) + u16::from(alpha(20)))));
    assert!(alpha(17) > alpha(19) && alpha(19) > alpha(22));

    let mut fill = Layer::fill("Fill", [0.0, 128.0, 255.0]);
    let bare = structure(&document(4, 3, 8, &[fill.clone()])).unwrap();
    assert!(!bare.layers[0].has_mask());
    fill.mask = Some(([0, 0, 3, 1], 0, vec![255; 3]));
    let bytes = document(4, 3, 8, &[fill]);
    assert!(structure(&bytes).unwrap().layers[0].has_mask());
    let frame = pixels(&bytes, 0);
    assert_eq!(px(&frame, 0, 1), [0, 128, 255, 255]);
    assert_eq!(px(&frame, 1, 1)[3], 0);

    let mut invert = Layer::solid("Invert", [0, 0, 0, 0], [0; 4]);
    invert.blocks = vec![(*b"nvrt", Vec::new())];
    invert.mask = Some(([0, 0, 3, 1], 0, vec![255; 3]));
    let bytes = document(4, 3, 8, &[invert]);
    assert!(!structure(&bytes).unwrap().layers[0].has_pixels());
    let frame = pixels(&bytes, 0);
    assert_eq!(px(&frame, 0, 1), [255; 4]);
    assert_eq!(px(&frame, 1, 1)[3], 0);

    let mut shaped = Layer::solid("Shaped", [0, 0, 3, 4], RED);
    shaped.blocks = vec![vector_mask(&[(0.0, 0.0), (0.5, 0.0), (0.5, 1.0)])];
    shaped.mask = Some(([0, 0, 3, 1], 0, vec![255; 3]));
    let outline = |layer: &Layer| {
        let doc = structure(&document(4, 3, 8, std::slice::from_ref(layer))).unwrap();
        doc.layers[0].vector_mask().cloned()
    };
    let knots = outline(&shaped).unwrap().paths[0].knots.clone();
    assert_eq!(knots[1], [(0.5, 0.0); 3]);
    shaped.mask_flags = 0x08;
    assert_eq!(outline(&shaped), None);
}

#[test]
fn a_clipped_layer_shows_only_over_its_base() {
    let mut clipped = Layer::solid("Shade", [0, 0, 3, 4], BLUE);
    clipped.clipped = true;
    let layers = [Layer::solid("Base", [1, 1, 3, 3], RED), clipped];
    let frame = pixels(&document(4, 3, 8, &layers), 1);
    assert_eq!(px(&frame, 1, 1), BLUE);
    assert_eq!(px(&frame, 0, 0)[3], 0, "off the base, the clip hides it");
}

#[test]
fn what_is_not_read_is_refused_by_name() {
    let good = document(4, 3, 8, &sample());
    let refused = |edit: &dyn Fn(&mut Vec<u8>)| {
        let mut bytes = good.clone();
        edit(&mut bytes);
        matches!(structure(&bytes), Err(MediaError::Psd(_)))
    };
    assert!(refused(&|b| b[0] = b'X'), "not a PSD file");
    assert!(refused(&|b| b[5] = 2), "PSB");
    assert!(refused(&|b| b[23] = 32), "32 bit");
    assert!(refused(&|b| b[25] = 4), "CMYK");
    assert!(
        refused(&|b| b[14..18].copy_from_slice(&[0xff; 4])),
        "a huge height"
    );
}

#[test]
fn a_damaged_file_errors_and_never_panics() {
    let mut masked = Layer::solid("Masked", [0, 0, 3, 4], RED);
    masked.mask = Some(([0, 0, 3, 2], 0, vec![128; 6]));
    masked.packing = Packing::Rle;
    let mut zipped = Layer::solid("Zipped", [1, 1, 3, 3], BLUE);
    zipped.packing = Packing::ZipPredicted;
    zipped.clipped = true;
    let shadow = Value::Object(vec![
        ("enab", Value::Switch(true)),
        ("Md  ", Value::Code("Mltp")),
        ("Opct", Value::Number(75.0)),
    ]);
    let posterize = (*b"post", vec![0, 4, 0, 0]);
    let curves = (
        *b"curv",
        vec![0, 0, 1, 0, 0, 0, 1, 0, 2, 0, 0, 0, 0, 0, 255, 0, 255, 0],
    );
    zipped.blocks = vec![
        described(*b"lfx2", &[("DrSh", shadow)]),
        posterize,
        curves,
        described(*b"vibA", &[("vibrance", Value::Number(30.0))]),
    ];
    let good = document(4, 3, 8, &[masked, zipped]);
    let styled = &structure(&good).unwrap().layers[1];
    assert_eq!(styled.number("lfx2/DrSh/Opct"), Some(75.0));
    assert_eq!(styled.code("lfx2/DrSh/Md  "), Some("Mltp"));
    assert_eq!(styled.number("post/0"), Some(4.0));
    assert_eq!(styled.number("curv/3"), Some(2.0));
    assert_eq!(styled.number("curv/6"), Some(255.0));
    assert_eq!(styled.number("vibA/vibrance"), Some(30.0));

    let read_all = |bytes: &[u8]| {
        for index in 0..3 {
            if let Ok(mut r) = Reader::new(Cursor::new(bytes)) {
                let _ = read_layer_from(&mut r, (index, None, false), None);
            }
        }
    };
    for cut in 0..good.len() {
        read_all(&good[..cut]);
    }
    for at in (0..good.len()).filter(|at| !(14..22).contains(at)) {
        for value in [0x00, 0x7f, 0x80, 0xff] {
            let mut bytes = good.clone();
            bytes[at] = value;
            read_all(&bytes);
        }
    }
}

#[test]
fn a_layer_larger_than_the_budget_is_refused_before_it_is_read() {
    let mut layer = Layer::solid("Big", [0, 0, 3, 4], RED);
    layer.packing = Packing::Zip;
    let mut bytes = document(4, 3, 8, &[layer]);
    let rect = [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 3, 0, 0, 0, 4];
    let record = bytes.windows(16).position(|w| w == rect).unwrap() + 8;
    bytes[record..record + 4].copy_from_slice(&i32::MAX.to_be_bytes());
    bytes[record + 4..record + 8].copy_from_slice(&i32::MAX.to_be_bytes());
    let mut r = Reader::new(Cursor::new(&bytes)).unwrap();
    assert!(matches!(
        read_layer_from(&mut r, (0, None, false), None),
        Err(MediaError::TooLarge(_))
    ));
}

#[test]
fn the_probe_reads_the_document_as_a_still_of_its_own_size() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("art.psd");
    std::fs::write(&path, document(4, 3, 8, &sample())).unwrap();
    assert!(is_psd(&path));

    let probe = crate::probe::probe(path.as_path()).unwrap();
    let video = probe.video.as_ref().unwrap();
    assert_eq!((video.width, video.height), (4, 3));
    assert!(!probe.runs_as_video());

    let doc = open(&path).unwrap();
    assert_eq!(doc.layers.len(), 4);
    let layer = read_layer(&path, (2, None, false), None).unwrap();
    assert_eq!(layer.rgba.len(), 48);
}

#[test]
fn downsampling_weights_colour_by_alpha() {
    let frame = DecodedFrame {
        width: 2,
        height: 2,
        rgba: [RED, [0; 4], [0; 4], [0; 4]].concat(),
        format: PixelFormat::Srgb8,
    };
    let small = downsample(frame, Some(1));
    assert_eq!((small.width, small.height), (1, 1));
    assert_eq!(small.rgba, [255, 0, 0, 63]);

    let floats = [1.0f32, 0.0, 0.0, 1.0].into_iter().chain([0.0; 12]);
    let frame = DecodedFrame {
        width: 2,
        height: 2,
        rgba: floats.flat_map(f32::to_le_bytes).collect(),
        format: PixelFormat::LinearF32,
    };
    let small = downsample(frame, Some(1));
    let want = [1.0f32, 0.0, 0.0, 0.25].map(f32::to_le_bytes).concat();
    assert_eq!(small.rgba, want);
}

#[test]
fn a_painted_mask_outlives_a_vector_mask() {
    for depth in [8, 16] {
        let mut outline = vector_mask(&[(0.0, 0.0), (0.5, 0.0), (0.5, 1.0)]);
        outline.1[7] = 0x04;
        let layer = Layer {
            mask: Some(([0, 0, 1, 3], 0, vec![0, 0, 255])),
            mask_flags: 0x08,
            painted_mask: Some(([0, 0, 1, 2], 0, vec![255, 0])),
            blocks: vec![outline],
            ..Layer::solid("Masked", [0, 0, 1, 3], RED)
        };
        let frame = pixels(&document(3, 1, depth, &[layer]), 0);
        let size = frame.rgba.len() / 3;
        let clear = |x: usize| {
            frame.rgba[(x + 1) * size - size / 4..(x + 1) * size]
                .iter()
                .all(|b| *b == 0)
        };
        assert_eq!([0, 1, 2].map(clear), [false, true, true]);
    }
}
