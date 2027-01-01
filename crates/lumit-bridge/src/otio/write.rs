use super::{
    media_url, range, range_json, rate, time_json, Error, Issue, Issues, Progress, Result,
};
use lumit_core::anim::Property;
use lumit_core::markers::Marker;
use lumit_core::model::{BlendMode, Composition, Document, Layer, LayerKind, ProjectItem};
use lumit_core::sequence::{Clip, ClipSource, Fade};
use lumit_core::time::{FrameRate, Rational};
use serde_json::{json, Value};
use std::io::Write;
use std::path::Path;
use uuid::Uuid;

pub(crate) fn prepare(
    doc: &Document,
    comp: &Composition,
    progress: &mut Progress<'_>,
) -> Result<(Vec<u8>, Issues)> {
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
    if comp.graph.is_some() {
        issues.insert((Issue::Picture, comp.name.clone()));
    }
    if comp.master_volume_db != 0.0 || comp.master_keys.is_some() || comp.loudness_target.is_some()
    {
        issues.insert((Issue::Mix, comp.name.clone()));
    }
    for group in &comp.groups {
        if group.retime.is_some() {
            issues.insert((Issue::Retime, group.name.clone()));
        }
        if !group.effects.is_empty() {
            issues.insert((Issue::Picture, group.name.clone()));
        }
    }
    let mut video = Vec::new();
    let mut audio = Vec::new();
    for layer in &comp.layers {
        progress.step()?;
        if layer.is_bus() {
            issues.insert((Issue::Omitted, layer.name.clone()));
            continue;
        }
        let mut written = tracks(doc, comp, layer, &mut issues, progress)?;
        if layer.audio_only {
            audio.append(&mut written);
        } else {
            written.reverse();
            video.append(&mut written);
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
    let markers = marker_list(&comp.markers, Rational::ZERO, comp.frame_rate, progress)?;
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
    let mut data = serde_json::to_vec_pretty(&timeline)?;
    data.push(b'\n');
    progress.check()?;
    Ok((data, issues))
}

pub(crate) fn save(data: &[u8], path: &Path, progress: &mut Progress<'_>) -> Result<()> {
    progress.check()?;
    let tmp = path.with_extension(format!("otio-{}.tmp", Uuid::now_v7()));
    let written = (|| {
        let file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp)?;
        let mut writer = file;
        let blocks = data.chunks(64 * 1024);
        progress.extent(blocks.len());
        for block in blocks {
            progress.step()?;
            writer.write_all(block)?;
        }
        writer.flush()?;
        drop(writer);
        progress.check()?;
        std::fs::rename(&tmp, path)?;
        Ok(())
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    written
}

fn loses_picture(comp: &Composition, layer: &Layer) -> bool {
    let identity = crate::edits::centred_transform(
        comp.width.into(),
        comp.height.into(),
        comp.width,
        comp.height,
    );
    layer.transform != identity
        || !layer.effects.is_empty()
        || !layer.masks.is_empty()
        || !layer.paint.is_empty()
        || layer.puppet.is_some()
        || !layer.styles.is_empty()
        || layer.parent.is_some()
        || layer.matte.is_some()
        || layer.blend != BlendMode::Normal
        || layer.grade_versions.is_some()
        || layer.graph_inputs.is_some()
        || layer.graph != Default::default()
        || layer.switches.three_d
        || layer.switches.motion_blur
        || layer.switches.solo
        || layer.switches.guide
        || layer.adjustment
        || layer.interpolation != Default::default()
}

fn tracks(
    doc: &Document,
    comp: &Composition,
    layer: &Layer,
    issues: &mut Issues,
    progress: &mut Progress<'_>,
) -> Result<Vec<Value>> {
    let (clips, native) = match &layer.kind {
        LayerKind::Sequence { clips } => (clips.as_slice(), None),
        _ => (&[][..], lumit_core::sequence::placement::from_layer(layer)?),
    };
    let unsupported = !matches!(&layer.kind, LayerKind::Sequence { .. }) && native.is_none();
    if unsupported && layer.out_point <= layer.in_point {
        issues.insert((Issue::Omitted, layer.name.clone()));
    }
    let picture = !layer.audio_only;
    if picture && !unsupported && loses_picture(comp, layer) {
        issues.insert((Issue::Picture, layer.name.clone()));
    }
    if !layer.audio_routes.is_master()
        || layer.volume_db != Property::zero()
        || layer.pan != Property::zero()
        || layer.audio_gain_db != 0.0
        || layer.duck.is_some()
        || layer.pitch_follows_speed
        || (layer.audio_only && (!layer.effects.is_empty() || layer.switches.solo))
    {
        issues.insert((Issue::Mix, layer.name.clone()));
    }
    if layer.retime.is_some() {
        issues.insert((Issue::Retime, layer.name.clone()));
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
    let mut lanes: Vec<Vec<Span>> = vec![Vec::new()];
    for span in spans {
        let follows = |lane: &Vec<Span>| match lane.as_slice() {
            [.., before, last] => before.end <= span.start && last.end <= span.end,
            [last] => last.end <= span.end,
            [] => true,
        };
        match lanes.iter().position(follows) {
            Some(lane) => lanes[lane].push(span),
            None => lanes.push(vec![span]),
        }
    }
    let mut markers = marker_list(
        &layer.markers,
        layer.start_offset.0,
        comp.frame_rate,
        progress,
    )?;
    let mut tracks = Vec::with_capacity(lanes.len());
    for spans in &lanes {
        let markers = std::mem::take(&mut markers);
        tracks.push(track(doc, comp, layer, spans, markers, issues, progress)?);
    }
    Ok(tracks)
}

fn track(
    doc: &Document,
    comp: &Composition,
    layer: &Layer,
    spans: &[Span<'_>],
    markers: Vec<Value>,
    issues: &mut Issues,
    progress: &mut Progress<'_>,
) -> Result<Value> {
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
        "source_range": null, "effects": [], "markers": markers,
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
    if clip.retime.is_some() && layer.retime.is_none() {
        issues.insert((Issue::Retime, label.to_owned()));
    }
    if !clip.effects.is_empty()
        || clip.gain_keyed()
        || clip.gain_level() != 0.0
        || (!disabled && clip.opacity != 1.0)
        || clip.fade_in != Fade::default()
        || clip.fade_out != Fade::default()
        || clip.angle.is_some()
        || !clip.takes.is_empty()
        || clip.blend.is_some()
        || clip.inputs.is_some()
        || clip.grade_versions.is_some()
        || clip.interpolation != Default::default()
        || clip.placement.is_some()
        || !clip.masks.is_empty()
        || !clip.paint.is_empty()
        || clip.puppet.is_some()
        || clip.graph.is_some()
    {
        let kind = if layer.audio_only {
            Issue::Mix
        } else {
            Issue::Picture
        };
        issues.insert((kind, label.to_owned()));
    }
    if clip.edges.iter().flatten().any(|edge| edge.enabled) {
        issues.insert((Issue::Transition, label.to_owned()));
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
            if !item.interpretation.is_default()
                || item.colour_space.is_some()
                || item.source_layer.is_some()
            {
                issues.insert((Issue::Feature, label.to_owned()));
            }
            let path = Path::new(&item.media.absolute_path);
            if !lumit_media::is_file(path) {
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
                    Issue::Placeholder
                },
                label.to_owned(),
            ));
            json!({"OTIO_SCHEMA": "MissingReference.1", "metadata": {}, "name": label,
                "available_range": available, "available_image_bounds": null})
        }
    };
    Ok(json!({
        "OTIO_SCHEMA": "Clip.2", "metadata": {"lumit": {"link": clip.link, "linked_by_user": clip.linked_by_user, "audio_streams": clip.audio_streams}}, "name": label,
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
    start: Rational,
    fps: FrameRate,
    progress: &mut Progress<'_>,
) -> Result<Vec<Value>> {
    markers.iter().map(|marker| {
        progress.step()?;
        Ok(json!({"OTIO_SCHEMA": "Marker.2", "name": marker.label, "comment": "", "color": "RED",
            "metadata": {"lumit": {"colour": marker.colour}},
            "marked_range": range_json(start.checked_add(marker.time.0)?, marker.duration.unwrap_or(Rational::ZERO), fps)}))
    }).collect()
}
