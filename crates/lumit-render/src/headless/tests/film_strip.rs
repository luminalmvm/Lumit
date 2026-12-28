use super::graph_host::effect;
use super::*;

fn middle(rgba: &[u8], (w, h): (usize, usize), n: f64, view: f64) -> [f64; 3] {
    let y = ((0.5 + (n - 1.0) / view) * h as f64) as usize;
    let mut sum = [0.0; 3];
    for (dx, dy) in (0..64).map(|k| (k % 8, k / 8)) {
        let at = ((y + dy - 4) * w + w / 2 + dx - 4) * 4;
        for (c, s) in sum.iter_mut().enumerate() {
            *s += f64::from(rgba[at + c]) / 64.0;
        }
    }
    sum
}

#[test]
fn a_film_strip_prints_each_frame_of_any_layer() {
    let Ok(mut r) = HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    let (w, h) = (480usize, 360usize);
    let mut doc = Document::new();
    let inner = push_comp(&mut doc, "Inner", w as u32, h as u32);
    let comp = push_comp(&mut doc, "Strip", w as u32, h as u32);
    let mut grey = matrix_layer("Grey", LayerKind::Precomp { comp: inner }, 480, 360);
    let mut shades = Vec::new();
    for n in 0..6 {
        let level = f32::from(n as u8) * 0.16 + 0.04;
        let def = Uuid::now_v7();
        doc.items.push(ProjectItem::Solid(SolidDef {
            id: def,
            name: "Shade".into(),
            colour: LinearColour([level, level, level, 1.0]),
            width: w as u32,
            height: h as u32,
            extra: serde_json::Map::new(),
        }));
        let mut layer = matrix_layer("Shade", LayerKind::Solid { def }, 480, 360);
        layer.in_point = CompTime(Rational::new(n * 4, 30).unwrap());
        layer.out_point = CompTime(Rational::new((n + 1) * 4, 30).unwrap());
        shades.push(layer);
    }
    doc.comp_mut(inner).unwrap().layers = shades;
    let rows = [
        ("view", 3.0),
        ("speed", 0.0),
        ("position", 1.0),
        ("step", 4.0),
        ("backlight", 60.0),
        ("curl", 0.0),
        ("wear", 0.0),
        ("weave", 0.0),
    ];
    let strip = effect("film_strip", &rows, &[]);
    let turned = effect("invert", &[], &[]);
    let mut seen = Vec::new();
    for above in [false, true] {
        grey.effects = match above {
            false => vec![strip.clone()],
            true => vec![turned.clone(), strip.clone()],
        };
        doc.comp_mut(comp).unwrap().layers = vec![grey.clone()];
        for frame in [2, 17] {
            let (rgba, _, _) = r
                .render_rgba(&Arc::new(doc.clone()), comp, frame, 1.0)
                .unwrap();
            let frames = [0.0, 1.0, 2.0].map(|n| middle(&rgba, (w, h), n, 3.0)[1]);
            let rises = frames[0] + 12.0 < frames[1] && frames[1] + 12.0 < frames[2];
            let falls = frames[0] > frames[1] + 12.0 && frames[1] > frames[2] + 12.0;
            assert!(
                if above { falls } else { rises },
                "{above} {frame} {frames:?}"
            );
            assert_eq!(rgba[(h / 2) * w * 4..][..3], [0; 3], "off the strip");
            seen.push(frames);
        }
    }
    for pair in seen.chunks(2) {
        for (a, b) in pair[0].iter().zip(pair[1]) {
            assert!((a - b).abs() < 3.0, "{seen:?}");
        }
    }
}
