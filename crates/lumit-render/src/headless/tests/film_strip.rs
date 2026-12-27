use super::graph_host::effect;
use super::*;

const SIDE: usize = 4;

fn small(rgba: &[u8], (w, h): (usize, usize), gamma: f64) -> Vec<[f64; 3]> {
    let mut out = Vec::new();
    for y in 0..h / SIDE {
        for x in 0..w / SIDE {
            let mut sum = [0.0; 3];
            for (dx, dy) in (0..SIDE * SIDE).map(|n| (n % SIDE, n / SIDE)) {
                let at = ((y * SIDE + dy) * w + x * SIDE + dx) * 4;
                for (c, s) in sum.iter_mut().enumerate() {
                    *s += (f64::from(rgba[at + c]) / 255.0).powf(gamma);
                }
            }
            out.push(sum.map(|s| (s / (SIDE * SIDE) as f64).powf(1.0 / gamma)));
        }
    }
    out
}

#[test]
fn every_cell_of_a_film_strip_shows_its_own_frame_wherever_the_playhead_is() {
    let Ok(mut r) = HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    let Some((_dir, file)) = footage_fixture() else {
        eprintln!("skipping: no ffmpeg CLI");
        return;
    };
    let (w, h) = (320usize, 240usize);
    let mut doc = Document::new();
    let item = push_footage_item(&mut doc, file.to_str().unwrap());
    let inner = push_comp(&mut doc, "Inner", 320, 240);
    let comp = push_comp(&mut doc, "Strip", 320, 240);
    let clip = matrix_layer("Clip", LayerKind::Footage { item }, 320, 240);
    doc.comp_mut(inner).unwrap().layers = vec![clip.clone()];
    let nested = matrix_layer("Nested", LayerKind::Precomp { comp: inner }, 320, 240);
    let rows = [
        ("width", 320.0),
        ("cell_width", 80.0),
        ("first_frame", 1.0),
        ("step", 4.0),
    ];
    for (name, layer, gamma, most) in [("footage", clip, 1.0, 0.06), ("precomp", nested, 2.2, 0.03)]
    {
        let mut draw = |frame: u64, strip: bool| {
            let mut layer = layer.clone();
            if strip {
                layer.effects = vec![effect("film_strip", &rows, &[])];
            }
            doc.comp_mut(comp).unwrap().layers = vec![layer];
            r.render_rgba(&Arc::new(doc.clone()), comp, frame, 1.0)
                .unwrap()
                .0
        };
        let strips = [2, 9, 13].map(|frame| draw(frame, true));
        let plain: Vec<_> = (0..16)
            .map(|f| small(&draw(f, false), (w, h), gamma))
            .collect();
        for (strip, n) in strips.iter().flat_map(|s| (0..4usize).map(move |n| (s, n))) {
            let away = |want: &Vec<[f64; 3]>| {
                let off = want.iter().enumerate().map(|(i, want)| {
                    let (x, y) = (i % (w / SIDE), i / (w / SIDE));
                    let at = ((y + (h - h / SIDE) / 2) * w + x + n * w / SIDE) * 4;
                    let got = [0, 1, 2].map(|c| f64::from(strip[at + c]) / 255.0);
                    (0..3).map(|c| (got[c] - want[c]).abs()).sum::<f64>() / 3.0
                });
                off.sum::<f64>() / want.len() as f64
            };
            let off: Vec<f64> = plain.iter().map(away).collect();
            let nearest = (0..16).min_by(|a, b| off[*a].total_cmp(&off[*b]));
            assert_eq!(nearest, Some(1 + n * 4), "{name}: cell {n}, {off:?}");
            assert!(off[1 + n * 4] < most, "{name}: cell {n}, {off:?}");
        }
        assert!(strips[0][..w * 80 * 4].chunks(4).all(|p| p[..3] == [0; 3]));
    }
}

#[test]
fn a_film_strip_of_footage_is_still_under_motion_blur() {
    let Ok(mut r) = HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    let Some((_dir, file)) = footage_fixture() else {
        eprintln!("skipping: no ffmpeg CLI");
        return;
    };
    let mut doc = Document::new();
    let item = push_footage_item(&mut doc, file.to_str().unwrap());
    let comp = push_comp(&mut doc, "Strip", 320, 240);
    let mut clip = matrix_layer("Clip", LayerKind::Footage { item }, 320, 240);
    let rows = [("width", 320.0), ("cell_width", 80.0), ("step", 4.0)];
    clip.effects = vec![effect("film_strip", &rows, &[])];
    let mut blur = matrix_layer("Blur", LayerKind::Adjustment, 320, 240);
    let shutter = [
        ("samples", 3.0),
        ("shutter_angle", 360.0),
        ("shutter_phase", -360.0),
    ];
    blur.effects = vec![effect("accumulation_mb", &shutter, &[])];
    for late in [0, 1] {
        clip.start_offset = CompTime(Rational::new(late, 90).unwrap());
        let mut draw = |layers| {
            doc.comp_mut(comp).unwrap().layers = layers;
            r.render_rgba(&Arc::new(doc.clone()), comp, 9, 1.0)
                .unwrap()
                .0
        };
        let plain = draw(vec![clip.clone()]);
        let blurred = draw(vec![blur.clone(), clip.clone()]);
        let far = plain
            .iter()
            .zip(&blurred)
            .filter(|(a, b)| a.abs_diff(**b) > 2)
            .count();
        assert_eq!(far, 0, "{late} thirds of a frame late");
    }
}
