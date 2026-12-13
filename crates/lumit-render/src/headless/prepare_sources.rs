use super::*;

impl HeadlessRenderer {
    pub fn prefetch_wants(
        &mut self,
        doc: &Document,
        comp_id: Uuid,
        frame: u64,
        quality: Quality,
    ) -> Vec<PrefetchWant> {
        let jobs = self.prefetch_plan(doc, comp_id, frame, quality);
        self.prefetch_jobs(&jobs, None)
    }

    fn prefetch_plan(
        &self,
        doc: &Document,
        comp_id: Uuid,
        frame: u64,
        quality: Quality,
    ) -> Vec<crate::decode::CompJob> {
        let Some(comp) = doc.comp(comp_id) else {
            return Vec::new();
        };
        let fps = comp.frame_rate.fps().max(1.0);
        let t = frame as f64 / fps;
        plan_comp_frame(
            doc,
            comp,
            t,
            quality,
            &ProbeView {
                doc,
                probes: &self.probes,
            },
        )
    }

    fn prefetch_jobs(
        &mut self,
        jobs: &[crate::decode::CompJob],
        previous: Option<&[crate::decode::CompJob]>,
    ) -> Vec<PrefetchWant> {
        #[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
        let resident = crate::vulkan_sources::eligible_jobs(jobs);
        let mut wants = Vec::new();
        #[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
        let missing = {
            let mut visits = std::collections::HashMap::<Uuid, usize>::new();
            let prepare = !self.gpu.vram_pressure().should_trim();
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
                    if prepare {
                        let before = previous
                            .and_then(|before| {
                                before
                                    .iter()
                                    .filter(|p| p.layer == job.layer && p.source == job.source)
                                    .nth(*visit)
                            })
                            .map(|p| p.source_frame);
                        head = !moving(job) || !sources.prepare_ahead(job, *visit, false, before);
                        tail = under.is_some_and(|under| {
                            !moving(under) || !sources.prepare_ahead(under, *visit, true, None)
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
            let _ = previous;
            jobs.iter()
                .flat_map(|job| std::iter::once(job).chain(crate::overlap::under(job)))
        };
        for job in missing {
            if job.slate {
                continue;
            }
            let mut want = |frame: usize| {
                wants.push(PrefetchWant {
                    item: job.item,
                    source: job.source.clone(),
                    frame,
                    target_width: job.target_width,
                });
            };
            want(job.source_frame);
            if let Some((ceil, _)) = job.blend {
                want(ceil);
            }
            for &(_, neighbour) in &job.temporal {
                want(neighbour);
            }
        }
        wants
    }

    pub fn cut_wants(
        &mut self,
        doc: &Document,
        comp_id: Uuid,
        after: u64,
        through: u64,
        quality: Quality,
    ) -> Vec<PrefetchWant> {
        let Some(comp) = doc.comp(comp_id) else {
            return Vec::new();
        };
        let fps = comp.frame_rate.fps().max(1.0);
        let further = through as f64 + fps.round();
        let mut starts: Vec<u64> = Vec::new();
        let mut coming: Vec<&FootageItem> = Vec::new();
        for layer in comp.layers.iter().filter(|l| !l.audio_only) {
            let LayerKind::Sequence { clips } = &layer.kind else {
                continue;
            };
            let offset = layer.start_offset.0.to_f64();
            for clip in clips {
                let first = ((clip.place_start.to_f64() + offset) * fps - 1e-6).ceil();
                if first > after as f64 && first <= through as f64 {
                    starts.push(first as u64);
                }
                if first > after as f64 && first <= further {
                    let items = match clip.source {
                        lumit_core::sequence::ClipSource::Footage(item) => vec![item],
                        lumit_core::sequence::ClipSource::Comp(nested) => {
                            #[cfg(not(target_arch = "wasm32"))]
                            if let Some(nested) = doc.comp(nested) {
                                self.warm_nested_models(doc, nested);
                            }
                            lumit_core::multicam::angle_items(doc, clip).unwrap_or_else(|| {
                                doc.comp(nested).map_or_else(Vec::new, |c| {
                                    lumit_core::model::comp_footage_items(doc, c)
                                })
                            })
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
        if let Ok(mut probes) = self.probes.try_borrow_mut() {
            self.probe_ahead
                .get_or_insert_with(ProbeAhead::start)
                .turn(&mut probes, &coming);
        }
        starts.sort_unstable();
        starts.dedup();
        let mut wants = Vec::new();
        for start in starts {
            let playing = self.prefetch_plan(doc, comp_id, start - 1, quality);
            let incoming = self.prefetch_plan(doc, comp_id, start, quality);
            for mut want in self.prefetch_jobs(&incoming, Some(&playing)) {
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

    #[cfg(not(target_arch = "wasm32"))]
    fn warm_nested_models(&self, doc: &Document, comp: &Composition) {
        if !comp.layers.iter().any(|layer| {
            layer.switches.visible
                && matches!(layer.kind, LayerKind::Mesh { .. } | LayerKind::Model { .. })
        }) {
            return;
        }
        let Some(parts) = &self.parts else { return };
        let format = lumit_gpu::working_format_for(doc.colour_depth.bits());
        if self.gpu.working() != format {
            return;
        }
        if let Some(fx) = parts.fx.get(&format) {
            parts.compositor.warm_models(
                &self.gpu,
                fx,
                doc.anti_aliasing.samples_for(comp.width, comp.height),
            );
        }
    }
}
