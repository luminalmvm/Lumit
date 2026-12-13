use super::{
    media_url, range, range_json, rate, time_json, Error, Issue, Issues, Progress, Result,
};
use lumit_core::anim::Property;
use lumit_core::markers::Marker;
use lumit_core::model::{Composition, Document, Layer, LayerKind, ProjectItem};
use lumit_core::sequence::{Clip, ClipSource, Fade};
use lumit_core::time::{FrameRate, Rational};
use serde_json::{json, Value};
use std::io::Write;
use std::path::Path;
use uuid::Uuid;

pub(crate) fn write(
    doc: &Document,
    comp: &Composition,
    path: &Path,
    progress: &mut Progress<'_>,
) -> Result<Issues> {
    progress.extent(
        comp.layers
            .iter()
            .map(|layer| match &layer.kind {
                LayerKind::Sequence { clips } => clips.len() + 1,
                _ => 2,
            })
            .sum(),
    );
    let mut issues = Issues::new();
    if comp.graph.is_some()
        || comp.master_volume_db != 0.0
        || comp.master_keys.is_some()
        || comp.loudness_target.is_some()
    {
        issues.insert((Issue::Feature, comp.name.clone()));
    }
    let mut video = Vec::new();
    let mut audio = Vec::new();
    for layer in &comp.layers {
        progress.step()?;
        if layer.is_bus() {
            issues.insert((Issue::Feature, layer.name.clone()));
            continue;
        }
        let track = track(doc, comp, layer, &mut issues, progress)?;
        if layer.audio_only {
            audio.push(track);
        } else {
            video.push(track);
        }
    }
    let mut tracks: Vec<Value> = video.into_iter().rev().chain(audio).collect();
    if tracks.is_empty() {
        tracks.push(
            json!({"OTIO_SCHEMA": "Track.1", "metadata": {}, "name": "", "kind": "Video",
            "source_range": null, "effects": [], "markers": [], "enabled": true, "color": null,
            "children": [gap(comp.duration.0, comp.frame_rate)]}),
        );
    }
    let markers = marker_list(&comp.markers, comp.frame_rate, progress)?;
    let timeline = json!({
        "OTIO_SCHEMA": "Timeline.1",
        "name": comp.name,
        "global_start_time": time_json(comp.start_timecode().0, comp.frame_rate),
        "metadata": {"lumit": {"width": comp.width, "height": comp.height,
            "rate_num": comp.frame_rate.num(), "rate_den": comp.frame_rate.den()}},
        "tracks": {"OTIO_SCHEMA": "Stack.1", "metadata": {}, "name": "tracks",
            "source_range": null, "effects": [], "markers": markers,
            "enabled": true, "color": null, "children": tracks}
    });
    progress.check()?;
    let tmp = path.with_extension(format!("otio-{}.tmp", Uuid::now_v7()));
    let written = (|| {
        let file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp)?;
        let mut writer = std::io::BufWriter::new(file);
        serde_json::to_writer_pretty(&mut writer, &timeline)?;
        writer.write_all(b"\n")?;
        writer.flush()?;
        drop(writer);
        progress.check()?;
        std::fs::rename(&tmp, path)?;
        Ok(())
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    written.map(|()| issues)
}

fn track(
    doc: &Document,
    comp: &Composition,
    layer: &Layer,
    issues: &mut Issues,
    progress: &mut Progress<'_>,
) -> Result<Value> {
    let (clips, native) = match &layer.kind {
        LayerKind::Sequence { clips } => (clips.as_slice(), None),
        _ => (&[][..], lumit_core::sequence::placement::from_layer(layer)?),
    };
    let unsupported = !matches!(&layer.kind, LayerKind::Sequence { .. }) && native.is_none();
    if unsupported
        || !layer.effects.is_empty()
        || layer.matte.is_some()
        || layer.parent.is_some()
        || !layer.audio_routes.is_master()
        || layer.volume_db != Property::zero()
        || layer.pan != Property::zero()
        || layer.audio_gain_db != 0.0
        || layer.retime.is_some()
        || layer.switches.solo
    {
        issues.insert((Issue::Feature, layer.name.clone()));
    }
    let placeholder = (unsupported && layer.out_point > layer.in_point)
        .then(|| {
            let length = layer.out_point.0.checked_sub(layer.in_point.0)?;
            let at = layer.in_point.0.checked_sub(layer.start_offset.0)?;
            Ok::<_, Error>(Clip::new(
                ClipSource::Adjustment,
                Rational::ZERO,
                length,
                at,
                length,
            ))
        })
        .transpose()?;
    let single = native.or(placeholder);
    let clips = single.as_ref().map_or(clips, std::slice::from_ref);
    let mut spans = Vec::with_capacity(clips.len());
    for clip in clips {
        progress.step()?;
        let at = layer.start_offset.0.checked_add(clip.place_start)?;
        let start = at.max(layer.in_point.0).max(Rational::ZERO);
        let end = at
            .checked_add(clip.place_duration)?
            .min(layer.out_point.0)
            .min(comp.duration.0);
        if end > start {
            spans.push(Span {
                start,
                end,
                clip,
                local_start: start.checked_sub(at)?,
            });
        }
    }
    spans.sort_by_key(|span| span.start);
    let mut children = Vec::new();
    let mut cursor = Rational::ZERO;
    let mut preceding = None;
    for (i, span) in spans.iter().enumerate() {
        progress.check()?;
        let following = spans
            .get(i + 1)
            .map(|next| overlap(span, next))
            .transpose()?
            .flatten();
        let before = preceding.map_or(Rational::ZERO, |(before, _)| before);
        let after = following.map_or(Rational::ZERO, |(_, after)| after);
        let start = span.start.checked_add(before)?;
        let end = span.end.checked_sub(after)?;
        if end < start || start < cursor {
            return Err(Error::Structure);
        }
        if start > cursor {
            children.push(gap(start.checked_sub(cursor)?, comp.frame_rate));
        }
        let source_in = span
            .clip
            .source_in
            .checked_add(span.local_start)?
            .checked_add(before)?;
        children.push(clip_json(
            doc,
            layer,
            span.clip,
            source_in,
            end.checked_sub(start)?,
            comp.frame_rate,
            issues,
        )?);
        if let Some((before, after)) = following {
            if spans[i + 1].clip.drawn_transition().is_some() {
                issues.insert((Issue::Transition, layer.name.clone()));
            }
            children.push(json!({"OTIO_SCHEMA": "Transition.1", "metadata": {}, "name": "",
                "transition_type": "SMPTE_Dissolve", "in_offset": time_json(before, comp.frame_rate),
                "out_offset": time_json(after, comp.frame_rate)}));
        }
        preceding = following;
        cursor = end;
    }
    if cursor < comp.duration.0 {
        children.push(gap(comp.duration.0.checked_sub(cursor)?, comp.frame_rate));
    }
    Ok(json!({
        "OTIO_SCHEMA": "Track.1", "metadata": {}, "name": layer.name,
        "kind": if layer.audio_only { "Audio" } else { "Video" },
        "source_range": null, "effects": [], "markers": marker_list(&layer.markers, comp.frame_rate, progress)?,
        "enabled": if layer.audio_only { layer.switches.audible } else { layer.switches.visible },
        "color": null, "children": children,
    }))
}

struct Span<'a> {
    start: Rational,
    end: Rational,
    clip: &'a Clip,
    local_start: Rational,
}

fn overlap(left: &Span<'_>, right: &Span<'_>) -> Result<Option<(Rational, Rational)>> {
    let size = left.end.checked_sub(right.start)?;
    if size <= Rational::ZERO {
        return Ok(None);
    }
    let default = size.checked_div(Rational::new(2, 1)?)?;
    let before = right
        .clip
        .extra
        .get("otio_transition_in")
        .and_then(|value| serde_json::from_value::<Rational>(value.clone()).ok())
        .filter(|before| *before >= Rational::ZERO && *before <= size)
        .unwrap_or(default);
    Ok(Some((before, size.checked_sub(before)?)))
}

fn clip_json(
    doc: &Document,
    layer: &Layer,
    clip: &Clip,
    mut start: Rational,
    duration: Rational,
    fps: FrameRate,
    issues: &mut Issues,
) -> Result<Value> {
    let source = doc.item(clip.source.id());
    let label = clip
        .extra
        .get("otio_name")
        .and_then(Value::as_str)
        .or_else(|| source.map(ProjectItem::name))
        .unwrap_or(&layer.name);
    let disabled = if layer.audio_only {
        !clip.audible
    } else {
        clip.opacity == 0.0
    };
    if clip.retime.is_some()
        || !clip.effects.is_empty()
        || clip.gain_db != 0.0
        || (!disabled && clip.opacity != 1.0)
        || clip.fade_in != Fade::default()
        || clip.fade_out != Fade::default()
        || clip.angle.is_some()
        || clip.blend.is_some()
    {
        issues.insert((Issue::Feature, label.to_owned()));
    }
    let available = clip.extra.get("otio_available_range");
    let source_rate = available
        .and_then(|value| rate(&value["start_time"]))
        .unwrap_or(fps);
    if let Some(value) = available {
        start = start.checked_add(range(value)?.0)?;
    }
    let media = match source {
        Some(ProjectItem::Footage(item))
            if !item.media.absolute_path.is_empty() && item.sequence.is_none() =>
        {
            let path = Path::new(&item.media.absolute_path);
            if !path.is_file() {
                issues.insert((Issue::Media, label.to_owned()));
            }
            json!({"OTIO_SCHEMA": "ExternalReference.1", "metadata": {}, "name": item.name,
                "available_range": available, "available_image_bounds": null, "target_url": media_url(path)})
        }
        _ => {
            issues.insert((
                if matches!(source, Some(ProjectItem::Footage(item)) if item.sequence.is_none()) {
                    Issue::Media
                } else {
                    Issue::Feature
                },
                label.to_owned(),
            ));
            json!({"OTIO_SCHEMA": "MissingReference.1", "metadata": {}, "name": label,
                "available_range": available, "available_image_bounds": null})
        }
    };
    Ok(json!({
        "OTIO_SCHEMA": "Clip.2", "metadata": {"lumit": {"link": clip.link, "audio_streams": clip.audio_streams}}, "name": label,
        "source_range": range_json(start, duration, source_rate), "effects": [], "markers": [],
        "enabled": !disabled, "color": null,
        "media_references": {"DEFAULT_MEDIA": media}, "active_media_reference_key": "DEFAULT_MEDIA",
    }))
}

fn gap(duration: Rational, fps: FrameRate) -> Value {
    json!({"OTIO_SCHEMA": "Gap.1", "metadata": {}, "name": "",
        "source_range": range_json(Rational::ZERO, duration, fps), "effects": [], "markers": [],
        "enabled": true, "color": null})
}

fn marker_list(
    markers: &[Marker],
    fps: FrameRate,
    progress: &mut Progress<'_>,
) -> Result<Vec<Value>> {
    markers.iter().map(|marker| {
        progress.step()?;
        Ok(json!({"OTIO_SCHEMA": "Marker.2", "name": marker.label, "comment": "", "color": "RED",
            "metadata": {"lumit": {"colour": marker.colour}},
            "marked_range": range_json(marker.time.0, marker.duration.unwrap_or(Rational::ZERO), fps)}))
    }).collect()
}
