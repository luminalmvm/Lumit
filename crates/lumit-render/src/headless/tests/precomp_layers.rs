use super::*;

/// **A precomp set as a track matte must actually gate the layer**.
///
/// The regression: a comp has no pixels until it is rendered, so the draw
/// builder's `pixels_for` answered None for a Precomp matte source and the
/// whole matte quietly disappeared — the consumer drew everywhere, as if
/// no matte had been set. An earlier fix closed the same hole for the
/// *layer-input* mattes (a flare source, a DoF depth pass); the track
/// matte, which is how everyone actually reaches for a precomp matte,
/// still had it.
///
/// The scene: a full-frame red solid matted by a hidden precomp layer whose
/// own 16×16 blue solid covers the LEFT half of a 32×16 comp. Red survives
/// where the precomp has alpha and nowhere else.
///
/// Also at half scale, where the comp is realised at half size. It used to
/// be padded back to full size rather than stretched, so the matte shrank
/// into the middle of its square and the corner went dark.
#[test]
fn a_precomp_track_matte_gates_the_layer() {
    let mut r = match HeadlessRenderer::shared() {
        Ok(r) => r,
        Err(_) => {
            lumit_gpu::no_adapter();
            return;
        }
    };
    let (cw, ch) = (32u32, 16u32);
    let (mut doc, comp_id, _) = matrix_base(cw, ch, LinearColour([0.8, 0.1, 0.1, 1.0]));
    let (child_doc, child_id, _) = matrix_base(16, 16, LinearColour([0.1, 0.2, 0.9, 1.0]));
    for item in child_doc.items {
        doc.items.push(item);
    }
    let mut matte = matrix_layer("Matte", LayerKind::Precomp { comp: child_id }, 16, 16);
    matte.switches.visible = false;
    let matte_id = matte.id;
    {
        let comp = doc.comp_mut(comp_id).unwrap();
        comp.layers[0].matte = Some(lumit_core::model::MatteRef {
            layer: matte_id,
            channel: lumit_core::model::MatteChannel::Alpha,
            inverted: false,
            source: lumit_core::model::LayerInputSource::default(),
        });
        let mut middle = matrix_layer("Middle", comp.layers[0].kind.clone(), cw, ch);
        middle.switches.visible = false;
        middle.matte = comp.layers[0].matte;
        comp.layers[0].matte.as_mut().unwrap().layer = middle.id;
        comp.layers.push(middle);
        comp.layers.push(matte);
    }

    let doc = std::sync::Arc::new(doc);
    let half = Quality {
        auto_res: true,
        display_scale: 0.5,
        ..Quality::default()
    };
    for quality in [Quality::default(), half] {
        let (rgba, w, h) = r
            .render_preview(&doc, comp_id, 0, quality, 1.0)
            .expect("render");
        let at = |x: u32, y: u32| {
            let i = (((y * h / ch) * w + x * w / cw) * 4) as usize;
            (rgba[i], rgba[i + 1], rgba[i + 2], rgba[i + 3])
        };
        for (x, y) in [(8, 8), (2, 2)] {
            let (lr, _lg, _lb, la) = at(x, y);
            assert!(
                lr > 150,
                "red should survive under the matte at {x},{y}, got {lr}"
            );
            assert_eq!(la, 255, "and it should be opaque there");
        }
        let (rr, rg, rb, _ra) = at(24, 8);
        assert!(
            rr < 30 && rg < 30 && rb < 30,
            "outside the precomp matte the layer must be gated out, got {:?}",
            (rr, rg, rb)
        );
    }
}

#[test]
fn a_luma_matte_takes_its_sources_layer_styles() {
    let mut r = match HeadlessRenderer::shared() {
        Ok(r) => r,
        Err(_) => {
            lumit_gpu::no_adapter();
            return;
        }
    };
    let white = LinearColour([1.0, 1.0, 1.0, 1.0]);
    let stroke = |grey: f64, position: u32| {
        let mut style = lumit_core::fx::builtins::instantiate("style_stroke").expect("stroke");
        for p in &mut style.params {
            match p.id.as_str() {
                "stroke_colour" => {
                    p.value = lumit_core::model::EffectValue::Colour(
                        [grey, grey, grey, 1.0].map(lumit_core::anim::Property::fixed),
                    );
                }
                "size" => {
                    p.value = lumit_core::model::EffectValue::Float(
                        lumit_core::anim::Property::fixed(8.0),
                    );
                }
                "position" => p.value = lumit_core::model::EffectValue::Choice(position),
                _ => {}
            }
        }
        style
    };
    for (precomp, outside) in [(false, false), (true, false), (false, true)] {
        let (cw, ch) = (64u32, 32u32);
        let (mut doc, comp_id, _) = matrix_base(cw, ch, LinearColour([0.8, 0.1, 0.1, 1.0]));
        let (mut child_doc, child_id, child_solid) = matrix_base(32, 32, white);
        let square = lumit_core::mask::Mask::rectangle(6.0, 6.0, 20.0, 20.0);
        if precomp {
            child_doc.comp_mut(child_id).unwrap().layers[0]
                .masks
                .push(square.clone());
        }
        for item in child_doc.items {
            doc.items.push(item);
        }
        let kind = if precomp {
            LayerKind::Precomp { comp: child_id }
        } else {
            LayerKind::Solid { def: child_solid }
        };
        let mut matte = matrix_layer("Matte", kind, 32, 32);
        matte.switches.visible = false;
        if !precomp && !outside {
            matte.masks.push(square);
        }
        matte.styles = vec![if outside {
            stroke(1.0, 0)
        } else {
            stroke(0.0, 1)
        }];
        let matte_id = matte.id;
        {
            let comp = doc.comp_mut(comp_id).unwrap();
            comp.layers[0].matte = Some(lumit_core::model::MatteRef {
                layer: matte_id,
                channel: lumit_core::model::MatteChannel::Luma,
                inverted: false,
                source: lumit_core::model::LayerInputSource::default(),
            });
            comp.layers.push(matte);
        }
        let doc = std::sync::Arc::new(doc);
        let half = Quality {
            auto_res: true,
            display_scale: 0.5,
            ..Quality::default()
        };
        for (quality, name) in [(Quality::default(), "full"), (half, "half")] {
            let (rgba, w, h) = r
                .render_preview(&doc, comp_id, 0, quality, 1.0)
                .expect("render");
            let red = |x: u32, y: u32| rgba[(((y * h / ch) * w + x * w / cw) * 4) as usize];
            let case = format!("precomp {precomp} outside {outside} {name}");
            if outside {
                assert!(
                    red(36, 16) > 150,
                    "{case}: the white stroke reaches past the solid's edge, got {}",
                    red(36, 16)
                );
                assert!(
                    red(44, 16) < 40,
                    "{case}: and ends 8 px out, got {}",
                    red(44, 16)
                );
                continue;
            }
            assert!(
                red(16, 16) > 150,
                "{case}: red shows inside the white, got {}",
                red(16, 16)
            );
            assert!(
                red(23, 16) < 40,
                "{case}: the black stroke holds red back, got {}",
                red(23, 16)
            );
            assert!(
                red(16, 8) < 40,
                "{case}: on the top edge too, got {}",
                red(16, 8)
            );
        }
    }
}

/// **A paint stroke on a Precomp layer must reach the picture**.
///
/// Every other kind of layer is painted in its own raster before it is
/// uploaded; a Precomp has no raster until it is rendered, so its strokes
/// were built into the draw list, carried nowhere, and quietly dropped —
/// the brush drew a Timeline row and no pixels. The realiser now stamps
/// them into the nested picture with the same `apply_strokes` every other
/// layer goes through.
///
/// The scene: a 32×32 precomp of solid white inside a black comp, with one
/// fat red dab in the middle of the precomp layer. The middle is red; a
/// corner of the precomp is still white.
#[test]
fn a_paint_stroke_on_a_precomp_layer_reaches_the_picture() {
    let mut r = match HeadlessRenderer::shared() {
        Ok(r) => r,
        Err(_) => {
            lumit_gpu::no_adapter();
            return;
        }
    };
    let (cw, ch) = (32u32, 32u32);
    let white = LinearColour([1.0, 1.0, 1.0, 1.0]);
    let (mut doc, comp_id, _) = matrix_base(cw, ch, LinearColour([0.0, 0.0, 0.0, 1.0]));
    let (child_doc, child_id, _) = matrix_base(cw, ch, white);
    for item in child_doc.items {
        doc.items.push(item);
    }
    let mut pre = matrix_layer("Nested", LayerKind::Precomp { comp: child_id }, cw, ch);
    let mut stroke = lumit_core::paint::PaintStroke::new("Brush 1", vec![(16.0, 16.0)]);
    stroke.width = 12.0;
    stroke.hardness = 1.0;
    stroke.colour = LinearColour([1.0, 0.0, 0.0, 1.0]);
    pre.paint.push(stroke);
    doc.comp_mut(comp_id).unwrap().layers.insert(0, pre);

    let (rgba, w, _h) = r
        .render_rgba(&std::sync::Arc::new(doc.clone()), comp_id, 0, 1.0)
        .expect("render");
    let at = |x: u32, y: u32| {
        let i = ((y * w + x) * 4) as usize;
        (rgba[i], rgba[i + 1], rgba[i + 2])
    };
    let (mr, mg, mb) = at(16, 16);
    assert!(
        mr > 200 && mg < 60 && mb < 60,
        "the dab must land on the precomp's picture, got {:?}",
        (mr, mg, mb)
    );
    let (cr, cg, cb) = at(2, 2);
    assert!(
        cr > 200 && cg > 200 && cb > 200,
        "and only under the brush — the corner stays white, got {:?}",
        (cr, cg, cb)
    );

    let invert = lumit_core::fx::builtins::instantiate("invert").expect("effect");
    doc.comp_mut(comp_id).unwrap().layers[0]
        .effects
        .push(invert);
    r.keep_effect_outputs(true);
    for (colour, want) in [
        ([1.0, 0.0, 0.0, 1.0], [0, 255, 255]),
        ([0.0, 1.0, 0.0, 1.0], [255, 0, 255]),
    ] {
        doc.comp_mut(comp_id).unwrap().layers[0].paint[0].colour = LinearColour(colour);
        let (rgba, w, _) = r
            .render_rgba(&std::sync::Arc::new(doc.clone()), comp_id, 0, 1.0)
            .expect("render");
        let got = &rgba[((16 * w + 16) * 4) as usize..][..3];
        assert!(
            got.iter().zip(want).all(|(a, b)| a.abs_diff(b) < 60),
            "an effect reads the stroke as it is now: {got:?}, not {want:?}"
        );
    }
}

#[test]
fn a_stroke_on_a_precomp_leaves_the_light_beside_it_alone() {
    let Ok(mut r) = HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    let colour = LinearColour([1.0, 0.3, 0.6, 1.0]);
    let (mut doc, comp, _) = matrix_base(32, 32, LinearColour([0.0, 0.0, 0.0, 1.0]));
    let (mut inside, child, _) = matrix_base(32, 32, colour);
    let mut exposure = lumit_core::fx::builtins::instantiate("exposure").expect("effect");
    for param in exposure.params.iter_mut().filter(|p| p.id == "stops") {
        param.value = lumit_core::model::EffectValue::Float(Property::fixed(1.5));
    }
    let comp_inside = inside.comp_mut(child).unwrap();
    comp_inside.layers[0].effects.push(exposure);
    doc.items.extend(inside.items);
    let mut pre = matrix_layer("Nested", LayerKind::Precomp { comp: child }, 32, 32);
    let mut stroke = lumit_core::paint::PaintStroke::new("Brush 1", vec![(16.0, 16.0)]);
    stroke.width = 12.0;
    stroke.hardness = 1.0;
    stroke.colour = LinearColour([1.0; 4]);
    doc.comp_mut(comp).unwrap().layers.insert(0, pre);
    let mut at = |doc: &Document, x: usize| {
        let doc = std::sync::Arc::new(doc.clone());
        let (px, w, _) = r
            .render_preview_linear(&doc, comp, 0, Quality::default())
            .expect("render");
        [0, 1, 2].map(|c| px[(x * w as usize + x) * 4 + c])
    };
    let clear = at(&doc, 2);
    assert!(clear[0] > 2.0, "{clear:?}");
    doc.comp_mut(comp).unwrap().layers[0].paint.push(stroke);
    assert_eq!(at(&doc, 2), clear);
    let painted = at(&doc, 16);
    assert!(
        painted.iter().all(|c| (c - 1.0).abs() < 0.01),
        "{painted:?}"
    );
}

#[test]
fn accumulation_on_a_precomp_blurs_the_movement_inside_it() {
    let Ok(mut r) = HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    let (w, h) = (96u32, 16u32);
    let (mut doc, moving, solid) = matrix_base(w, h, LinearColour([1.0, 1.0, 1.0, 1.0]));
    let key = |time, value| lumit_core::anim::Keyframe {
        time: Rational::new(time, 1).unwrap(),
        value,
        interp_in: lumit_core::anim::SideInterp::Linear,
        interp_out: lumit_core::anim::SideInterp::Linear,
    };
    let mut mover = matrix_layer("Mover", LayerKind::Solid { def: solid }, w, h);
    mover.transform.position_x.animation =
        lumit_core::anim::Animation::Keyframed(vec![key(0, 0.0), key(1, 600.0)]);
    doc.comp_mut(moving).unwrap().layers = vec![mover.clone()];
    let blur = || lumit_core::fx::builtins::instantiate("accumulation_mb").expect("effect");
    let mut shutter = matrix_layer("Shutter", LayerKind::Adjustment, w, h);
    shutter.effects.push(blur());
    let precomp = |comp, on: bool| {
        let mut layer = matrix_layer("Precomp", LayerKind::Precomp { comp }, w, h);
        layer.effects.extend(on.then(blur));
        layer.switches.collapse = true;
        layer
    };
    let mut comp_of = |name: &str, layers: Vec<lumit_core::model::Layer>| {
        let id = push_comp(&mut doc, name, w, h);
        doc.comp_mut(id).unwrap().layers = layers;
        id
    };
    let loose = comp_of("Loose", vec![shutter, mover]);
    let inside = comp_of("Inside", vec![precomp(moving, true)]);
    let deeper = comp_of("Deeper", vec![precomp(inside, false)]);
    let twice = comp_of("Twice", vec![precomp(loose, true)]);
    let sharp = comp_of("Sharp", vec![precomp(moving, false)]);
    let mut card = matrix_layer("Card", LayerKind::Solid { def: solid }, w, h);
    let middle = f64::from(h) / 2.0;
    let mut stroke =
        lumit_core::paint::PaintStroke::new("Line", vec![(0.0, middle), (600.0, middle)]);
    stroke.width = 12.0;
    stroke.hardness = 1.0;
    stroke.colour = LinearColour([0.0, 0.0, 0.0, 1.0]);
    stroke.end.animation = lumit_core::anim::Animation::Keyframed(vec![key(0, 0.0), key(1, 100.0)]);
    card.paint.push(stroke);
    let drawn = comp_of("Drawn", vec![card]);
    let painted = [false, true].map(|on| comp_of("Painted", vec![precomp(drawn, on)]));

    let doc = std::sync::Arc::new(doc);
    let mut row = |comp, frame| -> Vec<u8> {
        let (px, w, _) = r
            .render_preview(&doc, comp, frame, Quality::default(), 1.0)
            .expect("render");
        let at = (h / 2 * w * 4) as usize;
        px[at..at + (w * 4) as usize]
            .chunks_exact(4)
            .map(|p| p[0])
            .collect()
    };
    let part = |row: &[u8]| row.iter().filter(|v| (10..245).contains(*v)).count();
    for comp in [inside, loose] {
        let first = row(comp, 0);
        assert!(first[..30].iter().all(|v| *v > 250), "{first:?}");
    }
    let [crisp, smeared] = painted.map(|comp| row(comp, 2));
    assert!(
        part(&smeared) >= part(&crisp) + 4,
        "a stroke being drawn is smeared:\n{crisp:?}\n{smeared:?}"
    );
    for frame in [1, 2] {
        let want = row(loose, frame);
        assert!(part(&want) >= 4, "the edge is smeared: {want:?}");
        assert!(want[..30].iter().all(|v| *v > 250), "at full brightness");
        assert!(
            part(&row(sharp, frame)) <= 1,
            "and sharp without the effect"
        );
        for comp in [inside, deeper, twice] {
            let got = row(comp, frame);
            assert!(
                want.iter().zip(&got).all(|(a, b)| a.abs_diff(*b) <= 2),
                "frame {frame}\n{want:?}\n{got:?}"
            );
        }
    }
}

#[test]
fn a_precomp_used_as_a_matte_is_cut_by_its_own_masks() {
    use lumit_core::model::{EffectValue, LayerInputSource, MatteChannel, MatteRef};
    let Ok(mut r) = HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    let (cw, ch) = (32u32, 16u32);
    let mut red = |in_effect: bool, source: LayerInputSource| {
        let (mut doc, comp_id, _) = matrix_base(cw, ch, LinearColour([0.2, 0.0, 0.0, 1.0]));
        let (child, child_id, _) = matrix_base(cw, ch, LinearColour([1.0; 4]));
        doc.items.extend(child.items);
        let mut matte = matrix_layer("Matte", LayerKind::Precomp { comp: child_id }, cw, ch);
        matte.switches.visible = false;
        let left = lumit_core::mask::Mask::rectangle(0.0, 0.0, 16.0, 16.0);
        matte.masks.push(left);
        let comp = doc.comp_mut(comp_id).unwrap();
        if in_effect {
            let mut lift = lumit_core::fx::builtins::instantiate("exposure").unwrap();
            for p in &mut lift.params {
                if p.id == "stops" {
                    p.value = EffectValue::Float(lumit_core::anim::Property::fixed(1.0));
                } else if p.id == lumit_core::fx::schema::MATTE_PARAM {
                    p.value = EffectValue::Layer(Some(matte.id));
                }
            }
            comp.layers[0].effects = vec![lift];
        } else {
            comp.layers[0].matte = Some(MatteRef {
                layer: matte.id,
                channel: MatteChannel::Alpha,
                inverted: false,
                source,
            });
        }
        comp.layers.push(matte);
        let (rgba, w, _) = r
            .render_rgba(&std::sync::Arc::new(doc), comp_id, 0, 1.0)
            .expect("render");
        [8, 24].map(|x| rgba[((8 * w + x) * 4) as usize])
    };
    let plain = lumit_core::pixels::srgb_encode(0.2);
    let [inside, outside] = red(false, LayerInputSource::EffectsAndMasks);
    assert_eq!((inside, outside), (plain, 0), "a track matte");
    let [inside, outside] = red(false, LayerInputSource::None);
    assert_eq!((inside, outside), (plain, plain), "with its masks left out");
    let [inside, outside] = red(true, LayerInputSource::default());
    assert!(inside > plain, "an effect's matte lifts inside the mask");
    assert_eq!(outside, plain, "and nowhere else");
}
