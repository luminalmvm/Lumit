use uuid::Uuid;

use super::{Recipe, KEY};
use crate::anim::{Animation, Keyframe, Property, SideInterp};
use crate::model::{Composition, Layer, LayerKind};
use crate::sequence::{placement, Clip, ClipSource};
use crate::time::{CompTime, Rational, TimeError};

const PLAIN: &str = "plain";
const REACH: i64 = 86_400;

fn plain(clip: &Clip) -> Option<Property> {
    let reach = Rational::new(REACH, 1).ok()?;
    let key = |time: Rational| {
        Some(Keyframe {
            time,
            value: clip.source_in.checked_add(time).ok()?.to_f64(),
            interp_in: SideInterp::Linear,
            interp_out: SideInterp::Linear,
        })
    };
    let ends = [Rational::ZERO.checked_sub(reach).ok()?, reach];
    let keys = ends.into_iter().map(key).collect::<Option<Vec<_>>>()?;
    let mut map = Property::zero();
    map.animation = Animation::Keyframed(keys);
    map.extra.insert(PLAIN.to_owned(), true.into());
    Some(map)
}

fn recipe(clip: &Clip) -> Option<Recipe> {
    let map = clip.retime.as_ref()?;
    let mut told = Recipe::read(map)?;
    let since = placement::source_clock(map).map_or(Rational::ZERO, |(local, _)| local);
    if let Some(was) = &mut told.was {
        crate::preset::shift_property(was, Rational::ZERO.checked_sub(since).ok()?);
    }
    Some(told)
}

pub(crate) fn stretch(map: &mut Property, length: Rational, by: Rational) {
    let since = placement::source_clock(map).map_or(Rational::ZERO, |(local, _)| local);
    let spanned = Recipe::read(map).and_then(|mut told| {
        let was = told.was.as_mut()?;
        was.extra.remove(PLAIN)?;
        let key = |time: Rational| Keyframe {
            time,
            value: was.value_at(time.to_f64()),
            interp_in: SideInterp::Linear,
            interp_out: SideInterp::Linear,
        };
        let keys = vec![key(since), key(since.checked_add(length).ok()?)];
        was.animation = Animation::Keyframed(keys);
        Some(told)
    });
    if let Some(told) = spanned {
        map.extra.insert(KEY.to_owned(), told.written());
    }
    super::stretch(map, (since, by), || None);
}

#[must_use]
pub fn takes(clip: &Clip) -> bool {
    matches!(clip.source, ClipSource::Footage(_) | ClipSource::Comp(_))
}

#[must_use]
pub fn as_layer(row: &Layer, clip: &Clip) -> Option<Layer> {
    let mut layer = row.clone();
    layer.kind = match clip.source {
        ClipSource::Footage(item) => LayerKind::Footage { item },
        ClipSource::Comp(comp) => LayerKind::Precomp { comp },
        _ => return None,
    };
    let start = row.start_offset.0.checked_add(clip.place_start).ok()?;
    layer.start_offset = CompTime(start);
    layer.in_point = CompTime(start);
    layer.out_point = CompTime(start.checked_add(clip.place_duration).ok()?);
    let mut map = match &clip.retime {
        Some(map) => map.clone(),
        None => plain(clip)?,
    };
    if let Some(told) = recipe(clip) {
        map.extra.insert(KEY.to_owned(), told.written());
    }
    layer.retime = Some(map);
    Some(layer)
}

pub fn put(clip: &mut Clip, mut map: Property) -> Result<(), TimeError> {
    placement::start_clock(&mut map, clip.place_start);
    placement::set_retime_map(clip, map)
}

#[must_use]
pub fn undo(clip: &Clip) -> Option<Clip> {
    let was = recipe(clip)?.was?;
    let mut next = clip.clone();
    if was.extra.contains_key(PLAIN) {
        next.source_in = placement::source_on_grid(&was, Rational::ZERO).ok()?;
        next.source_out = next.source_in.checked_add(next.place_duration).ok()?;
        next.retime = None;
    } else {
        placement::set_retime_map(&mut next, was).ok()?;
    }
    Some(next)
}

pub(super) fn undo_all(comp: &mut Composition, band: Uuid) {
    for layer in &mut comp.layers {
        let LayerKind::Sequence { clips } = &mut layer.kind else {
            continue;
        };
        let shares = |c: &Clip| {
            let told = c.retime.as_ref().and_then(Recipe::read);
            told.and_then(|r| r.band()) == Some(band)
        };
        if !clips.iter().any(shares) {
            continue;
        }
        let quiet: Vec<Clip> = clips
            .iter()
            .map(|c| {
                let before = shares(c).then(|| undo(c)).flatten();
                before.unwrap_or_else(|| c.clone())
            })
            .collect();
        *clips = quiet.into();
    }
}
