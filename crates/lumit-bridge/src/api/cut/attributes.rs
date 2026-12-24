//! Paste attributes, Vegas's Paste Event Attributes: the look of the clip
//! last copied given to other clips, which keep their media and their place.

use super::*;
use lumit_core::anim::{Animation, Keyframe, Property};
use lumit_core::sequence::Fade;

/// `to` wearing `from`'s attributes: its effects as instances of their own,
/// its fx switch, gain, opacity and blend mode, its fades held to `to`'s
/// length, and its speed line laid along `to`'s length at the same speeds.
/// None where the speed line cannot be laid: an expression, or overflow.
#[frb(ignore)]
fn given(from: &Clip, to: &Clip) -> Option<Clip> {
    let fade = |f: Fade| Fade {
        seconds: f.seconds.min(to.place_duration),
        ..f
    };
    let lowest = to.source_in.min(to.source_out);
    let (retime, source_in, source_out) = match &from.retime {
        None => (None, lowest, lowest.checked_add(to.place_duration).ok()?),
        Some(map) => laid(map, from.place_duration, to, lowest)?,
    };
    Some(Clip {
        effects: from.duplicate().effects,
        fx: from.fx,
        gain_db: from.gain_db.clone(),
        opacity: from.opacity,
        blend: from.blend,
        fade_in: fade(from.fade_in),
        fade_out: fade(from.fade_out),
        retime,
        source_in,
        source_out,
        ..to.clone()
    })
}

/// A clip's map `length` long laid along `to`: each key at the same share of
/// the length, keeping its speed, starting from `to`'s own trim or ending
/// there. The map and the source moments it starts and ends on.
#[frb(ignore)]
fn laid(
    map: &Property,
    length: Rational,
    to: &Clip,
    lowest: Rational,
) -> Option<(Option<Property>, Rational, Rational)> {
    let k = to.place_duration.checked_div(length).ok()?;
    let animation = match &map.animation {
        // A held frame holds `to`'s first.
        Animation::Static(_) => Animation::Static(to.source_in.to_f64()),
        Animation::Keyframed(keys) => {
            let (first, last) = (keys.first()?.value, keys.last()?.value);
            let start = lowest.to_f64() + (first - last).max(0.0) * k.to_f64();
            let mut laid = Vec::with_capacity(keys.len());
            for key in keys {
                laid.push(Keyframe {
                    time: key.time.checked_mul(k).ok()?,
                    // Times and values both scaled by `k`, so speeds stay.
                    value: start + (key.value - first) * k.to_f64(),
                    ..*key
                });
            }
            Animation::Keyframed(laid)
        }
        Animation::Expression(_) => return None,
    };
    let map = Property {
        animation,
        extra: map.extra.clone(),
    };
    let shown = |at: f64| Rational::from_f64_on_grid(map.value_at(at), Rational::FLICK_DEN).ok();
    let (start, end) = (shown(0.0)?, shown(to.place_duration.to_f64())?);
    Some((Some(map), start, end))
}

impl Edit<'_> {
    /// Give each named clip the attributes of the first clip copied, sound to
    /// sound and picture to picture. `Nothing` when nothing copied fits.
    pub(super) fn paste_attributes(mut self, clips: &[Uuid]) -> Cut {
        let [picture, sound] = {
            let copied = COPIED.lock().map_err(|_| BridgeError::ReadFailed)?;
            match copied.as_ref() {
                Some((project, held)) if *project == self.of.project_id() => {
                    [false, true].map(|sound| {
                        let first = held.iter().find(|h| h.sound == sound);
                        first.map(|h| h.clip.clone())
                    })
                }
                _ => [None, None],
            }
        };
        let mut given_any = false;
        for id in clips {
            let (r, c) = self.find(*id)?;
            if self.rows[r].locked {
                return Err(BridgeCutResult::Locked.into());
            }
            let from = if self.rows[r].audio_only {
                &sound
            } else {
                &picture
            };
            let Some(from) = from else { continue };
            let to = &mut self.rows[r].clips[c];
            *to = given(from, to).ok_or(BridgeCutResult::Uncuttable)?;
            given_any = true;
        }
        if !given_any {
            return Err(BridgeCutResult::Nothing.into());
        }
        self.commit()
    }
}
