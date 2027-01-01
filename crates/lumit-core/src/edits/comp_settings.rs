use super::*;

impl Default for CompSettings {
    fn default() -> Self {
        use lumit_core::time::{Duration, FrameRate};
        let blur = lumit_core::model::MotionBlur::default();
        CompSettings {
            name: String::new(),
            width: 1920,
            height: 1080,
            frame_rate: FrameRate::new(60, 1).unwrap_or(FrameRate::FPS_25),
            duration: Duration(Rational::new(30, 1).unwrap_or(Rational::ONE)),
            background: [0.0, 0.0, 0.0, 1.0],
            shutter_angle: blur.shutter_angle,
            motion_blur_samples: blur.samples,
            motion_blur_limit: blur.limit,
        }
    }
}

#[must_use]
pub fn through_lock(comp: Uuid, layer: &Layer, ops: Vec<Op>) -> Vec<Op> {
    if ops.is_empty() || !layer.switches.locked {
        return ops;
    }
    let switch = |locked| Op::SetLayerLocked {
        comp,
        layer: layer.id,
        locked,
    };
    let mut out = Vec::with_capacity(ops.len() + 2);
    out.push(switch(false));
    out.extend(ops);
    out.push(switch(true));
    out
}

use crate::model::{Composition, TransformProp};
use crate::sequence::{
    geometry::{PicturePlacement, Sizing},
    ClipSource,
};

#[derive(Clone, Copy)]
pub(crate) struct FrameChange {
    pub canvas: (u32, u32),
    pub offset: (f64, f64),
    pub gain: f64,
}

impl FrameChange {
    pub fn fit(c: &Composition, width: u32, height: u32) -> Self {
        let w = f64::from(width);
        let h = f64::from(height);
        let gain = (w / f64::from(c.width)).min(h / f64::from(c.height));
        Self {
            canvas: (width, height),
            offset: (
                (w - gain * f64::from(c.width)) * 0.5,
                (h - gain * f64::from(c.height)) * 0.5,
            ),
            gain,
        }
    }

    fn placement(self, p: &mut PicturePlacement) {
        let before = p.factors();
        p.canvas = (f64::from(self.canvas.0), f64::from(self.canvas.1));
        let after = p.factors();
        let tf = &mut p.transform;
        for (channel, gain, offset) in [
            (&mut tf.position_x, self.gain, self.offset.0),
            (&mut tf.position_y, self.gain, self.offset.1),
            (&mut tf.scale_x, self.gain * before.0 / after.0, 0.),
            (&mut tf.scale_y, self.gain * before.1 / after.1, 0.),
        ] {
            if let Some(next) = crate::anim::remapped(&channel.animation, gain, offset) {
                channel.animation = next;
            }
        }
    }

    pub(crate) fn apply(self, c: &Composition, ops: &mut Vec<Op>) {
        use TransformProp::*;
        let old = (f64::from(c.width), f64::from(c.height));
        let space = |l: &Layer| {
            !l.audio_only
                && matches!(&l.kind, LayerKind::Sequence { clips }
            if clips.iter().all(|clip| clip.placement.is_some() || matches!(clip.source, ClipSource::Comp(_) | ClipSource::Adjustment)))
        };
        let canvas_layers: std::collections::HashSet<_> =
            c.layers.iter().filter(|l| space(l)).map(|l| l.id).collect();
        for l in &c.layers {
            if l.audio_only {
                continue;
            }
            let canvas = canvas_layers.contains(&l.id);
            let outer = l.tracking.follows.is_none()
                && c.parent_of(l)
                    .is_none_or(|parent| canvas_layers.contains(&parent.id));
            let mut moves = Vec::new();
            let mut change = |prop, gain, shift| {
                if gain == 1. && shift == 0. {
                    return;
                }
                let Some(value) = l.prop(prop) else {
                    return;
                };
                if let Some(animation) = crate::anim::remapped(&value.animation, gain, shift) {
                    moves.push(Op::SetTransformProperty {
                        comp: c.id,
                        layer: l.id,
                        prop,
                        animation,
                    });
                }
            };
            if outer {
                change(PositionX, self.gain, self.offset.0);
                change(PositionY, self.gain, self.offset.1);
                change(PoiX, self.gain, self.offset.0);
                change(PoiY, self.gain, self.offset.1);
                if l.is_3d() {
                    change(PositionZ, self.gain, 0.);
                    change(PoiZ, self.gain, 0.);
                }
            }
            if canvas {
                change(AnchorX, self.gain, self.offset.0);
                change(AnchorY, self.gain, self.offset.1);
                if l.is_3d() {
                    change(AnchorZ, self.gain, 0.);
                }
            }
            if outer != canvas {
                let scale = if outer { self.gain } else { 1. / self.gain };
                change(ScaleX, scale, 0.);
                change(ScaleY, scale, 0.);
                if l.is_3d() {
                    change(ScaleZ, scale, 0.);
                }
            }
            for length in [
                Zoom,
                FocusDistance,
                Aperture,
                LightRadius,
                FalloffDistance,
                LightWidth,
                LightHeight,
                ShadowDiffusion,
            ] {
                change(length, self.gain, 0.);
            }
            let gain = (self.gain, self.gain);
            if canvas {
                let mut effects = l.effects.clone();
                crate::fx::spatial::map_points(&mut effects, gain, self.offset);
                if effects != l.effects {
                    moves.push(Op::SetLayerEffects {
                        comp: c.id,
                        layer: l.id,
                        effects,
                    });
                }
                if !l.masks.is_empty() {
                    let mut masks = l.masks.clone();
                    crate::sequence::geometry::map_masks(&mut masks, gain, self.offset);
                    moves.push(Op::SetLayerMasks {
                        comp: c.id,
                        layer: l.id,
                        masks,
                    });
                }
            }
            if let LayerKind::Sequence { clips } = &l.kind {
                if canvas && !clips.is_empty() {
                    let mut next = clips.to_vec();
                    for clip in &mut next {
                        if clip.source == ClipSource::Adjustment {
                            crate::fx::spatial::map_points(&mut clip.effects, gain, self.offset);
                            crate::sequence::geometry::map_masks(
                                &mut clip.masks,
                                gain,
                                self.offset,
                            );
                            continue;
                        }
                        let p = clip.placement.get_or_insert_with(|| {
                            Box::new(PicturePlacement::new(old, old, Sizing::Fit))
                        });
                        self.placement(p);
                    }
                    moves.push(Op::SetSequenceClips {
                        comp: c.id,
                        layer: l.id,
                        clips: next,
                    });
                }
            }
            if !moves.is_empty() {
                ops.extend(through_lock(c.id, l, moves));
            }
        }
    }
}
