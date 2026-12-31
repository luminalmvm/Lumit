use super::*;
use crate::mix::jobs::{Carrier, ChildMix};
use lumit_core::anim::Property;

pub(crate) fn driven_volume_of(
    doc: &Arc<Document>,
    comp: &Composition,
    layer: &lumit_core::model::Layer,
    offset_s: f64,
    base_s: f64,
) -> Option<std::sync::Arc<crate::mix::jobs::DrivenVolume>> {
    use lumit_core::graph::{InputRef, NodeRef, OUT_VOLUME_PORT};
    let wired = layer.graph.edges.iter().any(|e| {
        matches!(
            &e.to,
            InputRef::Param { node: NodeRef::Out, port } if port == OUT_VOLUME_PORT.id
        )
    });
    wired.then(|| {
        std::sync::Arc::new(crate::mix::jobs::DrivenVolume {
            doc: Arc::clone(doc),
            comp: comp.id,
            layer: layer.id,
            graph: layer.graph.clone(),
            offset_s,
            base_s,
            jobs: std::sync::OnceLock::new(),
        })
    })
}

pub(crate) fn audio_chain_of(
    doc: &Arc<Document>,
    comp: &Composition,
    layer: &lumit_core::model::Layer,
    offset_s: f64,
    base_s: f64,
) -> Option<std::sync::Arc<crate::mix::jobs::AudioChain>> {
    if !layer.switches.fx || !crate::mix::rack_stream::sounds(&layer.effects) {
        return None;
    }
    Some(std::sync::Arc::new(crate::mix::jobs::AudioChain {
        doc: Arc::clone(doc),
        comp: comp.id,
        layer: layer.id,
        effects: layer.effects.clone(),
        graph: layer.graph.clone(),
        offset_s,
        base_s,
        clock_s: base_s,
        jobs: Default::default(),
    }))
}

pub(crate) fn bus_chain_of(
    doc: &Arc<Document>,
    comp: &Composition,
    layer: &lumit_core::model::Layer,
    offset_s: f64,
    base_s: f64,
) -> Option<std::sync::Arc<crate::mix::jobs::AudioChain>> {
    if !crate::mix::rack_stream::sounds(&layer.effects) {
        return None;
    }
    audio_chain_of(doc, comp, layer, offset_s, base_s)
}

fn master_carrier(nested: &Composition, offset_s: f64) -> Option<crate::mix::jobs::Carrier> {
    let volume = nested.master_level();
    let unity = matches!(volume.animation, lumit_core::anim::Animation::Static(db) if db == 0.0);
    (!unity).then(|| crate::mix::jobs::Carrier {
        volume,
        pan: lumit_core::anim::Property::zero(),
        offset_s,
        fade: None,
        driven: None,
        chain: None,
        retime: None,
        scope: None,
    })
}

fn clip_chain_of(
    doc: &Arc<Document>,
    comp: &Composition,
    layer: &lumit_core::model::Layer,
    clip: &lumit_core::sequence::Clip,
    start_s: f64,
    base_s: f64,
) -> Option<std::sync::Arc<crate::mix::jobs::AudioChain>> {
    if !clip.fx || !crate::mix::rack_stream::sounds(&clip.effects) {
        return None;
    }
    Some(std::sync::Arc::new(crate::mix::jobs::AudioChain {
        doc: Arc::clone(doc),
        comp: comp.id,
        layer: layer.id,
        effects: clip.effects.clone(),
        graph: layer.graph.clone(),
        offset_s: start_s,
        base_s,
        clock_s: start_s,
        jobs: Default::default(),
    }))
}

impl AudioJobsBuilder {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn from_memory() -> Self {
        Self {
            from_memory: true,
            ..Self::default()
        }
    }

    #[must_use]
    pub fn folded() -> Self {
        Self {
            fold: true,
            ..Self::default()
        }
    }

    pub(crate) fn folded_with_files(
        doc: &Arc<Document>,
        comp: &Composition,
    ) -> (
        Vec<AudioJob>,
        Option<std::collections::HashSet<SoundSource>>,
    ) {
        let mut builder = Self {
            asked: Some(Default::default()),
            ..Self::folded()
        };
        let jobs = builder.audio_jobs(doc, comp);
        (jobs, builder.asked)
    }

    pub(crate) fn heard(
        doc: &Arc<Document>,
        comp: &Composition,
        layer: Option<Uuid>,
    ) -> (
        Vec<AudioJob>,
        Option<std::collections::HashSet<SoundSource>>,
    ) {
        let mut builder = Self {
            asked: Some(Default::default()),
            heard: layer,
            end: layer,
            ..Self::folded()
        };
        let mut jobs = builder.jobs(doc, comp);
        for job in &mut jobs {
            if let Some(layer) = layer.filter(|id| job.layer != *id) {
                (job.layer, job.clip) = (layer, None);
            }
        }
        let mut rows = comp.layers.iter();
        if rows.any(|l| !l.audio_routes.sidechains.is_empty()) {
            (builder.fold, builder.end) = (false, None);
            builder.jobs(doc, comp);
        }
        (jobs, builder.asked)
    }

    pub(crate) fn on_desk(
        doc: &Arc<Document>,
        comp: &Composition,
        layer: Option<Uuid>,
    ) -> Vec<AudioJob> {
        let mut builder = Self {
            heard: layer,
            ..Self::default()
        };
        builder.jobs(doc, comp)
    }

    pub fn audio_jobs(&mut self, doc: &Arc<Document>, comp: &Composition) -> Vec<AudioJob> {
        self.heard = None;
        self.jobs(doc, comp)
    }

    pub fn layer_audio_jobs(
        &mut self,
        doc: &Arc<Document>,
        comp: &Composition,
        layer: Uuid,
    ) -> Vec<AudioJob> {
        self.heard = Some(layer);
        let mut jobs = self.jobs(doc, comp);

        jobs.retain(|job| job.layer == layer);
        jobs
    }

    fn jobs(&mut self, doc: &Arc<Document>, comp: &Composition) -> Vec<AudioJob> {
        let mut jobs = Vec::new();
        let mut visited = vec![comp.id];
        self.walk(
            doc,
            comp,
            0.0,
            (f64::NEG_INFINITY, f64::INFINITY),
            &[],
            None,
            &mut visited,
            &mut jobs,
        );
        jobs
    }

    #[allow(clippy::too_many_arguments)]
    fn walk(
        &mut self,
        doc: &Arc<Document>,
        comp: &Composition,
        base_s: f64,
        window: (f64, f64),
        carriers: &[crate::mix::jobs::Carrier],

        strip: Option<Uuid>,
        visited: &mut Vec<Uuid>,
        jobs: &mut Vec<AudioJob>,
    ) {
        if let Some(graph) = &comp.graph {
            let Some(output) = graph.output_id() else {
                return;
            };
            for node in graph.cone_of(output) {
                let Some(lumit_core::comp_graph::GraphNode::Read { id, item, .. }) =
                    graph.node(node)
                else {
                    continue;
                };
                let Some(read) = doc
                    .item(*item)
                    .and_then(|i| lumit_core::comp_graph::read_layer(*id, i, comp))
                else {
                    continue;
                };
                self.walk_layer(
                    doc, comp, &read, base_s, window, carriers, strip, visited, jobs,
                );
            }
            return;
        }

        let group_buses = super::group_retime::GroupBuses::new(comp, base_s);
        if strip.is_none() && !self.fold {
            for layer in &comp.layers {
                let (chain, span) = group_buses.for_layer(layer.id, carriers, window);
                self.walk_layer(doc, comp, layer, base_s, span, &chain, strip, visited, jobs);
            }
            return;
        }
        // Only a soloed layer that makes a sound silences the rest: soloing a
        // title to look at it leaves the music playing.
        let named = self.heard;
        let end = self.end.filter(|_| strip.is_none());
        let routes = routes::Routes::new(doc, comp, base_s, named, end, &mut |l| {
            self.layer_has_audio(doc, l)
        });
        for layer in comp.layers.iter().filter(|l| !routes.silences(l)) {
            let from = jobs.len();
            let (chain, span) = group_buses.for_layer(layer.id, carriers, window);
            self.walk_layer(doc, comp, layer, base_s, span, &chain, strip, visited, jobs);
            let own = chain.len();
            routes::strip(doc, comp, layer, base_s, own, &mut jobs[from..]);
            routes.route(layer, carriers.len(), own, strip.is_none(), from, jobs);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn walk_layer(
        &mut self,
        doc: &Arc<Document>,
        comp: &Composition,
        layer: &lumit_core::model::Layer,
        base_s: f64,
        window: (f64, f64),
        carriers: &[crate::mix::jobs::Carrier],
        strip: Option<Uuid>,
        visited: &mut Vec<Uuid>,
        jobs: &mut Vec<AudioJob>,
    ) {
        let named = self.heard == Some(layer.id);
        if !named && !layer.switches.audible {
            return;
        }
        let in_s = (layer.in_point.0.to_f64() + base_s).max(window.0);
        let out_s = (layer.out_point.0.to_f64() + base_s).min(window.1);
        if out_s <= in_s {
            return;
        }
        let offset_s = layer.start_offset.0.to_f64() + base_s;
        let retime = layer.retime.as_ref().map(|map| crate::mix::jobs::Retimed {
            map: lumit_core::sequence::placement::layer_sound_map(map, layer.start_offset.0),
            origin_s: offset_s,
            comp_start_s: base_s,
            held: None,
            pitch_follows_speed: layer.pitch_follows_speed,
        });
        let strip = strip.unwrap_or(layer.id);
        match &layer.kind {
            LayerKind::Footage { item, .. } => {
                let Some(ProjectItem::Footage(f)) = doc.item(*item) else {
                    return;
                };
                let Some(sound) = self.sound_of(*item, footage_path(f), &layer.audio_streams)
                else {
                    return;
                };
                jobs.push(AudioJob {
                    child: None,
                    item: *item,
                    layer: strip,
                    clip: None,
                    sound,
                    in_s,
                    out_s,
                    offset_s,
                    volume: layer.volume_db.clone(),
                    pan: layer.pan.clone(),
                    carriers: carriers.to_vec(),
                    fade: None,
                    driven: driven_volume_of(doc, comp, layer, offset_s, base_s),
                    chain: audio_chain_of(doc, comp, layer, offset_s, base_s),
                    clip_chain: None,
                    retime: retime.map(Arc::new),
                    scope: crate::mix::jobs::ExpressionScope::of(doc, comp.id, layer.id, base_s),
                });
            }
            LayerKind::Precomp { comp: nested_id } => {
                if lumit_core::nesting::stops(visited, nested_id) {
                    return;
                }
                let Some(nested) = doc.comp(*nested_id) else {
                    return;
                };
                let (made, retime) = copies::of_layer(
                    doc,
                    comp,
                    layer,
                    *nested_id,
                    retime,
                    offset_s,
                    (in_s, out_s),
                );
                let doc = made.as_ref().unwrap_or(doc);
                let nested = doc.comp(*nested_id).unwrap_or(nested);

                let retime = retime.map(|retime| {
                    Arc::new(crate::mix::jobs::BusRetime {
                        separate_strips: false,
                        retime,
                        zero_s: offset_s,
                        span: (in_s, out_s),
                    })
                });
                let reach = match &retime {
                    Some(bus) => {
                        let Some((lo, hi)) = crate::mix::jobs::retimed_reach(&bus.retime, bus.span)
                        else {
                            return;
                        };
                        (offset_s + lo, offset_s + hi)
                    }
                    None => (in_s, out_s),
                };
                let mut inner = carriers.to_vec();
                inner.push(crate::mix::jobs::Carrier {
                    volume: layer.volume_db.clone(),
                    pan: layer.pan.clone(),
                    offset_s,
                    fade: None,
                    driven: driven_volume_of(doc, comp, layer, offset_s, base_s),
                    chain: bus_chain_of(doc, comp, layer, offset_s, base_s),
                    retime,
                    scope: crate::mix::jobs::ExpressionScope::of(doc, comp.id, layer.id, base_s),
                });
                visited.push(nested.id);
                self.child(
                    doc, nested, offset_s, reach, inner, strip, None, visited, jobs,
                );
                visited.pop();
            }
            LayerKind::Sequence { clips } => self.sequence_jobs(
                doc, comp, base_s, layer, clips, strip, in_s, out_s, offset_s, carriers, visited,
                jobs,
            ),
            _ => {}
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn sequence_jobs(
        &mut self,
        doc: &Arc<Document>,
        comp: &Composition,
        base_s: f64,
        layer: &lumit_core::model::Layer,
        clips: &[lumit_core::sequence::Clip],
        strip: Uuid,
        in_s: f64,
        out_s: f64,
        offset_s: f64,
        carriers: &[crate::mix::jobs::Carrier],
        visited: &mut Vec<Uuid>,
        jobs: &mut Vec<AudioJob>,
    ) {
        let clips: Vec<&lumit_core::sequence::Clip> = clips.iter().filter(|c| c.audible).collect();

        let mut order: Vec<usize> = (0..clips.len()).collect();
        order.sort_by(|a, b| {
            clips[*a]
                .place_start
                .partial_cmp(&clips[*b].place_start)
                .unwrap_or(std::cmp::Ordering::Equal)
        });

        let spans: Vec<(f64, f64)> = clips
            .iter()
            .map(|c| {
                (
                    offset_s + c.place_start.to_f64(),
                    offset_s + c.place_end().to_f64(),
                )
            })
            .collect();
        let mut latest = f64::NEG_INFINITY;
        let reach: Vec<f64> = order
            .iter()
            .map(|&i| {
                latest = latest.max(spans[i].1);
                latest
            })
            .collect();

        let driven = driven_volume_of(doc, comp, layer, offset_s, base_s);
        let chain = audio_chain_of(doc, comp, layer, offset_s, base_s);

        for (at, &i) in order.iter().enumerate() {
            let clip = &clips[i];
            // A retimed clip's sound follows its map, as its picture does:
            // a footage clip's file is read through it, and a comp clip's mix.
            let retime = clip.retime.as_ref().map(|map| crate::mix::jobs::Retimed {
                map: map.clone(),
                origin_s: offset_s + clip.place_start.to_f64(),
                comp_start_s: base_s,
                held: clip
                    .trim_window()
                    .map(|(from, to)| (from.to_f64(), to.to_f64())),
                pitch_follows_speed: layer.pitch_follows_speed,
            });

            let file = match clip.source {
                lumit_core::sequence::ClipSource::Footage(item) => {
                    let Some(ProjectItem::Footage(f)) = doc.item(item) else {
                        continue;
                    };
                    let Some(sound) = self.sound_of(item, footage_path(f), &clip.audio_streams)
                    else {
                        continue;
                    };
                    Some((item, sound))
                }
                lumit_core::sequence::ClipSource::Comp(_) => None,
                lumit_core::sequence::ClipSource::Solid(_)
                | lumit_core::sequence::ClipSource::Adjustment => continue,
            };
            let (start_s, end_s) = spans[i];
            let (clip_in, clip_out) = (start_s.max(in_s), end_s.min(out_s));
            if clip_out <= clip_in {
                continue;
            }

            let span = (end_s - start_s).max(0.0);

            let overlap = |head: bool| -> f64 {
                let mut joined: Option<usize> = None;
                let mut see = |m: usize| {
                    let (o_start, o_end) = spans[m];
                    let joins = if head {
                        o_start < start_s && o_end > start_s && o_end < end_s
                    } else {
                        o_end > end_s && o_start < end_s && o_start > start_s
                    };
                    if joins && joined.is_none_or(|j| m < j) {
                        joined = Some(m);
                    }
                };
                if head {
                    for k in (0..at).rev() {
                        if reach[k] <= start_s {
                            break;
                        }
                        see(order[k]);
                    }
                } else {
                    for &m in &order[at + 1..] {
                        if spans[m].0 >= end_s {
                            break;
                        }
                        see(m);
                    }
                }
                joined.map_or(0.0, |m| {
                    let by = if head {
                        spans[m].1 - start_s
                    } else {
                        end_s - spans[m].0
                    };
                    by.clamp(0.0, span)
                })
            };

            let stored = |seconds: lumit_core::time::Rational| seconds.to_f64().max(0.0).min(span);
            let head_overlap = overlap(true);
            let tail_overlap = overlap(false);
            let fade = crate::mix::jobs::ClipFade {
                start_s,
                head_s: if head_overlap > 0.0 {
                    head_overlap
                } else {
                    stored(clip.fade_in.seconds)
                },
                head_shape: clip.fade_in.shape,
                end_s,
                tail_s: if tail_overlap > 0.0 {
                    tail_overlap
                } else {
                    stored(clip.fade_out.seconds)
                },
                tail_shape: clip.fade_out.shape,
                gain: clip.gain_db.clone(),
            };
            // Kept for a gain with no ramp on it too. `volume_bake` reads
            // a fade that does nothing as the constant it is, and
            // `jobs_signature` hashes the whole of it, so neither needed a
            // line changing for the gain.
            let fade = (fade.is_active() || clip.gain_level() != 0.0).then_some(fade);

            let Some((item, sound)) = file else {
                let lumit_core::sequence::ClipSource::Comp(nested_id) = clip.source else {
                    continue;
                };
                let (made, retime, nested_s) = copies::of_clip(
                    doc,
                    comp,
                    layer,
                    clip,
                    nested_id,
                    retime,
                    start_s,
                    (clip_in, clip_out),
                );
                let doc = made.as_ref().unwrap_or(doc);
                let Some(nested) = lumit_core::multicam::nested_for(doc, clip)
                    .filter(|_| !lumit_core::nesting::stops(visited, &nested_id))
                else {
                    continue;
                };
                let nested = nested.as_ref();

                let retime = retime.map(|retime| {
                    Arc::new(crate::mix::jobs::BusRetime {
                        separate_strips: false,
                        retime,
                        zero_s: nested_s,
                        span: (clip_in, clip_out),
                    })
                });
                let reach = match &retime {
                    Some(bus) => {
                        let Some((lo, hi)) = crate::mix::jobs::retimed_reach(&bus.retime, bus.span)
                        else {
                            continue;
                        };
                        (nested_s + lo, nested_s + hi)
                    }
                    None => (clip_in, clip_out),
                };
                let rack = clip_chain_of(doc, comp, layer, clip, start_s, base_s);
                let mut inner = carriers.to_vec();
                inner.push(crate::mix::jobs::Carrier {
                    volume: layer.volume_db.clone(),
                    pan: layer.pan.clone(),
                    offset_s,
                    fade,
                    driven: driven_volume_of(doc, comp, layer, offset_s, base_s),
                    chain: bus_chain_of(doc, comp, layer, offset_s, base_s),

                    retime: if rack.is_none() { retime.clone() } else { None },
                    scope: crate::mix::jobs::ExpressionScope::of(doc, comp.id, layer.id, base_s),
                });

                if let Some(rack) = rack {
                    inner.push(crate::mix::jobs::Carrier {
                        volume: lumit_core::anim::Property::zero(),
                        pan: lumit_core::anim::Property::zero(),
                        offset_s: start_s,
                        fade: None,
                        driven: None,
                        chain: Some(rack),
                        retime,
                        scope: None,
                    });
                }
                visited.push(nested.id);
                self.child(
                    doc,
                    nested,
                    nested_s,
                    reach,
                    inner,
                    strip,
                    Some(clip.id),
                    visited,
                    jobs,
                );
                visited.pop();
                continue;
            };

            jobs.push(AudioJob {
                child: None,
                item,
                layer: strip,

                clip: Some(clip.id),
                sound,
                in_s: clip_in,
                out_s: clip_out,

                offset_s: start_s - clip.source_in.to_f64(),
                volume: layer.volume_db.clone(),
                pan: layer.pan.clone(),
                carriers: carriers.to_vec(),
                fade,

                driven: driven.clone(),

                chain: chain.clone(),
                clip_chain: clip_chain_of(doc, comp, layer, clip, start_s, base_s),
                retime: retime.map(Arc::new),
                scope: crate::mix::jobs::ExpressionScope::of(doc, comp.id, layer.id, base_s),
            });
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn child(
        &mut self,
        doc: &Arc<Document>,
        nested: &Composition,
        offset_s: f64,
        window: (f64, f64),
        mut carriers: Vec<Carrier>,
        strip: Uuid,
        clip: Option<Uuid>,
        visited: &mut Vec<Uuid>,
        jobs: &mut Vec<AudioJob>,
    ) {
        if self.fold || !needs_desk(nested) {
            carriers.extend(master_carrier(nested, offset_s));
            self.walk(
                doc,
                nested,
                offset_s,
                window,
                &carriers,
                Some(strip),
                visited,
                jobs,
            );
            return;
        }
        let in_s = window.0.max(offset_s);
        let out_s = window.1.min(offset_s + nested.duration.0.to_f64());
        if out_s <= in_s {
            return;
        }
        let mut inner = Vec::new();
        self.walk(
            doc,
            nested,
            0.0,
            (0.0, nested.duration.0.to_f64()),
            &[],
            None,
            visited,
            &mut inner,
        );
        if inner.is_empty() {
            return;
        }
        let child = Arc::new(ChildMix {
            doc: Arc::clone(doc),
            id: nested.id,
            variant: (!doc.comp(nested.id).is_some_and(|c| std::ptr::eq(c, nested)))
                .then(|| Arc::new(nested.clone())),
            jobs: inner,
        });
        for source in &child.jobs {
            jobs.push(AudioJob {
                child: Some(Arc::clone(&child)),
                item: source.item,
                layer: strip,
                clip,
                sound: source.sound.clone(),
                in_s,
                out_s,
                offset_s,
                volume: Property::zero(),
                pan: Property::zero(),
                carriers: carriers.clone(),
                fade: None,
                driven: None,
                chain: None,
                clip_chain: None,
                retime: None,
                scope: None,
            });
        }
    }

    fn sound_of(
        &mut self,
        item: Uuid,
        path: PathBuf,
        chosen: &lumit_core::model::AudioStreams,
    ) -> Option<SoundSource> {
        let count = self.item_audio_streams(item, &path);
        let there: Vec<u32> = chosen
            .places()
            .iter()
            .copied()
            .filter(|place| *place < count)
            .collect();
        (!there.is_empty()).then(|| SoundSource::streams_of(path, &there))
    }
}

fn needs_desk(comp: &Composition) -> bool {
    comp.master_keys.is_some()
        || comp.loudness_target.is_some()
        || comp.layers.iter().any(|l| {
            !l.audio_routes.is_master()
                || l.is_bus()
                || l.duck.is_some()
                || l.audio_gain_db != 0.0
                || l.switches.solo
                || (l.switches.fx && crate::mix::rack_stream::sounds(&l.effects))
        })
}
