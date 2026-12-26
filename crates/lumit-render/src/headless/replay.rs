use super::*;
use lumit_core::time::FrameRate;

pub(super) fn resident_frames(
    renderer: &HeadlessRenderer,
) -> impl Iterator<Item = &crate::decode::CompLayerPixels> {
    renderer
        .retained
        .iter()
        .flat_map(|frame| &frame.pixels.layers)
        .filter(|layer| layer.source.texture().is_some())
}

pub(super) fn compare(
    renderer: &mut HeadlessRenderer,
    doc: &Document,
    id: Uuid,
    quality: Quality,
    fps: (i32, i32),
) -> Result<(), String> {
    let mut doc = doc.clone();
    let comp = doc.comp_mut(id).ok_or("missing composition")?;
    comp.layers
        .retain(|layer| matches!(layer.kind, LayerKind::Sequence { .. }));
    comp.layers.truncate(1);
    comp.frame_rate = FrameRate::new(fps.0 as u32, fps.1 as u32).map_err(|e| e.to_string())?;
    let count = 72.min(u64::from(comp.frame_rate.num()) * 4 / u64::from(comp.frame_rate.den()));
    if count < 2 {
        return Err("reverse comparison needs at least two frames".into());
    }
    renderer.set_frame_texture_budget(0);
    renderer.set_effect_cache_budget(0);
    let doc = Arc::new(doc);
    let render = |renderer: &mut HeadlessRenderer,
                  doc: &Arc<Document>,
                  frame: u64|
     -> Result<blake3::Hash, String> {
        let (bytes, _, _) = renderer.render_preview(doc, id, frame, quality, 1.)?;
        if resident_frames(renderer).count() != 1 {
            return Err(format!("missing resident video at {frame}"));
        }
        Ok(blake3::hash(&bytes))
    };
    let reference = (0..count)
        .map(|frame| render(renderer, &doc, frame))
        .collect::<Result<Vec<_>, _>>()?;
    renderer.clear_decoded();
    for frame in (0..count).rev() {
        renderer.prefetch_wants(&doc, id, frame.saturating_sub(1), quality);
        assert_eq!(
            render(renderer, &doc, frame)?,
            reference[frame as usize],
            "reverse frame {frame}"
        );
        if frame == count / 2 {
            renderer.clear_decoded();
            assert_eq!(render(renderer, &doc, 1)?, reference[1]);
        }
    }
    renderer.clear_decoded();
    if count >= 48 {
        let mut ramp = (*doc).clone();
        let comp = ramp.comp_mut(id).ok_or("missing composition")?;
        let time = |n| {
            comp.frame_rate
                .time_of_frame(n)
                .map(|t| t.0)
                .map_err(|e| e.to_string())
        };
        let LayerKind::Sequence { clips } = &mut comp.layers[0].kind else {
            return Err("expected footage".into());
        };
        let clip = clips.iter_mut().next().ok_or("missing clip")?;
        let mut curve = clip.effective_retime();
        let lumit_core::anim::Animation::Keyframed(keys) = &mut curve.animation else {
            return Err("expected source keys".into());
        };
        let first = keys[0];
        keys.clear();
        for (frame, source) in [(0, 0), (12, 12), (16, 12), (24, 4), (36, 16), (44, 0)] {
            let mut key = first;
            key.time = time(frame)?;
            key.value = clip
                .source_in
                .checked_add(time(source)?)
                .map_err(|e| e.to_string())?
                .to_f64();
            keys.push(key);
        }
        clip.retime = Some(curve);
        let ramp = Arc::new(ramp);
        for frame in 0..=44 {
            renderer.prefetch_wants(&ramp, id, frame + 4, quality);
            let source = match frame {
                0..=12 => frame,
                13..=16 => 12,
                17..=24 => 28 - frame,
                25..=36 => frame - 20,
                _ => 2 * (44 - frame),
            };
            assert_eq!(
                render(renderer, &ramp, frame)?,
                reference[source as usize],
                "retimed frame {frame}"
            );
        }
        renderer.clear_decoded();
    }
    Ok(())
}
