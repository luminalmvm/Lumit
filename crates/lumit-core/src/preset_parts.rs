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
const ROWS: [TransformProp; 16] = [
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
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub transform: Vec<KeyedRow>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub animators: Vec<TextAnimator>,
}

/// The keyed rows of `group`, and nothing that only holds a value.
#[must_use]
pub fn keyed_rows(group: &TransformGroup) -> Vec<KeyedRow> {
    ROWS.iter()
        .filter_map(|&prop| {
            let property = group.get(prop)?;
            matches!(property.animation, Animation::Keyframed(_)).then(|| KeyedRow {
                prop,
                animation: property.animation.clone(),
            })
        })
        .collect()
}

/// Every animatable number on an animator, so a new row can't be missed by the
/// one thing that moves them.
fn animator_rows(animator: &mut TextAnimator) -> Vec<&mut Property> {
    let TextAnimator {
        selector,
        selectors,
        position_x,
        position_y,
        rotation,
        position_z,
        rotation_x,
        rotation_y,
        scale_x,
        scale_y,
        opacity,
        fill_r,
        fill_g,
        fill_b,
        box_opacity,
        box_r,
        box_g,
        box_b,
        axes,
        amount,
        skew,
        skew_axis,
        tracking,
        blur,
        character_offset,
        ..
    } = animator;
    let mut rows = vec![
        position_x,
        position_y,
        rotation,
        position_z,
        rotation_x,
        rotation_y,
        scale_x,
        scale_y,
        opacity,
        fill_r,
        fill_g,
        fill_b,
        box_opacity,
        box_r,
        box_g,
        box_b,
        amount,
        skew,
        skew_axis,
        tracking,
        blur,
        character_offset,
    ];
    rows.extend(axes.iter_mut().map(|a| &mut a.value));
    for s in std::iter::once(selector).chain(selectors) {
        rows.extend([
            &mut s.start,
            &mut s.end,
            &mut s.offset,
            &mut s.radius,
            &mut s.min_amount,
            &mut s.max_amount,
            &mut s.wiggles,
            &mut s.correlation,
            &mut s.amount,
            &mut s.delay,
            &mut s.delay_ease,
            &mut s.bounce_amplitude,
            &mut s.bounce_frequency,
            &mut s.bounce_decay,
            &mut s.ease_high,
            &mut s.ease_low,
        ]);
    }
    rows
}

#[must_use]
pub fn animator_values(a: &TextAnimator) -> Vec<&Property> {
    let mut rows = vec![
        &a.position_x,
        &a.position_y,
        &a.rotation,
        &a.position_z,
        &a.rotation_x,
        &a.rotation_y,
        &a.scale_x,
        &a.scale_y,
        &a.opacity,
        &a.fill_r,
        &a.fill_g,
        &a.fill_b,
        &a.box_opacity,
        &a.box_r,
        &a.box_g,
        &a.box_b,
        &a.amount,
        &a.skew,
        &a.skew_axis,
        &a.tracking,
        &a.blur,
        &a.character_offset,
    ];
    rows.extend(a.axes.iter().map(|a| &a.value));
    for s in std::iter::once(&a.selector).chain(&a.selectors) {
        rows.extend([
            &s.start,
            &s.end,
            &s.offset,
            &s.radius,
            &s.min_amount,
            &s.max_amount,
            &s.wiggles,
            &s.correlation,
            &s.amount,
            &s.delay,
            &s.delay_ease,
            &s.bounce_amplitude,
            &s.bounce_frequency,
            &s.bounce_decay,
            &s.ease_high,
            &s.ease_low,
        ]);
    }
    rows
}

impl PresetParts {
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
        self.for_each_keys(|keys| {
            if let Some(key) = keys.first() {
                first = Some(match first {
                    Some(held) if held <= key.time => held,
                    _ => key.time,
                });
            }
        });
        first
    }

    /// Move every key by `delta` layer-local seconds. A key that can't move
    /// without overflowing stays, as [`crate::preset::shift_keys`] leaves one.
    pub fn shift_keys(&mut self, delta: Rational) {
        self.for_each_keys(|keys| {
            for key in keys {
                if let Ok(moved) = key.time.checked_add(delta) {
                    key.time = moved;
                }
            }
        });
    }

    fn for_each_keys(&mut self, mut visit: impl FnMut(&mut Vec<crate::anim::Keyframe>)) {
        for row in &mut self.transform {
            if let Animation::Keyframed(keys) = &mut row.animation {
                visit(keys);
            }
        }
        for animator in &mut self.animators {
            for row in animator_rows(animator) {
                if let Animation::Keyframed(keys) = &mut row.animation {
                    visit(keys);
                } else if let Some(mut keys) = row.keys_under_expression() {
                    visit(&mut keys);
                    row.set_keys_under_expression(&keys);
                }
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
