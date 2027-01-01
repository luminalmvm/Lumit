use std::path::{Path, PathBuf};
use std::sync::Arc;

use lumit_core::group::retime::GroupClocks;
use lumit_core::model::{
    any_picture_solo, Composition, Document, Layer, LayerKind, LightKind, ProjectItem,
};
use lumit_core::sequence::{Clip, ClipSource};
use lumit_core::time::{CompTime, Rational};
use lumit_render::export::format::ExportFormat;
use lumit_render::export::{
    apply_render_overrides, frame_span, own_footage, sound_only, ExportSpec,
};
use lumit_render::headless::AudioJobsBuilder;
use lumit_render::mix::jobs::AudioJob;
use uuid::Uuid;

use super::{taken, to_export_spec, with_format_extension};
use crate::api::export::check::BridgeExportFaults;
use crate::api::export::BridgeExportSpec;
use crate::api::footage::FootageReference;
use crate::footage::Here;
use crate::render::{preset_picture, PreviewAlpha};

pub(crate) struct Asked<'a> {
    pub project: Uuid,
    pub doc: Arc<Document>,
    pub comp: Uuid,
    pub spec: &'a BridgeExportSpec,
}

impl Asked<'_> {
    pub(crate) fn delivered(&self) -> Option<(Arc<Document>, ExportSpec)> {
        let comp = self.doc.comp(self.comp)?;
        let spec = to_export_spec(self.spec, comp.width, comp.height).ok()?;
        let doc = apply_render_overrides(&self.doc, &spec.render_options());
        Some((doc.unwrap_or_else(|| self.doc.clone()), spec))
    }

    pub(crate) fn faults(&self, path: &str, except: Option<u32>) -> BridgeExportFaults {
        let mut found = BridgeExportFaults::default();
        let Some((doc, spec)) = self.delivered() else {
            return found;
        };
        let Some(comp) = doc.comp(self.comp) else {
            return found;
        };
        let caps = spec.format.caps();
        let pictures = caps.video;
        let mut sound = AudioJobsBuilder::new();
        self.missing(&mut found);
        if (self.spec.honour_solo || !pictures) && (pictures || caps.audio) {
            found.solo = self.left_out(pictures, &mut sound);
        }
        if let Some((from, to)) = pictures.then(|| shown(comp)).flatten() {
            found.shows_from = from;
            found.shows_to = to;
        }
        found.silent = !(comp.layers.iter()).any(|l| sound.layer_has_audio(&doc, l));
        if caps.audio && self.spec.include_audio {
            found.muted = muted(&doc, comp, &mut sound);
        }
        if !path.is_empty() {
            self.place(path, except, (&doc, comp, &spec), &mut sound, &mut found);
        }
        found
    }

    pub(crate) fn see_through(&self, middle: u32, quiet: impl Fn() -> bool) -> bool {
        let Some((doc, spec)) = self.delivered() else {
            return false;
        };
        let Some(comp) = doc
            .comp(self.comp)
            .filter(|c| c.background.0[..3] == [0.0; 3])
        else {
            return false;
        };
        let (first, end) = frame_span(comp, &spec);
        let quarter = (end - first) / 4;
        let around = [first + quarter, end - 1 - quarter];
        std::iter::once(u64::from(middle))
            .chain(around.map(|at| at as u64).into_iter().filter(|_| quiet()))
            .any(|frame| {
                preset_picture(&doc, self.comp, frame, 128, PreviewAlpha::Straight)
                    .is_some_and(|(rgba, ..)| rgba.chunks_exact(4).any(|px| px[3] < 250))
            })
    }

    fn missing(&self, found: &mut BridgeExportFaults) {
        if cfg!(target_arch = "wasm32") {
            return;
        }
        for id in lumit_core::edits::reached_footage(&self.doc, self.comp) {
            let Some(ProjectItem::Footage(footage)) = self.doc.item(id) else {
                continue;
            };
            if crate::footage::here(footage) == Here::Missing {
                if found.missing.is_empty() {
                    found.missing_name = footage.name.clone();
                }
                found.missing.push(FootageReference::new(self.project, id));
            }
        }
    }

    fn left_out(&self, pictures: bool, sound: &mut AudioJobsBuilder) -> u32 {
        let keeps = |l: &Layer| {
            l.switches.solo || l.is_bus() || l.switches.guide && !self.spec.render_guides
        };
        let mut count = 0;
        for id in lumit_core::edits::reached_comps(&self.doc, self.comp) {
            let Some(comp) = self.doc.comp(id) else {
                continue;
            };
            let seen = pictures && any_picture_solo(comp);
            let heard = comp
                .layers
                .iter()
                .any(|l| l.switches.solo && (l.audio_only || sound.layer_has_audio(&self.doc, l)));
            count += comp
                .layers
                .iter()
                .filter(|l| !keeps(l))
                .filter(|l| {
                    seen && l.switches.visible && l.can_adjust()
                        || heard && l.audio_only && l.switches.audible && !l.switches.solo_safe
                })
                .count();
        }
        u32::try_from(count).unwrap_or(u32::MAX)
    }

    fn place(
        &self,
        path: &str,
        except: Option<u32>,
        (doc, comp, spec): (&Arc<Document>, &Composition, &ExportSpec),
        sound: &mut AudioJobsBuilder,
        found: &mut BridgeExportFaults,
    ) {
        let asked = self.spec;
        let path = with_format_extension(path, &asked.codec);
        let writes = taken::Writes {
            codec: &asked.codec,
            captions: asked.captions,
            also: &asked.also,
            stems: &sound_only::stem_names(comp, spec),
        };
        let in_the_way = |path: &str, except| taken::in_the_way(path, &writes, except);
        found.room = crate::framecache::disk::free_bytes(Path::new(&path)).map(|n| n as f64);
        if let Some(there) = in_the_way(&path, except) {
            let outs = writes.files(&path).into_iter().map(PathBuf::from);
            let outs: Vec<_> = outs.chain([there.clone()]).collect();
            let jobs = jobs(sound, doc, comp);
            let outs = outs.iter().map(PathBuf::as_path);
            found.own = own_footage::refuse(doc, comp.id, &jobs, outs).is_err();
            found.there = there.file_name().map(|n| n.to_string_lossy().into_owned());
            found.free = taken::numbered(&path, |p| in_the_way(p, None).is_some());
        }
    }
}

pub(crate) fn addon_missing(
    doc: &Arc<Document>,
    comp: Uuid,
    spec: &BridgeExportSpec,
) -> Option<&'static str> {
    let asked = Asked {
        project: doc.id,
        doc: doc.clone(),
        comp,
        spec,
    };
    let delivered = asked.delivered();
    if (delivered.iter()).any(|(_, spec)| matches!(spec.format, ExportFormat::Audio(_))) {
        return None;
    }
    let unopened = delivered.is_some_and(|(doc, spec)| {
        let mut models = models(&doc, comp, &spec).into_iter();
        models.any(|item| lumit_render::model::needs_addon(&doc, item))
    });
    if unopened {
        return Some(crate::api::blender::ADDON);
    }
    let flow = !lumit_render::decode::addon_needs(doc).is_empty();
    flow.then_some(lumit_ml::runtime::RUNTIME_ID)
}

fn models(doc: &Document, comp: Uuid, spec: &ExportSpec) -> Vec<Uuid> {
    let mut comps = vec![comp];
    let mut found = Vec::new();
    let mut at = 0;
    while let Some(&id) = comps.get(at) {
        at += 1;
        let Some(scene) = doc.comp(id) else {
            continue;
        };
        let solo = any_picture_solo(scene);
        let timed = at == 1 && scene.graph.is_none() && GroupClocks::new(scene).is_empty();
        let (start, end) = frame_span(scene, spec);
        let frame = |t| usize::try_from(scene.frame_rate.frame_from(CompTime(t))).unwrap_or(0);
        let shows = |l: &&Layer| {
            l.switches.visible
                && !l.graph.out_unwired
                && (!solo || l.switches.solo)
                && (!timed
                    || drawn(l).is_some_and(|(from, to)| frame(from) < end && frame(to) > start))
        };
        for layer in scene.layers.iter().filter(shows) {
            let at = |t: Rational| t.checked_add(layer.start_offset.0).ok().map(frame);
            let plays = |clip: &&Clip| {
                !timed
                    || layer.retime.is_some()
                    || at(clip.place_start)
                        .zip(at(clip.place_end()))
                        .is_none_or(|(from, to)| from < end && to > start)
            };
            match &layer.kind {
                LayerKind::Model { item, .. } if !found.contains(item) => found.push(*item),
                LayerKind::Precomp { comp } if !comps.contains(comp) => comps.push(*comp),
                LayerKind::Sequence { clips } => {
                    for clip in clips.iter().filter(plays) {
                        match clip.source {
                            ClipSource::Comp(comp) if !comps.contains(&comp) => comps.push(comp),
                            _ => {}
                        }
                    }
                }
                _ => {}
            }
        }
    }
    found
}

fn jobs(sound: &mut AudioJobsBuilder, doc: &Arc<Document>, comp: &Composition) -> Vec<AudioJob> {
    let made = lumit_render::drawing_thread::within(|| sound.audio_jobs(doc, comp));
    made.unwrap_or_default()
}

fn muted(doc: &Arc<Document>, comp: &Composition, sound: &mut AudioJobsBuilder) -> Vec<Uuid> {
    let layers = || comp.layers.iter().filter(|l| l.audio_only && !l.is_bus());
    if layers().any(|l| l.switches.audible) || !jobs(sound, doc, comp).is_empty() {
        return Vec::new();
    }
    layers()
        .filter(|l| sound.layer_has_audio(doc, l))
        .map(|l| l.id)
        .collect()
}

pub(crate) fn shown(comp: &Composition) -> Option<(u32, u32)> {
    if comp.graph.is_some() || !GroupClocks::new(comp).is_empty() {
        return None;
    }
    let solo = any_picture_solo(comp);
    let sky = |l: &Layer| matches!(&l.kind, LayerKind::Light { light } if light.kind == LightKind::Environment);
    let spans = || {
        comp.layers
            .iter()
            .filter(|l| l.switches.visible && (l.can_adjust() || sky(l)))
            .filter(|l| !solo || l.switches.solo || sky(l))
            .filter_map(drawn)
    };
    let from = spans().map(|(from, _)| from).min()?;
    let to = spans().map(|(_, to)| to).max()?;
    let frame = |t| u32::try_from(comp.frame_rate.frame_from(CompTime(t)).max(0)).ok();
    Some((frame(from)?, frame(to)?))
}

fn drawn(layer: &Layer) -> Option<(Rational, Rational)> {
    let (mut from, mut to) = (layer.in_point.0, layer.out_point.0);
    if let (LayerKind::Sequence { clips }, None) = (&layer.kind, &layer.retime) {
        let at = |t: Rational| t.checked_add(layer.start_offset.0).ok();
        from = from.max(at(clips.iter().map(|c| c.place_start).min()?)?);
        to = to.min(at(clips.iter().map(|c| c.place_end()).max()?)?);
    }
    (from < to).then_some((from, to))
}

#[cfg(all(test, feature = "media"))]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests;
