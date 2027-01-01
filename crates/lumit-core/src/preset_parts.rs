//! What a preset can carry beside its effects: a layer's transform keys and a
//! text layer's animators.
//!
//! In plain terms: these sit in the same `.lumfx` file as two more lists, left
//! out when empty, so a file with neither reads as it always has and a Lumit
//! that doesn't know them reads the effects and ignores the rest.

use serde::{Deserialize, Serialize};

use crate::anim::{Animation, Property};
use crate::model::{TransformGroup, TransformProp};
use crate::text::TextAnimator;
use crate::time::Rational;

/// The rows a preset's transform block can hold: Anchor point, Position, Scale,
/// Rotation and Opacity, each with its 3D axes. Keys on a camera's or a light's
/// own rows stay with that layer.
pub const ROWS: [TransformProp; 16] = [
    TransformProp::AnchorX,
    TransformProp::AnchorY,
    TransformProp::AnchorZ,
    TransformProp::PositionX,
    TransformProp::PositionY,
    TransformProp::PositionZ,
    TransformProp::ScaleX,
    TransformProp::ScaleY,
    TransformProp::ScaleZ,
    TransformProp::Rotation,
    TransformProp::RotationX,
    TransformProp::RotationY,
    TransformProp::OrientationX,
    TransformProp::OrientationY,
    TransformProp::OrientationZ,
    TransformProp::Opacity,
];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct KeyedRow {
    pub prop: TransformProp,
    pub animation: Animation,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PresetParts {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transform_space: Option<[(f64, f64); 2]>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub transform: Vec<KeyedRow>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub animators: Vec<TextAnimator>,
}

/// The keyed rows of `group`, and nothing that only holds a value.
#[must_use]
pub fn keyed_rows(group: &TransformGroup) -> Vec<KeyedRow> {
    transform_rows(group, true)
}

pub fn transform_rows(group: &TransformGroup, keyed_only: bool) -> Vec<KeyedRow> {
    ROWS.iter()
        .filter_map(|&prop| {
            let property = group.get(prop)?;
            (!keyed_only || property.is_animated()).then(|| KeyedRow {
                prop,
                animation: property.animation.clone(),
            })
        })
        .collect()
}

/// Every animatable number on an animator, so a new row can't be missed by the
/// one thing that moves them.
macro_rules! animator_properties {
    ($a:ident, $iter:ident $(, $m:tt)?) => {{
        let mut rows = vec![
            &$($m)? $a.amount,
            &$($m)? $a.position_x,
            &$($m)? $a.position_y,
            &$($m)? $a.position_z,
            &$($m)? $a.rotation,
            &$($m)? $a.rotation_x,
            &$($m)? $a.rotation_y,
            &$($m)? $a.scale_x,
            &$($m)? $a.scale_y,
            &$($m)? $a.opacity,
            &$($m)? $a.fill_r,
            &$($m)? $a.fill_g,
            &$($m)? $a.fill_b,
            &$($m)? $a.box_opacity,
            &$($m)? $a.box_r,
            &$($m)? $a.box_g,
            &$($m)? $a.box_b,
            &$($m)? $a.skew,
            &$($m)? $a.skew_axis,
            &$($m)? $a.tracking,
            &$($m)? $a.blur,
            &$($m)? $a.character_offset,
        ];
        rows.extend($a.axes.$iter().map(|axis| &$($m)? axis.value));
        for s in std::iter::once(&$($m)? $a.selector).chain($a.selectors.$iter()) {
            rows.extend([
                &$($m)? s.start,
                &$($m)? s.end,
                &$($m)? s.offset,
                &$($m)? s.radius,
                &$($m)? s.ease_high,
                &$($m)? s.ease_low,
                &$($m)? s.amount,
                &$($m)? s.delay,
                &$($m)? s.delay_ease,
                &$($m)? s.bounce_amplitude,
                &$($m)? s.bounce_frequency,
                &$($m)? s.bounce_decay,
                &$($m)? s.min_amount,
                &$($m)? s.max_amount,
                &$($m)? s.wiggles,
                &$($m)? s.correlation,
            ]);
        }
        rows
    }};
}

pub fn animator_rows(a: &mut TextAnimator) -> Vec<&mut Property> {
    animator_properties!(a, iter_mut, mut)
}

#[must_use]
pub fn animator_values(a: &TextAnimator) -> Vec<&Property> {
    animator_properties!(a, iter)
}

impl PresetParts {
    pub fn from_transform(group: &TransformGroup, source: (f64, f64), canvas: (f64, f64)) -> Self {
        Self {
            transform_space: Some([source, canvas]),
            transform: transform_rows(group, false),
            animators: Vec::new(),
        }
    }

    pub fn fit_transform(&mut self, source: (f64, f64), canvas: (f64, f64)) {
        let Some([old_source, old_canvas]) = self.transform_space else {
            return;
        };
        for row in &mut self.transform {
            use TransformProp::*;
            let (from, to) = match row.prop {
                AnchorX => (old_source.0, source.0),
                AnchorY => (old_source.1, source.1),
                PositionX => (old_canvas.0, canvas.0),
                PositionY => (old_canvas.1, canvas.1),
                _ => continue,
            };
            if from > 0. && to > 0. && from != to {
                row.animation.scale_values(to / from);
            }
        }
        self.transform_space = Some([source, canvas]);
    }

    /// The parts in a preset's text. Text that holds neither reads as empty.
    #[must_use]
    pub fn from_json(text: &str) -> Self {
        serde_json::from_str(text).unwrap_or_default()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.transform.is_empty() && self.animators.is_empty()
    }

    pub fn written_into(&self, preset: &str) -> Result<String, String> {
        if self.is_empty() {
            return Ok(preset.to_owned());
        }
        let mut document: serde_json::Value =
            serde_json::from_str(preset).map_err(|e| e.to_string())?;
        let parts = serde_json::to_value(self).map_err(|e| e.to_string())?;
        if let (Some(document), Some(parts)) = (document.as_object_mut(), parts.as_object()) {
            document.extend(parts.clone());
        }
        serde_json::to_string_pretty(&document).map_err(|e| e.to_string())
    }

    /// The earliest key in either list, in layer-local seconds.
    pub fn first_key_time(&mut self) -> Option<Rational> {
        let mut first: Option<Rational> = None;
        self.for_each_animation(|animation| {
            animation.visit_times(&mut |time| {
                first = Some(first.map_or(time, |old| old.min(time)));
            });
        });
        for row in self.animators.iter_mut().flat_map(animator_rows) {
            for key in row.keys_under_expression().into_iter().flatten() {
                first = Some(first.map_or(key.time, |old| old.min(key.time)));
            }
        }
        first
    }

    /// Move every key by `delta` layer-local seconds. A key that can't move
    /// without overflowing stays, as [`crate::preset::shift_keys`] leaves one.
    pub fn shift_keys(&mut self, delta: Rational) {
        for row in &mut self.transform {
            let _ = row.animation.map_clock(&mut |keys| {
                for key in keys {
                    key.time = key.time.checked_add(delta).ok()?;
                }
                Some(())
            });
        }
        for row in self.animators.iter_mut().flat_map(animator_rows) {
            let _ = crate::preset::shift_property(row, delta);
        }
    }

    fn for_each_animation(&mut self, mut visit: impl FnMut(&mut Animation)) {
        for row in &mut self.transform {
            visit(&mut row.animation);
        }
        for animator in &mut self.animators {
            for row in animator_rows(animator) {
                visit(&mut row.animation);
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    /// A file written with parts must still open as a plain preset, and a plain
    /// preset must read as having none, or saved presets stop loading.
    #[test]
    fn the_parts_sit_beside_the_effects_in_one_file() {
        let plain = crate::preset::to_json("look", &[]).unwrap();
        assert!(PresetParts::from_json(&plain).is_empty());

        let parts = PresetParts {
            transform_space: None,
            transform: vec![KeyedRow {
                prop: TransformProp::Opacity,
                animation: Animation::Keyframed(Vec::new()),
            }],
            animators: vec![TextAnimator::new("Fade")],
        };
        let written = parts.written_into(&plain).unwrap();
        assert_eq!(PresetParts::from_json(&written), parts);
        assert_eq!(crate::preset::from_json(&written).unwrap().name, "look");
    }
    #[test]
    fn every_keyed_number_of_an_animator_moves_with_the_preset() {
        let key = |at: i64| crate::anim::Keyframe {
            time: Rational::new(at, 1).unwrap(),
            value: 1.0,
            interp_in: crate::anim::SideInterp::Linear,
            interp_out: crate::anim::SideInterp::Linear,
        };
        let mut animator = TextAnimator::new("Fade");
        animator.tracking.animation = Animation::Keyframed(vec![key(0)]);
        animator.selector.amount.animation = Animation::Keyframed(vec![key(0)]);
        animator.rotation.animation = Animation::Keyframed(vec![key(0)]);
        animator
            .rotation
            .set_animation(Animation::Expression("value".into()));
        let mut second = animator.selector.clone();
        second.start.animation = Animation::Keyframed(vec![key(0)]);
        animator.selectors.push(second);
        let mut parts = PresetParts {
            transform_space: None,
            transform: Vec::new(),
            animators: vec![animator],
        };
        parts.shift_keys(Rational::new(2, 1).unwrap());
        let moved = |p: &Property| matches!(&p.animation, Animation::Keyframed(k) if k[0].time == Rational::new(2, 1).unwrap());
        assert!(moved(&parts.animators[0].tracking));
        assert!(moved(&parts.animators[0].selector.amount));
        let under = parts.animators[0].rotation.keys_under_expression().unwrap();
        assert_eq!(under[0].time, Rational::new(2, 1).unwrap());
        assert!(moved(&parts.animators[0].selectors[0].start));
    }
}
