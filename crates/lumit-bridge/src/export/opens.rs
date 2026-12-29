use std::sync::Arc;

use serde_json::{Map, Value};

use lumit_core::model::{Composition, Document};
use lumit_media::encode::VideoCodec;
use lumit_render::colour::ColourState;
use lumit_render::export::format::{ExportFormat, ExportLoudness};
use lumit_render::export::outputs::{spec_for, AlsoWrite};
use lumit_render::export::{Channels, ExportSpec, WhenDone};
use lumit_render::export_defaults::{ExportDefaults, Start};
use lumit_render::export_presets::PresetLibrary;
use lumit_render::headless::AudioJobsBuilder;

use super::{caps, export_format, format_key, from_export_spec, spec_check, to_export_spec};
use crate::api::export::opens::BridgeExportOpening;

const RESOLUTION: &str = "resolution";
const RESIZED_FROM: &str = "resized_from";
const CODEC: &str = "codec";

pub(crate) struct Opens<'a> {
    pub library: PresetLibrary,
    pub comp: Option<&'a Composition>,
    pub colour: Option<&'a ColourState>,
    pub silent: &'a dyn Fn() -> bool,
}

pub(crate) fn stored(library: &PresetLibrary) -> ExportDefaults {
    carried_over(library, ExportDefaults::load_default())
}

pub(crate) fn change_stored(
    edit: impl FnOnce(&PresetLibrary, &mut ExportDefaults) -> Result<(), String>,
) -> Result<(), String> {
    let library = PresetLibrary::load_default();
    ExportDefaults::change_default(|kept| {
        *kept = carried_over(&library, std::mem::take(kept));
        edit(&library, kept)
    })
}

pub(crate) fn silent(doc: &Arc<Document>, comp: &Composition) -> bool {
    let mut sound = AudioJobsBuilder::from_memory();
    !(comp.layers.iter()).any(|l| sound.layer_has_audio(doc, l))
}

fn carried_over(library: &PresetLibrary, mut stored: ExportDefaults) -> ExportDefaults {
    let codec = std::mem::take(&mut stored.codec);
    let Ok(format) = export_format(&codec) else {
        return stored;
    };
    let preset = std::mem::take(&mut stored.chosen).preset;
    let (preset, base) = match library.get(&preset, None) {
        Some(base) => (preset, base),
        None => (String::new(), ExportSpec::default()),
    };
    stored.chosen = if !preset.is_empty() && base.format == format {
        Start::preset(&preset)
    } else {
        let changed = changes(&in_format(&base, format), &base, &preset);
        Start { preset, changed }
    };
    stored
}

fn in_format(base: &ExportSpec, format: ExportFormat) -> ExportSpec {
    let caps = format.caps();
    let also = AlsoWrite {
        format,
        suffix: String::new(),
    };
    let mut spec = ExportSpec {
        bitrate: base.bitrate,
        alpha: format.usual_alpha(),
        ..spec_for(base, &also)
    };
    if format == ExportFormat::Video(VideoCodec::HapAlpha) {
        spec.channels = Channels::RgbAlpha;
    }
    if let Some(depth) = caps
        .depths
        .first()
        .filter(|_| !caps.depths.contains(&spec.depth))
    {
        spec.depth = *depth;
    }
    if caps.audio && !caps.audio_rates.contains(&spec.audio_rate) {
        spec.audio_rate = ExportSpec::default().audio_rate;
    }
    if caps.video && !caps.colour_spaces.contains(&spec.colour_space) {
        spec.colour_space = Default::default();
    }
    spec
}

fn changes(spec: &ExportSpec, base: &ExportSpec, preset: &str) -> Map<String, Value> {
    let fields = |spec: &ExportSpec| serde_json::to_value(spec).unwrap_or_default();
    let (Value::Object(mut changed), base) = (fields(spec), fields(base)) else {
        return Map::new();
    };
    changed.retain(|field, value| preset.is_empty() && field == "format" || base[field] != *value);
    changed
}

fn base_of(
    library: &PresetLibrary,
    preset: &str,
    comp: Option<&Composition>,
) -> Option<ExportSpec> {
    if preset.is_empty() {
        return Some(ExportSpec {
            loudness: comp
                .and_then(|c| c.loudness_target)
                .map(|t| ExportLoudness {
                    lufs: t.lufs,
                    true_peak_db: t.true_peak_db,
                }),
            ..ExportSpec::default()
        });
    }
    to_export_spec(&from_export_spec(&library.get(preset, comp)?)?, 0, 0).ok()
}

pub(crate) fn used(
    library: &PresetLibrary,
    opening: &BridgeExportOpening,
    comp: &Composition,
) -> Result<Start, String> {
    let sent = to_export_spec(&opening.spec, comp.width, comp.height)?;
    let spec = ExportSpec {
        range: None,
        metadata: Default::default(),
        when_done: WhenDone::default(),
        target: sent.target.filter(|_| opening.resolution <= 1),
        ..sent
    };
    let (preset, base) = match base_of(library, &opening.base, Some(comp)) {
        Some(base) => (opening.base.as_str(), base),
        None => ("", base_of(library, "", Some(comp)).unwrap_or_default()),
    };
    let mut changed = changes(&spec, &base, preset);
    if base.crop.is_none() && changed.remove("crop").is_some() {
        changed.retain(|field, size| field != "target" || size.is_null());
    }
    if changed.get("target").is_some_and(|size| !size.is_null()) {
        changed.insert(RESIZED_FROM.into(), vec![comp.width, comp.height].into());
    }
    if opening.resolution > 1 {
        changed.insert(RESOLUTION.into(), opening.resolution.into());
    }
    if opening.spec.codec != format_key(spec.format) {
        changed.insert(CODEC.into(), opening.spec.codec.clone().into());
    }
    Ok(Start {
        preset: preset.to_owned(),
        changed,
    })
}

impl Opens<'_> {
    pub(crate) fn settings(&self, stored: &ExportDefaults) -> Option<BridgeExportOpening> {
        self.first(vec![stored.chosen.clone(), stored.last.clone()])
    }

    pub(crate) fn preset(&self, stored: &ExportDefaults) -> Option<String> {
        let starts = [&stored.chosen, &stored.last].map(|s| Start::preset(&s.preset));
        self.first(starts.into()).map(|o| o.base)
    }

    fn first(&self, starts: Vec<Start>) -> Option<BridgeExportOpening> {
        let listed = self.library.list(self.comp, &[]);
        (starts.into_iter().filter(Start::is_set))
            .chain(listed.iter().map(|p| Start::preset(&p.name)))
            .filter_map(|start| self.on(&start))
            .find(|opening| self.works(opening))
    }

    fn on(&self, start: &Start) -> Option<BridgeExportOpening> {
        let base = base_of(&self.library, &start.preset, self.comp)?;
        let mut changed = start.changed.clone();
        let resolution = changed.remove(RESOLUTION).and_then(|v| v.as_u64());
        let codec = changed.remove(CODEC);
        let from = changed.remove(RESIZED_FROM);
        if let (Some(from), Some(comp)) = (from, self.comp) {
            let (w, h) = serde_json::from_value::<(u32, u32)>(from).ok()?;
            if u64::from(w) * u64::from(comp.height) != u64::from(h) * u64::from(comp.width) {
                changed.insert("target".into(), Value::Null);
            }
        }
        let mut fields = serde_json::to_value(&base).ok()?;
        fields.as_object_mut()?.extend(changed);
        let spec: ExportSpec = serde_json::from_value(fields).ok()?;
        let resolution = resolution.map_or(1, |r| r.clamp(1, 4) as u32);
        let mut bridged = from_export_spec(&spec)?;
        if let Some(Value::String(codec)) = codec {
            bridged.codec = codec;
        } else if spec == base && resolution == 1 {
            bridged.preset = start.preset.clone();
        }
        Some(BridgeExportOpening {
            spec: bridged,
            base: start.preset.clone(),
            resolution,
        })
    }

    fn works(&self, opening: &BridgeExportOpening) -> bool {
        let caps = caps::format_caps(&opening.spec.codec);
        let here = |format: ExportFormat| format.in_this_build();
        export_format(&opening.spec.codec).is_ok_and(here)
            && (caps.video || caps.audio && !(self.silent)())
            && self
                .colour
                .is_none_or(|c| spec_check(&opening.spec, c).is_empty())
    }
}

#[cfg(all(test, feature = "media"))]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests;
