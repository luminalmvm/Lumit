use super::{
    enabled, media_path, name, objects, range, rate, schema, time, Error, Issue, Issues, Progress,
    Result,
};
use lumit_core::edits::{base_layer, centred_transform};
use lumit_core::markers::Marker;
use lumit_core::model::{FootageItem, Layer, LayerKind, MediaRef};
use lumit_core::sequence::{Clip, ClipSource};
use lumit_core::time::{CompTime, FrameRate, Rational};
use serde_json::Value;
use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use uuid::Uuid;

pub(crate) struct Import {
    pub name: String,
    pub rate: FrameRate,
    pub dimensions: (u32, u32),
    pub duration: Rational,
    pub start: Rational,
    pub layers: Vec<Layer>,
    pub markers: Vec<Marker>,
    pub media: Vec<FootageItem>,
    pub issues: Issues,
}

pub(crate) fn read(path: &Path, progress: &mut Progress<'_>) -> Result<Import> {
    struct Input<'a>(std::fs::File, &'a std::sync::atomic::AtomicBool);
    impl Read for Input<'_> {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            if self.1.load(std::sync::atomic::Ordering::Acquire) {
                return Err(std::io::Error::other("Timeline transfer cancelled"));
            }
            self.0.read(buf)
        }
    }

    progress.check()?;
    let input = Input(std::fs::File::open(path)?, progress.cancelled);
    let parsed = serde_json::from_reader(std::io::BufReader::new(input));
    progress.check()?;
    let timeline: Value = parsed?;
    let stack = &timeline["tracks"];
    if schema(&timeline) != "Timeline" || schema(stack) != "Stack" {
        return Err(Error::Structure);
    }
    let rows = stack["children"].as_array().ok_or(Error::Structure)?;
    progress.extent(
        rows.iter()
            .map(|row| objects(&row["children"]).len() + 1)
            .sum(),
    );
    let mut issues = Issues::new();
    if !objects(&stack["effects"]).is_empty() {
        issues.insert((Issue::Feature, name(&timeline).to_owned()));
    }
    let meta = &timeline["metadata"]["lumit"];
    let start_time = &timeline["global_start_time"];
    let fps = metadata_rate(meta)
        .or_else(|| rate(start_time))
        .or_else(|| {
            rows.iter()
                .filter(|row| row["kind"] == "Video")
                .find_map(track_rate)
        })
        .or_else(|| {
            rows.iter()
                .find_map(track_rate)
                .filter(|rate| rate.fps() <= 240.0)
        })
        .unwrap_or(FrameRate::FPS_25);
    let dimensions = number(&meta["width"])
        .zip(number(&meta["height"]))
        .unwrap_or_else(|| {
            issues.insert((Issue::Settings, String::new()));
            (1920, 1080)
        });
    let parent = path.parent().unwrap_or_else(|| Path::new(""));
    let mut assets = Assets::default();
    let mut video = Vec::new();
    let mut audio = Vec::new();
    let mut duration = Rational::ZERO;
    for row in rows {
        progress.step()?;
        let (mut layer, length) =
            match track(row, dimensions, parent, &mut assets, &mut issues, progress) {
                Ok(read) => read,
                Err(Error::Cancelled) => return Err(Error::Cancelled),
                Err(_) => {
                    issues.insert((Issue::Omitted, name(row).to_owned()));
                    continue;
                }
            };
        duration = duration.max(length);
        layer.switches.audible &= enabled(stack);
        layer.switches.visible &= enabled(stack);
        if layer.audio_only {
            audio.push(layer);
        } else {
            video.push(layer);
        }
    }
    if video.is_empty() && audio.is_empty() && !rows.is_empty() {
        return Err(Error::Structure);
    }
    let mut cues = markers(stack, &mut issues, progress)?;
    if !stack["source_range"].is_null() {
        let (start, length) = range(&stack["source_range"])?;
        for layer in video.iter_mut().chain(audio.iter_mut()) {
            if let LayerKind::Sequence { clips } = &mut layer.kind {
                trim(clips, start, length, progress)?;
                trim_markers(&mut layer.markers, start, length, progress)?;
            }
        }
        trim_markers(&mut cues, start, length, progress)?;
        duration = length;
    }
    duration = duration.max(fps.frame_duration()?.0);
    let mut layers: Vec<Layer> = video.into_iter().rev().chain(audio).collect();
    for layer in &mut layers {
        layer.out_point = CompTime(duration);
    }
    Ok(Import {
        name: name(&timeline).to_owned(),
        rate: fps,
        dimensions,
        duration,
        start: if start_time.is_null() {
            Rational::ZERO
        } else {
            time(start_time)?
        },
        layers,
        markers: cues,
        media: assets.footage,
        issues,
    })
}

fn track(
    row: &Value,
    (width, height): (u32, u32),
    parent: &Path,
    assets: &mut Assets,
    issues: &mut Issues,
    progress: &mut Progress<'_>,
) -> Result<(Layer, Rational)> {
    if schema(row) != "Track" {
        return Err(Error::Structure);
    }
    let sound = match row["kind"].as_str() {
        Some("Video") => false,
        Some("Audio") => true,
        _ => return Err(Error::Structure),
    };
    let within = Some(&row["source_range"])
        .filter(|value| !value.is_null())
        .map(range)
        .transpose()?;
    let (mut clips, mut length) = clips(row, sound, parent, assets, issues, progress)?;
    let mut cues = markers(row, issues, progress)?;
    if let Some((start, trimmed)) = within {
        trim(&mut clips, start, trimmed, progress)?;
        trim_markers(&mut cues, start, trimmed, progress)?;
        length = trimmed;
    }
    let mut layer = base_layer(
        name(row).to_owned(),
        LayerKind::Sequence {
            clips: clips.into(),
        },
        length,
        centred_transform(width.into(), height.into(), width, height),
    );
    layer.audio_only = sound;
    layer.switches.audible = sound && enabled(row);
    layer.switches.visible = !sound && enabled(row);
    layer.markers = cues;
    if !objects(&row["effects"]).is_empty() {
        issues.insert((Issue::Feature, name(row).to_owned()));
    }
    Ok((layer, length))
}

fn number(value: &Value) -> Option<u32> {
    u32::try_from(value.as_u64()?)
        .ok()
        .filter(|value| *value > 0)
}

fn metadata_rate(meta: &Value) -> Option<FrameRate> {
    FrameRate::new(number(&meta["rate_num"])?, number(&meta["rate_den"])?).ok()
}

fn track_rate(track: &Value) -> Option<FrameRate> {
    objects(&track["children"])
        .iter()
        .find_map(|child| rate(&child["source_range"]["duration"]))
}

fn markers(owner: &Value, issues: &mut Issues, progress: &mut Progress<'_>) -> Result<Vec<Marker>> {
    let mut read = Vec::new();
    for value in objects(&owner["markers"]) {
        progress.step()?;
        let Ok((at, length)) = range(&value["marked_range"]) else {
            issues.insert((Issue::Omitted, name(value).to_owned()));
            continue;
        };
        let mut marker = Marker::user(Uuid::now_v7(), at);
        marker.label = name(value).to_owned();
        marker.duration = (length > Rational::ZERO).then_some(length);
        marker.colour = value["metadata"]["lumit"]["colour"]
            .as_u64()
            .and_then(|v| u8::try_from(v).ok());
        read.push(marker);
    }
    Ok(read)
}

fn reference(clip: &Value) -> &Value {
    clip["active_media_reference_key"]
        .as_str()
        .and_then(|key| clip["media_references"].get(key))
        .or_else(|| clip["media_references"].get("DEFAULT_MEDIA"))
        .or_else(|| clip.get("media_reference"))
        .unwrap_or(&Value::Null)
}

fn item_range(item: &Value, progress: &mut Progress<'_>) -> Result<(Rational, Rational)> {
    if !item["source_range"].is_null() {
        return range(&item["source_range"]);
    }
    match schema(item) {
        "Clip" => range(&reference(item)["available_range"]),
        "Stack" | "Track" => {
            let mut duration = Rational::ZERO;
            for child in objects(&item["children"]) {
                progress.step()?;
                if schema(child) != "Transition" {
                    let length = item_range(child, progress)?.1;
                    duration = if schema(item) == "Stack" {
                        duration.max(length)
                    } else {
                        duration.checked_add(length)?
                    };
                }
            }
            Ok((Rational::ZERO, duration))
        }
        _ => Err(Error::Structure),
    }
}

#[derive(Default)]
struct Assets {
    footage: Vec<FootageItem>,
    paths: BTreeMap<PathBuf, Uuid>,
    links: BTreeMap<Uuid, Uuid>,
}

impl Assets {
    fn source(&mut self, parent: &Path, item: &Value, issues: &mut Issues) -> ClipSource {
        let media = reference(item);
        let target = media["target_url"].as_str().unwrap_or_default();
        let path = media_path(parent, target);
        if let Some(id) = path.as_ref().and_then(|path| self.paths.get(path)) {
            return ClipSource::Footage(*id);
        }
        let file_name = path
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|s| s.to_string_lossy().into_owned());
        let label = file_name.unwrap_or_else(|| name(item).to_owned());
        let id = Uuid::now_v7();
        let present = path.as_ref().is_some_and(|p| lumit_media::is_file(p));
        if !present {
            let issue = if matches!(schema(media), "" | "ExternalReference" | "MissingReference")
                && schema(item) == "Clip"
            {
                Issue::Media
            } else {
                Issue::Feature
            };
            issues.insert((issue, label.clone()));
        }
        let found = path.as_ref().filter(|_| present);
        let fingerprint = found.and_then(|file| lumit_project::fingerprint_path(file).ok());
        let interpretation = found.map_or_else(Default::default, |file| {
            lumit_render::source::imported_interpretation(file)
        });
        self.footage.push(FootageItem {
            id,
            name: label.clone(),
            media: MediaRef {
                relative_path: label,
                absolute_path: path
                    .as_ref()
                    .map_or_else(String::new, |p| p.to_string_lossy().into_owned()),
                fingerprint,
                extra: Default::default(),
            },
            sequence: None,
            extra: Default::default(),
            colour_space: None,
            source_layer: None,
            interpretation,
        });
        if let Some(path) = path {
            self.paths.insert(path, id);
        }
        ClipSource::Footage(id)
    }
}

fn timing(
    item: &Value,
    progress: &mut Progress<'_>,
) -> Result<Option<(Rational, Rational, Rational)>> {
    let read = item_range(item, progress).and_then(|(start, length)| {
        let available = &reference(item)["available_range"];
        let available = if available.is_null() {
            Rational::ZERO
        } else {
            range(available)?.0
        };
        Ok((start, length, available))
    });
    match read {
        Ok(read) => Ok(Some(read)),
        Err(Error::Cancelled) => Err(Error::Cancelled),
        Err(_) => Ok(None),
    }
}

fn clips(
    row: &Value,
    audio: bool,
    parent: &Path,
    assets: &mut Assets,
    issues: &mut Issues,
    progress: &mut Progress<'_>,
) -> Result<(Vec<Clip>, Rational)> {
    let mut clips: Vec<Clip> = Vec::new();
    let mut cursor = Rational::ZERO;
    let mut pending = None;
    for item in row["children"].as_array().ok_or(Error::Structure)? {
        progress.step()?;
        if schema(item) == "Transition" {
            pending = Some(item);
            continue;
        }
        let Some((start, length, available)) = timing(item, progress)? else {
            issues.insert((Issue::Omitted, name(item).to_owned()));
            if pending.take().is_some() {
                issues.insert((Issue::Transition, name(row).to_owned()));
            }
            continue;
        };
        if schema(item) == "Gap" {
            if pending.take().is_some() {
                issues.insert((Issue::Transition, name(row).to_owned()));
            }
            cursor = cursor.checked_add(length)?;
            continue;
        }
        if length == Rational::ZERO {
            continue;
        }
        let media = reference(item);
        let source_in = start.checked_sub(available)?;
        let mut clip = Clip::new(
            assets.source(parent, item, issues),
            source_in,
            source_in.checked_add(length)?,
            cursor,
            length,
        );
        clip.audible = audio && enabled(item);
        if let Ok(streams) =
            serde_json::from_value(item["metadata"]["lumit"]["audio_streams"].clone())
        {
            clip.audio_streams = streams;
        }
        if !audio && !enabled(item) {
            clip.opacity = 0.0;
        }
        if !name(item).is_empty() {
            clip.extra
                .insert("otio_name".into(), Value::String(name(item).to_owned()));
        }
        if !media["available_range"].is_null() {
            clip.extra.insert(
                "otio_available_range".into(),
                media["available_range"].clone(),
            );
        }
        if let Some(id) = item["metadata"]["lumit"]["link"]
            .as_str()
            .and_then(|id| Uuid::parse_str(id).ok())
        {
            clip.link = Some(*assets.links.entry(id).or_insert_with(Uuid::now_v7));
            clip.linked_by_user = item["metadata"]["lumit"]["linked_by_user"]
                .as_bool()
                .unwrap_or(false);
        }
        if !objects(&item["effects"]).is_empty() || !objects(&item["markers"]).is_empty() {
            issues.insert((Issue::Feature, name(item).to_owned()));
        }
        if let Some(transition) = pending.take().filter(|value| enabled(value)) {
            if !matches!(dissolve(&mut clips, &mut clip, transition), Ok(true)) {
                issues.insert((Issue::Transition, name(row).to_owned()));
            }
        }
        cursor = cursor.checked_add(length)?;
        clips.push(clip);
    }
    if pending.is_some() {
        issues.insert((Issue::Transition, name(row).to_owned()));
    }
    Ok((clips, cursor))
}

fn dissolve(clips: &mut [Clip], clip: &mut Clip, transition: &Value) -> Result<bool> {
    if transition["transition_type"] != "SMPTE_Dissolve" {
        return Ok(false);
    }
    let [earlier @ .., previous] = clips else {
        return Ok(false);
    };
    let before = time(&transition["in_offset"])?;
    let after = time(&transition["out_offset"])?;
    let at = clip.place_start.checked_sub(before)?;
    if previous.place_end() != clip.place_start
        || before < Rational::ZERO
        || after < Rational::ZERO
        || at < previous.place_start
        || after > clip.place_duration
        || earlier
            .last()
            .is_some_and(|earlier| earlier.place_end() > at)
        || clip.source_in < before
    {
        return Ok(false);
    }
    previous.place_duration = previous.place_duration.checked_add(after)?;
    previous.source_out = previous.source_out.checked_add(after)?;
    clip.extra
        .insert("otio_transition_in".into(), serde_json::to_value(before)?);
    clip.place_start = at;
    clip.place_duration = clip.place_duration.checked_add(before)?;
    clip.source_in = clip.source_in.checked_sub(before)?;
    Ok(true)
}

fn trim_markers(
    markers: &mut Vec<Marker>,
    start: Rational,
    duration: Rational,
    progress: &mut Progress<'_>,
) -> Result<()> {
    let end = start.checked_add(duration)?;
    let mut visible = Vec::with_capacity(markers.len());
    for mut cue in markers.drain(..) {
        progress.check()?;
        let at = cue.time.0;
        if let Some(length) = cue.duration {
            let to = at.checked_add(length)?.min(end);
            let from = at.max(start);
            if to <= from {
                continue;
            }
            cue.duration = Some(to.checked_sub(from)?);
            cue.time = CompTime(from.checked_sub(start)?);
        } else if at >= start && at < end {
            cue.time = CompTime(at.checked_sub(start)?);
        } else {
            continue;
        }
        visible.push(cue);
    }
    *markers = visible;
    Ok(())
}

fn trim(
    clips: &mut Vec<Clip>,
    start: Rational,
    duration: Rational,
    progress: &mut Progress<'_>,
) -> Result<()> {
    let end = start.checked_add(duration)?;
    let mut trimmed = Vec::new();
    for mut clip in clips.drain(..) {
        progress.step()?;
        let from = clip.place_start.max(start);
        let to = clip.place_end().min(end);
        if to <= from {
            continue;
        }
        clip.source_in = clip
            .source_in
            .checked_add(from.checked_sub(clip.place_start)?)?;
        clip.place_start = from.checked_sub(start)?;
        clip.place_duration = to.checked_sub(from)?;
        clip.source_out = clip.source_in.checked_add(clip.place_duration)?;
        trimmed.push(clip);
    }
    *clips = trimmed;
    Ok(())
}
