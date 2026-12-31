use super::*;
use crate::export::rate::Clock;
use lumit_core::time::{CompTime, FrameRate};

fn first_frame_at_or_after(rate: FrameRate, at: CompTime) -> Option<u64> {
    let floor = rate.frame_at(at);
    let fraction = rate.time_of_frame(floor).ok()? < at;
    u64::try_from(floor.saturating_add(i64::from(fraction))).ok()
}

#[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
pub(super) fn reverse_span(
    (comp, clock): (&Composition, Option<Clock>),
    layer: Uuid,
    frame: u64,
    cap: usize,
) -> (usize, bool) {
    let range = || {
        let layer = comp.layers.iter().find(|l| l.id == layer)?;
        let LayerKind::Sequence { clips } = &layer.kind else {
            return None;
        };
        let (rate, offset) = match clock {
            Some(clock) => (
                clock.rate,
                layer.start_offset.0.checked_sub(clock.start).ok()?,
            ),
            None => (comp.frame_rate, layer.start_offset.0),
        };
        let at = |n| rate.time_of_frame(n).ok()?.0.checked_sub(offset).ok();
        let now = i64::try_from(frame).ok()?;
        let start = at(now.saturating_sub(2 * cap as i64 + 1))?;
        let end = at(now)?;
        let boundary = clips.starting_in(start, end).map(|c| c.place_start).max()?;
        let first = first_frame_at_or_after(rate, CompTime(boundary.checked_add(offset).ok()?))?;
        let left = usize::try_from(frame.checked_sub(first)?)
            .ok()?
            .saturating_add(1);
        Some((left.div_ceil(left.div_ceil(cap)), left <= cap))
    };
    range().unwrap_or((cap, false))
}

impl HeadlessRenderer {
    #[must_use]
    pub fn decode_memory(&self) -> (usize, usize) {
        let (bytes, count) = self.pool.memory();
        #[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
        let count = count + self.video_sources.decoder_count();
        (bytes, count)
    }

    pub fn prefetch_wants(
        &mut self,
        doc: &Arc<Document>,
        comp_id: Uuid,
        frame: u64,
        quality: Quality,
    ) -> Vec<PrefetchWant> {
        let jobs = self.prefetch_plan(doc, comp_id, frame, quality);
        self.prefetch_jobs((doc, comp_id, quality), &jobs, frame, None)
    }

    fn prefetch_plan(
        &mut self,
        doc: &Arc<Document>,
        comp_id: Uuid,
        frame: u64,
        quality: Quality,
    ) -> Vec<crate::decode::CompJob> {
        let Some(comp) = doc.comp(comp_id) else {
            return Vec::new();
        };
        let t = Clock::moment(self.clock, comp, frame);
        crate::plan::plan_comp_frame_held(
            doc,
            comp,
            t,
            quality,
            &ProbeView {
                doc,
                probes: &self.probes,
            },
            None,
        )
    }

    fn prefetch_jobs(
        &mut self,
        (doc, comp_id, quality): (&Arc<Document>, Uuid, Quality),
        jobs: &[crate::decode::CompJob],
        frame: u64,
        previous: Option<&[crate::decode::CompJob]>,
    ) -> Vec<PrefetchWant> {
        #[cfg(not(target_arch = "wasm32"))]
        let raw = doc.comp(comp_id).map_or_else(Default::default, |comp| {
            let t = Clock::moment(self.clock, comp, frame);
            self.video_layers(doc, comp, t, jobs, quality, Present::Rgba8)
        });
        #[cfg(target_arch = "wasm32")]
        let raw = {
            let _ = (doc, comp_id, quality);
            std::collections::HashSet::<Uuid>::new()
        };
        #[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
        let resident = crate::vulkan_sources::eligible_jobs(jobs);
        let mut wants = Vec::new();
        let mut asked = std::collections::HashSet::new();
        #[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
        let missing = {
            let mut visits = std::collections::HashMap::<Uuid, usize>::new();
            let prepare = !self.gpu.vram_pressure().should_trim();
            let mut seen = std::collections::HashSet::new();
            let sources = &mut self.video_sources;
            let probes = self.probes.borrow();
            let moving = move |job: &CompJob| {
                [
                    probes.originals.get(&job.item),
                    probes.proxies.get(&job.item),
                ]
                .into_iter()
                .flatten()
                .any(|(source, probe)| {
                    *source == job.source
                        && matches!(probe, Probe::Ok { frames, .. } if *frames > 1)
                })
            };
            jobs.iter().flat_map(move |job| {
                let under = crate::overlap::under(job);
                let mut head = true;
                let mut tail = under.is_some();
                if resident.contains(&(job.layer, job.at.to_bits())) {
                    let visit = visits.entry(job.layer).or_default();
                    if prepare
                        && jobs.len() > 1
                        && crate::vulkan_sources::single_frame(job).is_some_and(|k| !seen.insert(k))
                    {
                        head = false;
                    } else if prepare {
                        let before = previous
                            .and_then(|before| {
                                before
                                    .iter()
                                    .filter(|p| p.layer == job.layer)
                                    .nth(*visit)
                                    .filter(|p| p.source == job.source)
                            })
                            .map(|p| p.source_frame);
                        head = !moving(job)
                            || !sources.prepare_ahead(
                                job,
                                *visit,
                                false,
                                before,
                                frame,
                                previous.is_none(),
                            );
                        tail = under.is_some_and(|under| {
                            !moving(under)
                                || !sources.prepare_ahead(
                                    under,
                                    *visit,
                                    true,
                                    None,
                                    frame,
                                    previous.is_none(),
                                )
                        });
                    }
                    *visit += 1;
                }
                head.then_some(job)
                    .into_iter()
                    .chain(under.filter(|_| tail))
            })
        };
        #[cfg(not(all(feature = "desktop-vulkan", any(windows, target_os = "linux"))))]
        let missing = {
            let _ = (frame, previous);
            jobs.iter()
                .flat_map(|job| std::iter::once(job).chain(crate::overlap::under(job)))
        };
        for job in missing {
            if job.slate {
                continue;
            }
            let mut want = |frame: usize| {
                if !asked.insert((job.item, frame, job.target_width)) {
                    return;
                }
                wants.push(PrefetchWant {
                    item: job.item,
                    source: job.source.clone(),
                    frame,
                    target_width: job.target_width,
                    planes: raw
                        .contains(&job.layer)
                        .then_some((job.natural_w, job.natural_h)),
                });
            };
            want(job.source_frame);
            if let Some((ceil, _)) = job.blend {
                want(ceil);
            }
            for &(_, neighbour) in &job.temporal {
                want(neighbour);
            }
            for sample in &job.shutter {
                want(sample.source_frame);
                if let Some((ceil, _)) = sample.blend {
                    want(ceil);
                }
            }
        }
        wants
    }

    pub fn cut_wants(
        &mut self,
        doc: &Arc<Document>,
        comp_id: Uuid,
        after: u64,
        through: u64,
        quality: Quality,
    ) -> Vec<PrefetchWant> {
        self.upcoming_cuts(doc, comp_id, after, through, quality, true)
    }

    #[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
    pub fn prime_playback(
        &mut self,
        doc: &Arc<Document>,
        comp_id: Uuid,
        after: u64,
        through: u64,
        quality: Quality,
    ) {
        if self.video_sources.decoder_count() > 0 && !self.gpu.vram_pressure().should_trim() {
            self.upcoming_cuts(doc, comp_id, after, through, quality, false);
        }
    }

    fn upcoming_cuts(
        &mut self,
        doc: &Arc<Document>,
        comp_id: Uuid,
        after: u64,
        through: u64,
        quality: Quality,
        playing: bool,
    ) -> Vec<PrefetchWant> {
        let Some(comp) = doc.comp(comp_id) else {
            return Vec::new();
        };
        let further = if playing {
            through.saturating_add(comp.frame_rate.fps().round().max(1.0) as u64)
        } else {
            through
        };
        let sequence_rate = if comp.frame_rate.num() < comp.frame_rate.den() {
            FrameRate::new(1, 1).unwrap_or(comp.frame_rate)
        } else {
            comp.frame_rate
        };
        let at = |frame| sequence_rate.time_of_frame(i64::try_from(frame).ok()?).ok();
        let window = at(after).zip(at(further));
        let mut starts: Vec<u64> = Vec::new();
        let mut coming: Vec<&FootageItem> = Vec::new();
        for layer in comp.layers.iter().filter(|l| !l.audio_only) {
            if crate::cancel::requested() {
                return Vec::new();
            }
            let LayerKind::Sequence { clips } = &layer.kind else {
                if let Some(first) = first_frame_at_or_after(comp.frame_rate, layer.in_point)
                    .filter(|&first| layer.switches.visible && first > after && first <= further)
                {
                    let items = match layer.kind {
                        LayerKind::Footage { item } => vec![item],
                        LayerKind::Precomp { comp } => Self::upcoming_comp(doc, comp, None),
                        _ => Vec::new(),
                    };
                    if !items.is_empty() && first <= through {
                        starts.push(first);
                    }
                    coming.extend(items.into_iter().filter_map(|id| match doc.item(id) {
                        Some(ProjectItem::Footage(f)) => Some(f),
                        _ => None,
                    }));
                }
                continue;
            };
            let offset = layer.start_offset.0;
            let in_layer = window.and_then(|(first, last)| {
                first
                    .0
                    .checked_sub(offset)
                    .ok()
                    .zip(last.0.checked_sub(offset).ok())
            });
            let (mut indexed, mut complete);
            let candidates: &mut dyn Iterator<Item = &lumit_core::sequence::Clip> = match in_layer {
                Some((first, last)) => {
                    indexed = clips.starting_in(first, last);
                    &mut indexed
                }
                None => {
                    complete = clips.iter();
                    &mut complete
                }
            };
            for clip in candidates {
                if crate::cancel::requested() {
                    return Vec::new();
                }
                let Some(first) = clip
                    .place_start
                    .checked_add(offset)
                    .ok()
                    .and_then(|at| first_frame_at_or_after(sequence_rate, CompTime(at)))
                else {
                    continue;
                };
                if first > after && first <= through {
                    starts.push(first);
                }
                if playing && first > after && first <= further {
                    let items = match clip.source {
                        lumit_core::sequence::ClipSource::Footage(item) => vec![item],
                        lumit_core::sequence::ClipSource::Comp(nested) => {
                            let items = Self::upcoming_comp(
                                doc,
                                nested,
                                lumit_core::multicam::angle_items(doc, clip),
                            );
                            #[cfg(not(target_arch = "wasm32"))]
                            if layer.switches.visible {
                                if let Some(at) = comp
                                    .frame_rate
                                    .time_of_frame(first as i64)
                                    .ok()
                                    .and_then(|at| at.0.checked_sub(offset).ok())
                                    .and_then(|at| clip.source_at(at))
                                {
                                    self.prepare_graphics(
                                        doc,
                                        nested,
                                        CompTime(at),
                                        items.is_empty(),
                                        quality,
                                        doc.anti_aliasing.samples_for(comp.width, comp.height),
                                    );
                                }
                            }
                            items
                        }
                        lumit_core::sequence::ClipSource::Solid(_)
                        | lumit_core::sequence::ClipSource::Adjustment => Vec::new(),
                    };
                    for item in items {
                        if let Some(ProjectItem::Footage(f)) = doc.item(item) {
                            coming.push(f);
                        }
                    }
                }
            }
        }
        if playing {
            if let Ok(mut probes) = self.probes.try_borrow_mut() {
                self.probe_ahead
                    .get_or_insert_with(ProbeAhead::start)
                    .turn(&mut probes, &coming);
            }
        }
        starts.sort_unstable();
        starts.dedup();
        let mut wants = Vec::new();
        for start in starts {
            let playing = self.prefetch_plan(doc, comp_id, start - 1, quality);
            let incoming = self.prefetch_plan(doc, comp_id, start, quality);
            for mut want in
                self.prefetch_jobs((doc, comp_id, quality), &incoming, start, Some(&playing))
            {
                if playing
                    .iter()
                    .flat_map(|job| std::iter::once(job).chain(crate::overlap::under(job)))
                    .any(|p| p.item == want.item && p.source == want.source)
                {
                    continue;
                }
                want.frame = want.frame.saturating_sub(1);
                wants.push(want);
            }
        }
        wants
    }

    fn upcoming_comp(doc: &Document, id: Uuid, angles: Option<Vec<Uuid>>) -> Vec<Uuid> {
        let Some(comp) = doc.comp(id) else {
            return angles.unwrap_or_default();
        };
        angles.unwrap_or_else(|| lumit_core::model::comp_footage_items(doc, comp))
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn prepare_graphics(
        &mut self,
        doc: &Arc<Document>,
        id: Uuid,
        time: CompTime,
        no_footage: bool,
        quality: Quality,
        samples: u32,
    ) {
        let Some(comp) = doc.comp(id) else { return };
        if self.pool.ram_pressure().should_trim() {
            return;
        }
        let mesh = comp.layers.iter().any(|layer| {
            layer.switches.visible
                && matches!(layer.kind, LayerKind::Mesh { .. } | LayerKind::Model { .. })
        });
        let models = if mesh && !self.gpu.vram_pressure().should_trim() {
            let format = lumit_gpu::working_format_for(doc.colour_depth.bits());
            self.parts
                .as_ref()
                .and_then(|parts| parts.fx.get(format))
                .map(|fx| super::prepare_graphics::ModelPreparation {
                    gpu: self.gpu.clone_handle(),
                    preparation: fx.mesh_preparation(),
                    scale: composite_scale(quality),
                    samples: self.gpu.sample_count(samples),
                })
        } else {
            None
        };
        if models.is_none() && !(no_footage && comp.motion_blur.enabled) {
            return;
        }
        if self.graphics_ahead.is_none() {
            self.graphics_ahead = super::prepare_graphics::GraphicsAhead::start();
        }
        if let Some(ahead) = &mut self.graphics_ahead {
            ahead.prepare(doc, id, time, models);
        }
    }
}
