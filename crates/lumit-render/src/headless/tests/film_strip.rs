use super::graph_host::effect;
use super::*;
use lumit_core::model::EffectInstance;

mod on_a_path;

pub(super) const WIDE: usize = 480;
pub(super) const HIGH: usize = 360;
const ACROSS: usize = 30;
const PLAYS: &[(&str, u32)] = &[("shows", 1)];

type Cells = [f64; 3];

fn strip(own: &[(&str, f64)], choices: &[(&str, u32)]) -> EffectInstance {
    let mut rows = own.to_vec();
    rows.extend([
        ("view", 3.0),
        ("speed", 0.0),
        ("position", 1.0),
        ("step", 4.0),
        ("backlight", 60.0),
        ("curl", 0.0),
        ("wear", 0.0),
        ("weave", 0.0),
    ]);
    effect("film_strip", &rows, choices)
}

pub(super) struct Scene {
    r: crate::headless::test_support::TestRenderer,
    pub(super) doc: Document,
    pub(super) comp: Uuid,
    item: Option<Uuid>,
    grey: lumit_core::model::Layer,
    filmed: Option<lumit_core::model::Layer>,
    _dir: tempfile::TempDir,
}

impl Scene {
    pub(super) fn new() -> Option<Self> {
        let Ok(r) = HeadlessRenderer::shared() else {
            lumit_gpu::no_adapter();
            return None;
        };
        let (w, h) = (WIDE as u32, HIGH as u32);
        let mut doc = Document::new();
        let inner = push_comp(&mut doc, "Inner", w, h);
        let comp = push_comp(&mut doc, "Strip", w, h);
        let mut shades = Vec::new();
        for n in 0..6 {
            let level = f32::from(n as u8) * 0.16 + 0.04;
            let def = Uuid::now_v7();
            doc.items.push(ProjectItem::Solid(SolidDef {
                id: def,
                name: "Shade".into(),
                colour: LinearColour([level, level, level, 1.0]),
                width: w,
                height: h,
                extra: serde_json::Map::new(),
            }));
            let mut layer = matrix_layer("Shade", LayerKind::Solid { def }, w, h);
            layer.in_point = CompTime(Rational::new(n * 4, 30).unwrap());
            layer.out_point = CompTime(Rational::new((n + 1) * 4, 30).unwrap());
            shades.push(layer);
        }
        doc.comp_mut(inner).unwrap().layers = shades;
        let dir = tempfile::tempdir().unwrap();
        let clip = dir.path().join("shades.mkv");
        let made = lumit_media::index::tests_support::ffmpeg_bin().map(|bin| {
            std::process::Command::new(bin)
                .args(["-v", "error", "-y", "-f", "lavfi", "-i"])
                .arg("color=black:s=480x360:r=30:d=1,geq=lum='30+30*floor(N/4)':cb=128:cr=128")
                .args(["-c:v", "libx264", "-qp", "0", "-pix_fmt", "yuv420p"])
                .arg(&clip)
                .status()
                .is_ok_and(|s| s.success())
        });
        let item = match made {
            Some(true) => Some(push_footage_item(&mut doc, clip.to_str().unwrap())),
            _ => {
                eprintln!("without footage: no ffmpeg CLI");
                None
            }
        };
        let filmed = item.map(|item| {
            let within = push_comp(&mut doc, "Filmed", w, h);
            let clip = matrix_layer("Clip", LayerKind::Footage { item }, w, h);
            doc.comp_mut(within).unwrap().layers = vec![clip];
            matrix_layer("Filmed", LayerKind::Precomp { comp: within }, w, h)
        });
        let grey = matrix_layer("Grey", LayerKind::Precomp { comp: inner }, w, h);
        Some(Self {
            r,
            doc,
            comp,
            item,
            grey,
            filmed,
            _dir: dir,
        })
    }

    pub(super) fn sources(&self) -> Vec<(&'static str, lumit_core::model::Layer)> {
        let clip = self.item.map(|item| {
            let kind = LayerKind::Footage { item };
            ("footage", matrix_layer("Clip", kind, 480, 360))
        });
        let filmed = self.filmed.clone().map(|l| ("filmed precomp", l));
        std::iter::once(("precomp", self.grey.clone()))
            .chain(clip)
            .chain(filmed)
            .collect()
    }

    pub(super) fn draw(&mut self, layers: &[&lumit_core::model::Layer], frame: u64) -> Vec<u8> {
        self.doc.comp_mut(self.comp).unwrap().layers = layers.iter().map(|&l| l.clone()).collect();
        let doc = Arc::new(self.doc.clone());
        self.r.render_rgba(&doc, self.comp, frame, 1.0).unwrap().0
    }
}

fn cells(rgba: &[u8], side: isize) -> Cells {
    [0.0, 1.0, 2.0].map(|n| {
        let y = ((0.5 + (n - 1.0) / 3.0) * HIGH as f64) as usize;
        let x = (WIDE / 2).saturating_add_signed(side * ACROSS as isize);
        let texel = |k: usize| rgba[((y + k / 8 - 4) * WIDE + x + k % 8 - 4) * 4 + 1];
        (0..64).map(|k| f64::from(texel(k)) / 64.0).sum()
    })
}

fn rises([a, b, c]: Cells) -> bool {
    a + 2.0 < b && b + 2.0 < c
}

fn same(a: Cells, b: Cells) -> bool {
    a.iter().zip(b).all(|(a, b)| (a - b).abs() < 3.0)
}

pub(super) fn adjustment(e: EffectInstance) -> lumit_core::model::Layer {
    let mut layer = matrix_layer("Above", LayerKind::Adjustment, 480, 360);
    layer.effects = vec![e];
    layer
}

fn shared(doc: &mut Document, e: EffectInstance) -> lumit_core::model::Layer {
    let node = lumit_core::grade::groups::GradeGroup {
        id: Uuid::now_v7(),
        name: "Shared".into(),
        pre: vec![e],
        post: Vec::new(),
        shared: true,
    };
    let reference = lumit_core::fx::effects::grade_group::shared_reference(node.id).unwrap();
    doc.grade_groups.push(node);
    adjustment(reference)
}

#[test]
fn every_cell_of_a_film_strip_shows_its_own_frame_wherever_the_playhead_is() {
    let Some(mut s) = Scene::new() else {
        return;
    };
    let turned = effect("invert", &[], &[]);
    let over = adjustment(strip(&[], &[]));
    for (kind, layer) in s.sources() {
        for above in [false, true] {
            let mut shown = layer.clone();
            shown.effects = vec![strip(&[], &[])];
            if above {
                shown.effects.insert(0, turned.clone());
            }
            let seen = [2, 4, 17].map(|frame| {
                let rgba = s.draw(&[&shown], frame);
                assert_eq!(rgba[(HIGH / 2) * WIDE * 4..][..3], [0; 3], "off the strip");
                cells(&rgba, 1)
            });
            let [a, b, c] = seen[0];
            let right = rises(if above { [c, b, a] } else { [a, b, c] });
            assert!(right, "{kind} {above} {seen:?}");
            let still = seen.iter().all(|other| same(seen[0], *other));
            assert!(still, "{kind} {above} {seen:?}");
            if !above {
                let under = [2, 4, 17].map(|frame| cells(&s.draw(&[&over, &layer], frame), 1));
                let still = under.iter().all(|other| same(seen[0], *other));
                assert!(still, "over {kind} {under:?} {seen:?}");
            }
        }
    }
}

#[test]
fn a_film_strip_of_footage_is_still_under_motion_blur() {
    let Some(mut s) = Scene::new() else {
        return;
    };
    let shutter = [
        ("samples", 3.0),
        ("shutter_angle", 360.0),
        ("shutter_phase", -360.0),
    ];
    let blur = effect("accumulation_mb", &shutter, &[]);
    let above = adjustment(blur.clone());
    let mut wrong = Vec::new();
    for (kind, bare) in s.sources() {
        for (late, frame, step) in [(0, 10, 4.0), (0, 8, 7.0), (1, 10, 4.0), (1, 8, 7.0)] {
            let film = strip(&[("step", step)], &[]);
            let mut layer = bare.clone();
            layer.start_offset = CompTime(Rational::new(late, 90).unwrap());
            layer.effects = vec![film.clone()];
            let over = adjustment(film.clone());
            let shared = shared(&mut s.doc, film.clone());
            let mut stacked = layer.clone();
            stacked.effects.push(blur.clone());
            let mut under = bare.clone();
            under.start_offset = layer.start_offset;
            under.effects = vec![blur.clone()];
            let cases = [
                ("above", vec![&layer], vec![&above, &layer]),
                ("over", vec![&over, &bare], vec![&above, &over, &bare]),
                ("shared", vec![&over, &bare], vec![&above, &shared, &bare]),
                ("in the stack", vec![&over, &under], vec![&stacked]),
            ];
            for (name, sharp, blurred) in cases {
                let (sharp, blurred) = (s.draw(&sharp, frame), s.draw(&blurred, frame));
                let (seen, got) = (cells(&sharp, 1), cells(&blurred, 1));
                let far = sharp.iter().zip(&blurred);
                let far = far.filter(|(a, b)| a.abs_diff(**b) > 2).count();
                if far > 0 || seen[0] + 4.0 > seen[2] {
                    wrong.push((kind, name, late, frame, far, got, seen));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn a_film_strip_has_its_frames_at_every_moment_a_time_effect_shows() {
    let Some(mut s) = Scene::new() else {
        return;
    };
    let playing = strip(&[], PLAYS);
    let warp = effect("timewarp", &[("speed", 50.0)], &[("method", 0)]);
    let hold = effect("posterize_time", &[("rate", 3.75)], &[]);
    let back = [("echoes", 1.0), ("decay", 1.0), ("echo_time", -4.0 / 30.0)];
    let echo = effect("echo", &back, &[("mode", 1)]);
    let noise = [
        ("luma_noise", 50.0),
        ("chroma_noise", 50.0),
        ("temporal", 200.0),
        ("luma", 0.0),
        ("chroma", 0.0),
    ];
    let denoise = effect("denoise", &noise, &[]);
    let mut wrong = Vec::new();
    for (kind, layer) in s.sources() {
        let with = |effects: &[&EffectInstance]| {
            let mut layer = layer.clone();
            layer.effects = effects.iter().map(|&e| e.clone()).collect();
            layer
        };
        let alone = with(&[&playing]);
        let at = [4, 8].map(|frame| cells(&s.draw(&[&alone], frame), 1));
        assert!(at.iter().all(|c| rises(*c)), "{kind} {at:?}");
        assert!(!same(at[0], at[1]), "{kind} {at:?}");
        let slow = with(&[&strip(&[("step", 2.0)], PLAYS)]);
        let slow = cells(&s.draw(&[&slow], 4), 1);
        let above = adjustment(hold.clone());
        let over = adjustment(playing.clone());
        let bare = with(&[]);
        let shared = shared(&mut s.doc, strip(&[], PLAYS));
        let mut trailing = over.clone();
        trailing.effects.insert(0, echo.clone());
        let mut echoed = s.grey.clone();
        let within = push_comp(&mut s.doc, "Echoed", WIDE as u32, HIGH as u32);
        s.doc.comp_mut(within).unwrap().layers = vec![with(&[&echo])];
        echoed.kind = LayerKind::Precomp { comp: within };
        echoed.effects = vec![playing.clone()];
        let mut collapsed = s.grey.clone();
        let within = push_comp(&mut s.doc, "Held", WIDE as u32, HIGH as u32);
        s.doc.comp_mut(within).unwrap().layers = vec![with(&[&playing, &hold])];
        collapsed.kind = LayerKind::Precomp { comp: within };
        collapsed.switches.collapse = true;
        let one = with(&[&denoise, &strip(&[("step", 0.0)], PLAYS)]);
        let clean = [8, 12, 16].map(|frame| cells(&s.draw(&[&one], frame), 1)[1]);
        let uncut = kind != "precomp";
        assert_eq!(!same(clean, at[1]), uncut, "{kind} {clean:?} {at:?}");
        let cases = [
            ("held above", vec![above.clone(), alone.clone()], 11, at[1]),
            (
                "held, on an adjustment",
                vec![above.clone(), over.clone(), bare.clone()],
                11,
                at[1],
            ),
            ("held, shared", vec![above, shared, bare.clone()], 11, at[1]),
            (
                "held in the stack",
                vec![with(&[&playing, &hold])],
                11,
                at[1],
            ),
            ("held in a collapsed Precomp", vec![collapsed], 11, at[1]),
            ("retimed after", vec![with(&[&playing, &warp])], 8, at[0]),
            ("retimed before", vec![with(&[&warp, &playing])], 8, slow),
            ("echoed after", vec![with(&[&playing, &echo])], 8, at[0]),
            ("echoed before", vec![with(&[&echo, &playing])], 8, at[0]),
            ("echoed inside a Precomp", vec![echoed], 8, at[0]),
            (
                "echoed on an adjustment layer",
                vec![trailing, bare],
                8,
                at[0],
            ),
            (
                "echoed under an adjustment layer",
                vec![over, with(&[&echo])],
                8,
                at[0],
            ),
            (
                "denoised before",
                vec![with(&[&denoise, &playing])],
                8,
                clean,
            ),
        ];
        for (name, layers, frame, want) in cases {
            let layers: Vec<_> = layers.iter().collect();
            let got = cells(&s.draw(&layers, frame), 1);
            if !same(got, want) {
                wrong.push((kind, name, got, want));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn a_film_strip_on_an_adjustment_layer_has_one_ground_in_every_cell() {
    let Some(mut s) = Scene::new() else {
        return;
    };
    let half = WIDE as f64 / 2.0;
    let right = lumit_core::mask::Mask::rectangle(half, 0.0, half, HIGH as f64);
    let over = adjustment(strip(&[], PLAYS));
    let mut wrong = Vec::new();
    for (kind, layer) in s.sources() {
        let mut part = layer.clone();
        part.masks.push(right.clone());
        let mut beyond = layer.clone();
        beyond.id = Uuid::now_v7();
        for (grouped, colour) in [(false, 0.2), (true, 0.0)] {
            let comp = s.doc.comp_mut(s.comp).unwrap();
            comp.background = LinearColour([colour, colour, colour, 1.0]);
            let group = lumit_core::group::LayerGroup {
                id: Uuid::now_v7(),
                name: "Unit".into(),
                label: 0,
                position: None,
                pass_through: false,
                retime: None,
                members: vec![over.id, part.id],
                effects: vec![effect("invert", &[], &[])],
            };
            comp.groups = grouped.then_some(group).into_iter().collect();
            let mut layers = vec![&over, &part];
            layers.extend(grouped.then_some(&beyond));
            let rgba = s.draw(&layers, 4);
            let ([a, b, c], [x, y, z]) = (cells(&rgba, 1), cells(&rgba, -1));
            let even = (x - y).abs() < 3.0 && (y - z).abs() < 3.0;
            if !even || !rises(if grouped { [c, b, a] } else { [a, b, c] }) {
                wrong.push((kind, grouped, [a, b, c], [x, y, z]));
            }
        }
        s.doc.comp_mut(s.comp).unwrap().groups.clear();
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn a_film_strip_shows_a_masked_and_painted_layer_as_it_is() {
    let Some(mut s) = Scene::new() else {
        return;
    };
    let half = WIDE as f64 / 2.0;
    for (kind, layer) in s.sources() {
        let mut plain = layer.clone();
        plain.effects = vec![strip(&[], &[])];
        let want = cells(&s.draw(&[&plain], 2), 1);
        let mut masked = plain.clone();
        let right = lumit_core::mask::Mask::rectangle(half, 0.0, half, HIGH as f64);
        masked.masks.push(right);
        let mut painted = plain.clone();
        let line = vec![(half / 2.0, 0.0), (half / 2.0, HIGH as f64)];
        let mut stroke = lumit_core::paint::PaintStroke::new("Black", line);
        (stroke.width, stroke.hardness) = (half, 1.0);
        stroke.colour = LinearColour([0.0, 0.0, 0.0, 1.0]);
        painted.paint.push(stroke);
        for (name, dressed) in [("masked", masked), ("painted", painted)] {
            for frame in [2, 4] {
                let rgba = s.draw(&[&dressed], frame);
                let (left, right) = (cells(&rgba, -1), cells(&rgba, 1));
                assert!(same(right, want), "{kind} {name} {right:?} {want:?}");
                let empty = left.iter().all(|v| *v + 3.0 < want[0]);
                assert!(empty, "{kind} {name} {left:?} {want:?}");
            }
        }
    }
}

#[test]
fn a_gap_in_a_sequence_is_blank_film() {
    use lumit_core::sequence::{Clip, ClipSource};
    let Some(mut s) = Scene::new() else {
        return;
    };
    let at = |n: i64| Rational::new(n, 30).unwrap();
    let LayerKind::Precomp { comp } = s.grey.kind else {
        return;
    };
    let mut sources = vec![("precomp", ClipSource::Comp(comp))];
    sources.extend(s.item.map(|item| ("footage", ClipSource::Footage(item))));
    for (kind, source) in sources {
        let first = Clip::new(source, at(8), at(12), at(0), at(4));
        let last = Clip::new(source, at(8), at(12), at(8), at(4));
        let clips = vec![first, last];
        let mut layer = matrix_layer(
            "Cut",
            LayerKind::Sequence {
                clips: clips.into(),
            },
            480,
            360,
        );
        layer.effects = vec![strip(&[], &[])];
        for frame in [1, 9] {
            let [a, gap, b] = cells(&s.draw(&[&layer], frame), 1);
            assert!((a - b).abs() < 3.0 && a > 30.0, "{kind} {frame} {a} {b}");
            assert!(gap + 20.0 < a, "{kind} {frame} {a} {gap}");
        }
    }
}

#[test]
fn a_film_strip_on_a_clip_is_the_one_its_layer_would_have() {
    use lumit_core::sequence::{Clip, ClipSource};
    let Some(mut s) = Scene::new() else {
        return;
    };
    let at = |n: i64| Rational::new(n, 30).unwrap();
    let LayerKind::Precomp { comp } = s.grey.kind else {
        return;
    };
    let mut sources = vec![("precomp", LayerKind::Precomp { comp })];
    sources.extend(s.item.map(|item| ("footage", LayerKind::Footage { item })));
    let shutter = [
        ("samples", 3.0),
        ("shutter_angle", 180.0),
        ("shutter_phase", 0.0),
    ];
    let above = [
        ("alone", None),
        (
            "held",
            Some(effect("posterize_time", &[("rate", 10.0)], &[])),
        ),
        ("blurred", Some(effect("accumulation_mb", &shutter, &[]))),
    ]
    .map(|(name, e)| (name, e.map(adjustment)));
    let (mut wrong, mut moved) = (Vec::new(), Vec::new());
    for (kind, played) in sources {
        let source = match played {
            LayerKind::Footage { item } => ClipSource::Footage(item),
            _ => ClipSource::Comp(comp),
        };
        let clip = |from: i64, long: i64, on: i64| {
            Clip::new(source, at(from), at(from + long), at(on), at(long))
        };
        let row = |clips: Vec<Clip>| {
            let clips = clips.into();
            matrix_layer("Cut", LayerKind::Sequence { clips }, 480, 360)
        };
        for (choices, masked) in [(&[][..], false), (PLAYS, false), (PLAYS, true)] {
            let film = strip(&[("step", 3.0)], choices);
            let half = WIDE as f64 / 2.0;
            let mask = lumit_core::mask::Mask::rectangle(half, 0.0, half, HIGH as f64);
            let mut worn = clip(4, 16, 6);
            worn.effects = vec![film.clone()];
            let mut layer = matrix_layer("Alone", played.clone(), 480, 360);
            layer.start_offset = CompTime(at(2));
            (layer.in_point, layer.out_point) = (CompTime(at(6)), CompTime(at(22)));
            layer.effects = vec![film];
            if masked {
                worn.masks.push(mask.clone());
                layer.masks.push(mask);
            }
            let cut = row(vec![clip(20, 4, 0), worn, clip(0, 4, 22)]);
            for (name, over) in &above {
                for frame in [6, 13, 21] {
                    let with = |under| Vec::from_iter(over.iter().chain([under]));
                    let want = s.draw(&with(&layer), frame);
                    let got = s.draw(&with(&cut), frame);
                    let far = want.iter().zip(&got);
                    let far = far.filter(|(a, b)| a.abs_diff(**b) > 2).count();
                    let (want, got) = (cells(&want, 1), cells(&got, 1));
                    if far > 0 || want[2] < 20.0 {
                        wrong.push((kind, choices, masked, name, frame, far, got, want));
                    }
                }
            }
        }
        let [first, last] = [0, 10].map(|on| {
            let mut worn = clip(4, 16, on);
            worn.effects = vec![strip(&[], &[])];
            worn
        });
        let mixed = row(vec![first, last]);
        let seen = [5, 13, 20].map(|frame| cells(&s.draw(&[&mixed], frame), 1));
        let still = rises(seen[0]) && seen.iter().all(|other| same(seen[0], *other));
        if !still {
            moved.push((kind, seen));
        }
    }
    assert!(wrong.is_empty() && moved.is_empty(), "{wrong:?} {moved:?}");
}
