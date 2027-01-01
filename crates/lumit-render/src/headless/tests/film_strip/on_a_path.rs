use super::*;
use lumit_core::anim::{Animation, Keyframe, SideInterp};
use lumit_core::expression::{ExpressionContext, OnLayer};
use lumit_core::fx::effects::film_strip::bed::Bed;
use lumit_core::fx::effects::film_strip::reel::Reel;
use lumit_core::model::{Layer, LightDef, LightKind, ShadowMode, TransformGroup};

const ACROSS_IT: &[[f64; 3]] = &[[20.0, 180.0, 0.0], [460.0, 180.0, 0.0]];
const SMALL: (&str, f64) = ("width", 90.0);

fn keyed(values: impl Iterator<Item = f64>) -> Property {
    let key = |(k, value)| Keyframe {
        time: Rational::new(k, 1).unwrap(),
        value,
        interp_in: SideInterp::Linear,
        interp_out: SideInterp::Linear,
    };
    Property {
        animation: Animation::Keyframed((0..).zip(values).map(key).collect()),
        ..Property::fixed(0.0)
    }
}

fn film(own: &[(&str, f64)], choices: &[(&str, u32)]) -> EffectInstance {
    let mut picked = choices.to_vec();
    picked.extend([("follow", 1), ("direction", 1)]);
    strip(own, &picked)
}

fn along(layer: &Layer, path: &[[f64; 3]], film: EffectInstance) -> Layer {
    let mut layer = layer.clone();
    let [x, y, z] = [0, 1, 2].map(|k| keyed(path.iter().map(|p| p[k])));
    let tr = &mut layer.transform;
    (tr.position_x, tr.position_y, tr.position_z) = (x, y, z);
    layer.switches.three_d = true;
    layer.effects = vec![film];
    layer
}

fn camera(at: [f64; 3]) -> Layer {
    let kind = LayerKind::Camera {
        zoom: Property::fixed(600.0),
        solve_link: None,
        correction_base: None,
        options: Default::default(),
    };
    placed(matrix_layer("Camera", kind, 480, 360), at)
}

fn lamp(at: [f64; 3]) -> Layer {
    let kind = LayerKind::Light {
        light: Box::new(LightDef {
            kind: LightKind::Point,
            casts_shadows: true,
            ..LightDef::default()
        }),
    };
    placed(matrix_layer("Light", kind, 480, 360), at)
}

fn placed(mut layer: Layer, [x, y, z]: [f64; 3]) -> Layer {
    layer.transform = TransformGroup::default();
    layer.transform.position_x = Property::fixed(x);
    layer.transform.position_y = Property::fixed(y);
    layer.transform.position_z = Property::fixed(z);
    layer
}

impl Scene {
    fn card(&mut self, [w, h]: [u32; 2], colour: [f32; 3], at: [f64; 3]) -> Layer {
        let def = Uuid::now_v7();
        self.doc.items.push(ProjectItem::Solid(SolidDef {
            id: def,
            name: "Card".into(),
            colour: LinearColour([colour[0], colour[1], colour[2], 1.0]),
            width: w,
            height: h,
            extra: serde_json::Map::new(),
        }));
        let mut card = matrix_layer("Card", LayerKind::Solid { def }, w, h);
        card.switches.three_d = true;
        card.transform.position_x = Property::fixed(at[0]);
        card.transform.position_y = Property::fixed(at[1]);
        card.transform.position_z = Property::fixed(at[2]);
        card
    }

    fn on_blue(mut self) -> Self {
        self.doc.comp_mut(self.comp).unwrap().background = LinearColour([0.0, 0.0, 1.0, 1.0]);
        self
    }

    fn laid(&mut self, layer: &Layer, t: f64) -> (Bed, Reel) {
        self.doc.comp_mut(self.comp).unwrap().layers = vec![layer.clone()];
        let context = ExpressionContext {
            document: Arc::new(self.doc.clone()),
            comp: Some(self.comp),
            layer: Some(layer.id),
            comp_time: t,
            ..ExpressionContext::detached()
        };
        let _on = OnLayer::at(Arc::new(context), t);
        let strip = &layer.effects[0];
        (Bed::of(strip, t).unwrap(), Reel::of(strip, t, 30.0))
    }
}

fn level(rgba: &[u8], x: f64, y: f64) -> f64 {
    let (x, y) = (x as usize, y as usize);
    let texel = |k: usize| rgba[((y + k / 4 - 2) * WIDE + x + k % 4 - 2) * 4 + 1];
    (0..16).map(|k| f64::from(texel(k)) / 16.0).sum()
}

fn level_of_row(rgba: &[u8], y: usize) -> f64 {
    let row = &rgba[(y * WIDE + 100) * 4..][..280 * 4];
    row.chunks_exact(4).map(|p| f64::from(p[1])).sum::<f64>() / 280.0
}

fn tall(rgba: &[u8], x: usize) -> usize {
    let lit = |y: &usize| {
        let p = &rgba[(y * WIDE + x) * 4..][..3];
        p[2] < 235 || p[1] > 20
    };
    let first = (0..HIGH).find(lit);
    let last = (0..HIGH).rev().find(lit);
    first.zip(last).map_or(0, |(a, b)| b - a + 1)
}

#[test]
fn every_picture_on_a_path_shows_its_own_frame() {
    let Some(mut s) = Scene::new() else {
        return;
    };
    let turned = effect("invert", &[], &[]);
    let mut wrong = Vec::new();
    for (kind, source) in s.sources() {
        for (choices, own) in [
            (&[][..], &[SMALL][..]),
            (PLAYS, &[SMALL, ("speed", 2.0)]),
            (&[], &[SMALL, ("position", 0.4), ("twist", 0.0)]),
        ] {
            for above in [false, true] {
                for frame in [2, 9] {
                    let mut layer = along(&source, ACROSS_IT, film(own, choices));
                    let (bed, reel) = s.laid(&layer, frame as f64 / 30.0);
                    if above {
                        layer.effects.insert(0, turned.clone());
                    }
                    let rgba = s.draw(&[&layer], frame);
                    let start = f64::from(reel.base) + f64::from(reel.at);
                    let mut seen = Vec::new();
                    for n in -8..16 {
                        let at = (f64::from(n) + 0.5 - start) / bed.ribbon.front * bed.pitch;
                        let source = reel.shown(i64::from(n)) + reel.now;
                        if (30.0..410.0).contains(&at) && (0..24).contains(&source) {
                            seen.push((source / 4, level(&rgba, 20.0 + at, 180.0)));
                        }
                    }
                    let agrees = |a: &(i32, f64), b: &(i32, f64)| {
                        let way = if above { a.0 - b.0 } else { b.0 - a.0 };
                        match way.signum() {
                            0 => (a.1 - b.1).abs() < 3.0,
                            _ if a.1.min(b.1) > 250.0 => true,
                            way => (b.1 - a.1) * f64::from(way) > 2.0,
                        }
                    };
                    let right = seen.iter().all(|a| seen.iter().all(|b| agrees(a, b)));
                    if !right || seen.len() < 2 {
                        wrong.push((kind, choices, own, above, frame, seen));
                    }
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn a_picture_kept_from_the_last_frame_is_the_one_made_afresh() {
    let Some(mut s) = Scene::new() else {
        return;
    };
    let turned = effect("invert", &[], &[]);
    for (kind, source) in s.sources() {
        for above in [false, true] {
            let mut layer = along(&source, ACROSS_IT, film(&[SMALL], &[]));
            if above {
                layer.effects.insert(0, turned.clone());
            }
            let mut drawn = |frames: &[u64]| {
                let parts = s.r.parts.as_ref().unwrap();
                parts.flow.take();
                parts.fx_cache.borrow_mut().clear();
                let mut all = Vec::new();
                for &frame in frames {
                    let rgba = s.draw(&[&layer], frame);
                    let flow = &s.r.parts.as_ref().unwrap().flow;
                    all.push((rgba, flow.borrow().film_cells()));
                }
                all
            };
            let afresh = drawn(&[5]).remove(0).0;
            let [(_, before), (kept, after)] = drawn(&[4, 5]).try_into().unwrap();
            assert!(kept == afresh, "{kind} {above}");
            let new = after.iter().filter(|id| !before.contains(id)).count();
            assert!(new * 2 < before.len(), "{kind} {above}: {new} {before:?}");
        }
    }
}

#[test]
fn film_that_cannot_follow_is_the_flat_strip() {
    use lumit_core::sequence::{Clip, ClipSource};
    let Some(mut s) = Scene::new() else {
        return;
    };
    let LayerKind::Precomp { comp } = s.grey.kind else {
        return;
    };
    let grey = s.grey.clone();
    let mut drawn = |follow: u32| {
        let film = strip(&[SMALL], &[("follow", follow), ("direction", 1)]);
        let still = along(&grey, &ACROSS_IT[..1], film.clone());
        let mut flat = along(&grey, ACROSS_IT, film.clone());
        flat.switches.three_d = false;
        let mut over = along(&grey, ACROSS_IT, film.clone());
        (over.id, over.kind) = (Uuid::now_v7(), LayerKind::Adjustment);
        let at = |n: i64| Rational::new(n, 30).unwrap();
        let mut clip = Clip::new(ClipSource::Comp(comp), at(0), at(24), at(0), at(24));
        clip.effects = vec![film];
        let clips = vec![clip].into();
        let cut = matrix_layer("Cut", LayerKind::Sequence { clips }, 480, 360);
        let cut = along(&cut, ACROSS_IT, effect("invert", &[], &[]));
        [vec![&still], vec![&flat], vec![&over, &grey], vec![&cut]].map(|l| s.draw(&l, 4))
    };
    let (off, on) = (drawn(0), drawn(1));
    for (k, (off, on)) in off.iter().zip(&on).enumerate() {
        assert!(off == on, "{k}");
        assert!(off.chunks_exact(4).any(|p| p[1] > 20), "{k}");
    }
}

#[test]
fn film_on_a_path_is_in_the_scene() {
    let Some(mut s) = Scene::new().map(Scene::on_blue) else {
        return;
    };
    let grey = s.grey.clone();
    let far = [[-400.0, 180.0, 600.0], [880.0, 180.0, 600.0]];
    let layer = along(&grey, &far, film(&[SMALL], &[]));
    let sizes = [-600.0, 0.0].map(|z| {
        let camera = camera([240.0, 180.0, z]);
        tall(&s.draw(&[&camera, &layer], 4), 240)
    });
    assert!(sizes[0].abs_diff(46) <= 2, "{sizes:?}");
    assert!(sizes[1].abs_diff(93) <= 3, "{sizes:?}");

    let near = s.card([60, 60], [1.0, 0.0, 0.0], [120.0, 180.0, -40.0]);
    let behind = s.card([60, 60], [1.0, 0.0, 0.0], [360.0, 180.0, 40.0]);
    let layer = along(&grey, ACROSS_IT, film(&[SMALL], &[]));
    let rgba = s.draw(&[&layer, &near, &behind], 4);
    let red = |x: usize| {
        let p = &rgba[(180 * WIDE + x) * 4..][..3];
        p[0] > 200 && p[1] < 40
    };
    assert!(red(110) && !red(360));
}

#[test]
fn film_on_a_path_takes_light_and_throws_a_shadow_with_holes_in_it() {
    let Some(mut s) = Scene::new() else {
        return;
    };
    let wall = s.card([960, 720], [0.5, 0.5, 0.5], [240.0, 180.0, 150.0]);
    let high = [[20.0, 110.0, 0.0], [460.0, 110.0, 0.0]];
    let mut layer = along(
        &s.grey.clone(),
        &high,
        film(&[SMALL, ("backlight", 0.0)], &[]),
    );
    let light = lamp([240.0, -100.0, -300.0]);
    let mut draw = |casts: ShadowMode, layer: &mut Layer| {
        layer.transform.material.casts_shadows = casts;
        s.draw(&[&light, &wall, layer], 4)
    };
    let (lit, dark) = (
        draw(ShadowMode::Off, &mut layer),
        draw(ShadowMode::On, &mut layer),
    );
    let across = |rgba: &[u8], y: usize| -> Vec<u8> {
        let row = &rgba[y * WIDE * 4..][..WIDE * 4];
        row.chunks_exact(4).map(|p| p[1]).collect()
    };
    let shaded = |y: usize| {
        let (lit, dark) = (across(&lit, y), across(&dark, y));
        let under = |(a, b): (&u8, &u8)| b.saturating_add(20) < *a;
        lit[140..340]
            .iter()
            .zip(&dark[140..340])
            .map(under)
            .collect::<Vec<bool>>()
    };
    let rows: Vec<Vec<bool>> = (160..340).map(shaded).collect();
    let count = |row: &Vec<bool>| row.iter().filter(|on| **on).count();
    let most = rows.iter().map(count).max().unwrap_or(0);
    assert_eq!(
        most,
        200,
        "{:?}",
        rows.iter().map(count).collect::<Vec<_>>()
    );
    let broken = |row: &&Vec<bool>| (40..180).contains(&count(row));
    assert!(
        rows.iter().filter(broken).count() >= 4,
        "no holes in the shadow"
    );
    assert_eq!(rows.last().map(count), Some(0));

    let away = lamp([240.0, 180.0, 900.0]);
    let at = |s: &mut Scene, light: &Layer| level(&s.draw(&[light, &layer], 4), 240.0, 110.0);
    let near = lamp([240.0, 110.0, -300.0]);
    let (front, back) = (at(&mut s, &near), at(&mut s, &away));
    assert!(front > back + 5.0, "{front} {back}");
}

#[test]
fn effects_after_film_on_a_path_work_on_the_whole_film() {
    let Some(mut s) = Scene::new().map(Scene::on_blue) else {
        return;
    };
    let grey = s.grey.clone();
    let plain = along(&grey, ACROSS_IT, film(&[SMALL], &[]));
    let mut turned = plain.clone();
    turned.effects.push(effect("invert", &[], &[]));
    let [plain, turned] = [plain, turned].map(|layer| s.draw(&[&layer], 4));
    assert!(tall(&plain, 240).abs_diff(93) <= 3);
    assert!(tall(&turned, 240).abs_diff(93) <= 3);
    let edge = |rgba: &[u8]| level_of_row(rgba, 180 - 43);
    let (plain, turned) = (edge(&plain), edge(&turned));
    assert!(turned > plain + 60.0, "{turned} {plain}");
}

#[test]
fn film_on_a_path_is_the_same_film_at_half_size() {
    let Some(mut s) = Scene::new() else {
        return;
    };
    let layer = along(&s.grey.clone(), ACROSS_IT, film(&[SMALL], &[]));
    let full = s.draw(&[&layer], 4);
    let doc = Arc::new(s.doc.clone());
    let (half, w, _) = s.r.render_rgba(&doc, s.comp, 4, 0.5).unwrap();
    let of = |rgba: &[u8], wide: usize, step: usize, x: usize, y: usize| -> f64 {
        let n = 8 / step;
        let texel = |k: usize| rgba[((y / step + k / n) * wide + x / step + k % n) * 4 + 1];
        (0..n * n).map(|k| f64::from(texel(k))).sum::<f64>() / (n * n) as f64
    };
    let spots = (0..WIDE / 8).flat_map(|x| (0..HIGH / 8).map(move |y| (x * 8, y * 8)));
    let apart = |(x, y)| (of(&full, WIDE, 1, x, y) - of(&half, w as usize, 2, x, y)).abs();
    let far = spots.map(apart).fold(0.0, f64::max);
    assert!(far < 24.0, "{far}");
}

#[test]
fn film_on_a_path_draws_after_an_older_renderer_closes() {
    let older = HeadlessRenderer::new();
    let Some(mut s) = Scene::new().map(Scene::on_blue) else {
        return;
    };
    let grey = s.grey.clone();
    s.doc.comp_mut(s.comp).unwrap().layers = vec![grey.clone()];
    let doc = Arc::new(s.doc.clone());
    older.unwrap().render_rgba(&doc, s.comp, 4, 1.0).unwrap();
    let layer = along(&grey, ACROSS_IT, film(&[SMALL], &[]));
    assert!(tall(&s.draw(&[&layer], 4), 240).abs_diff(93) <= 3);
}
