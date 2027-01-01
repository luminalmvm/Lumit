#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use lumit_core::anim::{Animation, Keyframe, Property, SideInterp};
use lumit_core::edits::{
    adjustment_layer, base_layer, centred_transform, new_comp_ops, CompSettings,
};
use lumit_core::fx::builtins::instantiate_for_raster;
use lumit_core::model::{Document, EffectValue, FootageItem, LayerKind, MediaRef, ProjectItem};
use lumit_core::ops::{apply, Op};
use lumit_core::time::{FrameRate, Rational};
use lumit_gpu::test_support::keep_the_cards_own_read;
use lumit_render::headless::HeadlessRenderer;
use std::path::Path;
use std::sync::Arc;
use std::time::Instant;
use uuid::Uuid;

const EFFECTS: [&str; 13] = [
    "none",
    "lfx:lumit-lines/hatch",
    "lfx:lumit-lines/contours",
    "pixel_sort",
    "vegas",
    "vector_blur",
    "motion_blur",
    "datamosh",
    "posterize",
    "threshold",
    "luma_fade",
    "lfx:siceliot/dithering",
    "lfx:siceliot/colorama",
];
const PICTURE: (u32, u32) = (1984, 1144);

fn picture(path: &Path) {
    let (w, h) = PICTURE;
    let file = std::fs::File::create(path).unwrap();
    let mut png = png::Encoder::new(std::io::BufWriter::new(file), w, h);
    png.set_color(png::ColorType::Rgb);
    png.set_depth(png::BitDepth::Eight);
    let px: Vec<u8> = (0..w * h)
        .flat_map(|i| {
            let (x, y) = (i % w, i / w);
            let house = (x / 62).wrapping_mul(2_654_435_761) >> 24;
            let roof = 420 + house;
            let speck = (x ^ y.wrapping_mul(40_503)).wrapping_mul(2_654_435_761) >> 9;
            let window = ((x / 9) ^ (y / 11).wrapping_mul(40_503)).wrapping_mul(2_654_435_761);
            let lit = x % 9 > 3 && y % 11 > 4 && window >> 30 == 0;
            match (y > roof, lit) {
                (false, _) => [30 + y / 4, 20 + y / 6, 60 + y / 8],
                (true, false) => [24 + house / 8, 18 + house / 9, 40 + house / 7],
                (true, true) => [250, 190 + house / 5, 120 + (window >> 24)],
            }
            .map(|v| (v + speck % 25).min(255) as u8)
        })
        .collect();
    let mut png = png.write_header().unwrap();
    png.write_image_data(&px).unwrap();
}

fn scene(file: &Path, effect: &str, turn: f64, (w, h): (u32, u32)) -> (Arc<Document>, Uuid) {
    let mut doc = Document::new();
    let settings = CompSettings {
        width: w,
        height: h,
        frame_rate: FrameRate::new(30, 1).unwrap(),
        ..CompSettings::default()
    };
    let (comp, ops) = new_comp_ops(&doc, settings, None);
    for op in &ops {
        apply(&mut doc, op).unwrap();
    }
    let item = Uuid::now_v7();
    doc.items.push(ProjectItem::Footage(FootageItem {
        sequence: None,
        id: item,
        name: "picture.png".into(),
        media: MediaRef {
            relative_path: "picture.png".into(),
            absolute_path: file.to_string_lossy().into_owned(),
            fingerprint: None,
            extra: Default::default(),
        },
        extra: Default::default(),
        colour_space: None,
        source_layer: None,
        interpretation: Default::default(),
    }));
    let (fw, fh) = (f64::from(w), f64::from(h));
    let long = doc.comp(comp).unwrap().duration.0;
    let mut photo = base_layer(
        "Photo".into(),
        LayerKind::Footage { item },
        long,
        centred_transform(f64::from(PICTURE.0), f64::from(PICTURE.1), w, h),
    );
    let key = |t, value| Keyframe {
        time: Rational::new(t, 1).unwrap(),
        value,
        interp_in: SideInterp::Linear,
        interp_out: SideInterp::Linear,
    };
    photo.transform.scale_x = Property::fixed(fw / 18.7);
    photo.transform.scale_y = Property::fixed(fw / 18.7);
    photo.transform.rotation = Property::fixed(turn);
    photo.transform.position_x = Property {
        animation: Animation::Keyframed(vec![key(0, fw * 0.5), key(1, fw * 0.54)]),
        extra: Default::default(),
    };
    let mut above = adjustment_layer(doc.comp(comp).unwrap());
    if effect != "none" {
        let mut fx = instantiate_for_raster(effect, fw, fh).expect("a built-in");
        for param in &mut fx.params {
            if let EffectValue::Seed(seed) = &mut param.value {
                *seed = 7;
            }
        }
        above.effects.push(fx);
    }
    for (index, layer) in [above, photo].into_iter().enumerate() {
        let layer = Box::new(layer);
        apply(&mut doc, &Op::AddLayer { comp, index, layer }).unwrap();
    }
    (Arc::new(doc), comp)
}

fn load(path: &Path) -> Option<Vec<u8>> {
    let file = std::io::BufReader::new(std::fs::File::open(path).ok()?);
    let mut png = png::Decoder::new(file).read_info().unwrap();
    let mut px = vec![0; png.output_buffer_size().unwrap()];
    png.next_frame(&mut px).unwrap();
    Some(px)
}

fn save(path: &Path, px: &[u8], w: u32, h: u32) {
    let file = std::fs::File::create(path).unwrap();
    let mut png = png::Encoder::new(std::io::BufWriter::new(file), w, h);
    png.set_color(png::ColorType::Rgba);
    png.set_depth(png::BitDepth::Eight);
    png.write_header().unwrap().write_image_data(px).unwrap();
}

fn install() {
    for effect in lumit_extensions::builtin::effects() {
        let _ = lumit_render::gpufx::lfx::register(effect);
    }
}

#[test]
#[ignore = "saves its frames in the folder LUMIT_SAME_FRAMES names, or compares them with the ones there"]
fn every_card_draws_the_same_frames() {
    let Ok(mut r) = HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    let folder = std::env::var("LUMIT_SAME_FRAMES").expect("a folder in LUMIT_SAME_FRAMES");
    let folder = Path::new(&folder);
    install();
    let made = tempfile::tempdir().unwrap();
    let file = made.path().join("picture.png");
    picture(&file);
    for own in [true, false] {
        keep_the_cards_own_read(own);
        let turned = |effect| [(effect, "", 0.0), (effect, " turned", 7.0)];
        for (effect, name, turn) in EFFECTS.into_iter().flat_map(turned) {
            let (doc, comp) = scene(&file, effect, turn, (480, 270));
            let (px, w, h) = r.render_rgba(&doc, comp, 5, 1.0).unwrap();
            assert!(
                px.chunks(4).any(|c| c[..3] != px[..3]),
                "{effect}: it draws"
            );
            let path = folder.join(format!("{effect}{name}.png").replace(['/', ':', ' '], "-"));
            let Some(saved) = load(&path) else {
                save(&path, &px, w, h);
                eprintln!("{effect}{name}: saved");
                continue;
            };
            let most = |(a, b): (&[u8], &[u8])| a.iter().zip(b).map(|(a, b)| a.abs_diff(*b)).max();
            let apart: Vec<u8> = px.chunks(4).zip(saved.chunks(4)).filter_map(most).collect();
            let seen = apart.iter().filter(|d| **d > 2).count();
            eprintln!(
                "{effect}{name}, {}: {seen} of {} pixels over 2 steps, most {}",
                if own { "own read" } else { "shared read" },
                apart.len(),
                apart.iter().max().unwrap(),
            );
        }
    }
    keep_the_cards_own_read(false);
}

#[test]
#[ignore = "times each effect at 1920x1080 with the card's own read and the shared one"]
fn what_the_shared_read_costs() {
    let Ok(mut r) = HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    install();
    let made = tempfile::tempdir().unwrap();
    let file = made.path().join("picture.png");
    picture(&file);
    for effect in EFFECTS {
        let (doc, comp) = scene(&file, effect, 0.0, (1920, 1080));
        let mut times = [Vec::new(), Vec::new()];
        for frame in 0..36 {
            let own = frame % 2 == 1;
            keep_the_cards_own_read(own);
            let from = Instant::now();
            let (px, ..) = r.render_rgba(&doc, comp, frame, 1.0).unwrap();
            assert!(
                px.chunks(4).any(|c| c[..3] != px[..3]),
                "{effect}: it draws"
            );
            if frame > 5 {
                times[usize::from(own)].push(from.elapsed().as_secs_f64() * 1e3);
            }
        }
        let [shared, own] = times.map(|mut t| {
            t.sort_by(f64::total_cmp);
            t[t.len() / 2]
        });
        eprintln!("{effect}: own read {own:.2} ms, shared read {shared:.2} ms");
    }
    keep_the_cards_own_read(false);
}
