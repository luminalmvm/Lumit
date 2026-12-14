use super::{Animation, Clip, Layer, Property};
use crate::anim::remapped;
use crate::model::{EffectValue, TransformGroup};

#[derive(Clone, Copy)]
pub struct Placement {
    scale: f64,
    dx: f64,
    dy: f64,
}

fn constant(p: &Property) -> Option<f64> {
    match p.animation {
        Animation::Static(x) if x.is_finite() => Some(x),
        _ => None,
    }
}

impl Placement {
    fn new(ax: f64, ay: f64, x: f64, y: f64, sx: f64, sy: f64) -> Option<Self> {
        if sx != sy || sx <= 0.0 {
            return None;
        }
        let scale = sx / 100.0;
        Some(Self {
            scale,
            dx: x - ax * scale,
            dy: y - ay * scale,
        })
    }

    pub fn of(layer: &Layer, clip: &Clip) -> Option<Self> {
        let t = &layer.transform;
        if !t.orient.is_off() || constant(&t.rotation)? != 0.0 || constant(&t.opacity)? != 100.0 {
            return None;
        }
        let mut map = Self::new(
            constant(&t.anchor_x)?,
            constant(&t.anchor_y)?,
            constant(&t.position_x)?,
            constant(&t.position_y)?,
            constant(&t.scale_x)?,
            constant(&t.scale_y)?,
        )?;
        {
            let mut active = clip
                .picture_effects(layer.switches.fx)
                .filter(|e| e.enabled);
            if let Some(effect) = active.next() {
                if active.next().is_some() || !super::super::effect_stack::is_intrinsic(effect) {
                    return None;
                }
                let value = |name| match effect.param(name)? {
                    EffectValue::Float(p) => constant(p),
                    _ => None,
                };
                if value("rotation")? != 0.0
                    || value("skew")? != 0.0
                    || value("opacity")? != 100.0
                    || value("mix")? != 100.0
                {
                    return None;
                }
                let clip = Self::new(
                    value("anchor_x")?,
                    value("anchor_y")?,
                    value("position_x")?,
                    value("position_y")?,
                    value("scale_x")?,
                    value("scale_y")?,
                )?;
                map.dx += clip.dx * map.scale;
                map.dy += clip.dy * map.scale;
                map.scale *= clip.scale;
            }
        }
        (map.dx.is_finite() && map.dy.is_finite() && map.scale.is_finite() && map.scale > 0.0)
            .then_some(map)
    }

    pub fn inverse(self) -> Self {
        Self {
            scale: self.scale.recip(),
            dx: -self.dx / self.scale,
            dy: -self.dy / self.scale,
        }
    }

    pub fn apply(self, t: &mut TransformGroup) -> Option<()> {
        for (p, delta) in [
            (&mut t.position_x, self.dx),
            (&mut t.position_y, self.dy),
            (&mut t.scale_x, 0.0),
            (&mut t.scale_y, 0.0),
        ] {
            if self.scale != 1.0 || delta != 0.0 {
                p.animation = remapped(&p.animation, self.scale, delta)?;
            }
        }
        Some(())
    }
}
