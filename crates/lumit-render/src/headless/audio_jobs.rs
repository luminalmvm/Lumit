use super::*;

/// The layer's *Duck under* wire, if its graph lands one on the Layer out's
/// Volume socket (the Out Volume port) — everything the bake needs to
/// ask the chain later, or `None` for the overwhelmingly ordinary layer.
///
/// `offset_s` is where the layer's own time 0 sits on the mixed timeline and
/// `base_s` where its comp's does, both already in the walk's hand.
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

/// The layer's **audio insert chain**, or `None` where nothing switched on in
/// its stack sounds — which is most layers, and is what keeps a mix with no
/// plugin in it exactly the mix it was.
///
/// The layer's **fx switch** is read here (docs/09 §6): until the Audio
/// timeline it silenced a layer's picture effects and left its audio plugins
/// processing, so a project saved with the switch off on a layer carrying an
/// audio plugin plays and exports without that plugin from this version on.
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

/// A nested comp's own **master fader**, riding down with the Volume of the
/// layer or clip that plays it. A master is a stage only for the comp being
/// mixed. One comp deep it is just another gain on what that comp
/// contributes, which is exactly what a carrier is. `None` at unity.
///
/// It goes last, so it sits inside the bus: the rack hears the comp at the
/// level its own master fader sets, and the parent's insert comes after it.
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

/// The **clip's own** rack, or `None` where nothing in the clip's stack sounds
/// or the clip has bypassed it (docs/impl/audio-timeline.md §4).
///
/// `offset_s` is the clip's own start on the mixed timeline, not the layer's:
/// a parameter keyed on a clip's effect is keyed from the clip's start, as the
/// clip's Retime is, and rides with the clip when it is slid.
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

    /// A builder whose jobs carry the comp's own routing and solo, as a
    /// nested comp's do: buses as carriers, sends as copies, a solo as
    /// silence. For the Audio level tap, which sums jobs without a desk.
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

    /// The comp's audio jobs (empty for a silent comp) — the same list export,
    /// beat detection and playback all mix from, so they cannot disagree about
    /// what the comp sounds like.
    pub fn audio_jobs(&mut self, doc: &Arc<Document>, comp: &Composition) -> Vec<AudioJob> {
        self.heard = None;
        self.jobs(doc, comp)
    }

    /// **One layer's audio jobs, whatever the switches say.** The layer named
    /// here is mixed even when its own audible switch is off and even when a
    /// solo somewhere else in the comp silences it.
    ///
    /// This is the Beats panel's *Source* picker (docs/09 §5): choosing a layer
    /// by name is asking to hear that layer, and a source picked by name that
    /// answered "no audio" because another row was soloed is the bug this
    /// exists for. The comp's own mix ([`Self::audio_jobs`]) still
    /// respects every switch — it is what the comp sounds like.
    ///
    /// The bypass is for the named row alone: inside a Precomp the ordinary
    /// rules stand, so a Precomp picked by name carries exactly what it carries
    /// when it plays.
    pub fn layer_audio_jobs(
        &mut self,
        doc: &Arc<Document>,
        comp: &Composition,
        layer: Uuid,
    ) -> Vec<AudioJob> {
        self.heard = Some(layer);
        let mut jobs = self.jobs(doc, comp);
        // The walk still builds whatever else is audible; the strip is the row
        // the sound is filed under, so this is "that row and nothing else".
        jobs.retain(|job| job.layer == layer);
        jobs
    }

    pub(super) fn jobs(&mut self, doc: &Arc<Document>, comp: &Composition) -> Vec<AudioJob> {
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
    pub(super) fn walk(
        &mut self,
        doc: &Arc<Document>,
        comp: &Composition,
        base_s: f64,
        window: (f64, f64),
        carriers: &[crate::mix::jobs::Carrier],
        // The mixer strip everything found down this branch belongs to — the
        // outermost layer of the comp being mixed (`None` at the top, where
        // each layer is its own strip). See `AudioJob::layer`.
        strip: Option<Uuid>,
        visited: &mut Vec<Uuid>,
        jobs: &mut Vec<AudioJob>,
    ) {
        // **A node graph sounds through its Read boxes** (docs/impl/
        // node-graph-comp.md §5.10). It has no layers, so the walk below would
        // find nothing; what it has is the Reads the Output's cone reaches,
        // each mixed as the layer it behaves like, at unity. A Read outside
        // the cone draws nothing, so it is silent too. The graph's own master
        // volume rides down from the Precomp arm, as any comp's does.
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
        let group_buses = group_retime::GroupBuses::new(comp, base_s);
        // At the comp being mixed, routing and solo are the desk's.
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
        let routes = routes::Routes::new(doc, comp, base_s, named, &mut |l| {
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

    /// One row's contribution to the mix: the switches, the span, and then
    /// whichever of the two sounding kinds it is.
    ///
    /// Its own function because a node graph has no layers and a Read box is
    /// the layer it behaves like ([`Self::walk`]), so the two roads meet here
    /// rather than each spelling the gate out.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn walk_layer(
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
        // A layer asked for by name is heard whatever its own switches say
        // (`layer_audio_jobs`). Ids are unique to a document, so this can only
        // ever match the row that was named.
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
            map: map.clone(),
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
                if visited.contains(nested_id) {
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
                // Retimed, the comp is heard over the stretch of its own time
                // the map reaches, and the sum read through the map.
                let retime = retime.map(|retime| {
                    Arc::new(crate::mix::jobs::BusRetime {
                        retime,
                        separate_strips: false,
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
                    // The layer's own rack is the **bus**: the mixer sums what
                    // arrives through this carrier and the rack hears the sum,
                    // ahead of the Volume and Pan beside it here.
                    chain: audio_chain_of(doc, comp, layer, offset_s, base_s),
                    retime,
                    scope: crate::mix::jobs::ExpressionScope::of(doc, comp.id, layer.id, base_s),
                });
                inner.extend(master_carrier(nested, offset_s));
                visited.push(*nested_id);
                self.walk(
                    doc,
                    nested,
                    offset_s,
                    reach,
                    &inner,
                    Some(strip),
                    visited,
                    jobs,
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

    /// The audio of one **Sequence layer**'s clips.
    ///
    /// A clip is a placed, trimmed span of a footage item — exactly the shape
    /// `place_on_timeline` already mixes — so each sounding clip becomes a job
    /// of its own, and the layer's Volume and Pan ride on all of them as the
    /// row's own controls.
    ///
    /// **A join is a crossfade.** Where two clips overlap on the row, the
    /// outgoing one gets a tail ramp exactly as long as the overlap and the
    /// incoming one a head ramp to match - two opposed envelopes rather than
    /// one shared object, because a fade belongs to the clip it is on: slide
    /// one and its ramp goes with it. Where a clip overlaps nothing at an end
    /// it is heard for the seconds it stores there, clamped to its own span,
    /// so a lone fade in or out is the clip's own. A butt cut with no stored
    /// fade gets no ramp at all, which is what a hard cut on the beat is for.
    /// Either way the curve is the clip's stored shape
    /// (docs/impl/audio-timeline.md §3).
    ///
    /// **A clip whose source is a composition** sounds as that comp's own
    /// mix over the clip's span, carried the way a Precomp layer carries one:
    /// the row's Volume, Pan and rack ride on the sum, and the clip's ramps
    /// and level ride beside them, worked out as any clip's are.
    ///
    /// A **retimed** clip is heard through its map, a comp clip's whole mix
    /// included.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn sequence_jobs(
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
        // A clip whose sound was detached onto a clip of its own is left out
        // whole, so it neither sounds nor ramps a neighbour it overlaps.
        let clips: Vec<&lumit_core::sequence::Clip> = clips.iter().filter(|c| c.audible).collect();
        // The row read left to right, so the jobs come out in the order the
        // clips are heard. Clips are stored in no required order.
        let mut order: Vec<usize> = (0..clips.len()).collect();
        order.sort_by(|a, b| {
            clips[*a]
                .place_start
                .partial_cmp(&clips[*b].place_start)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        // Where each clip starts and ends on the comp timeline, worked out
        // once for the row, and the latest end among the clips up to each
        // place in the order: a walk back from a clip stops where nothing
        // earlier reaches it.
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
        // The row's own duck and its own rack are the same for every clip on
        // it, so they are made once and each job holds the one.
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
            // The file a footage clip sounds from. A clip whose source is a
            // composition has none, and its comp is walked further down.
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
                lumit_core::sequence::ClipSource::Solid(_) => continue,
            };
            let (start_s, end_s) = spans[i];
            let (clip_in, clip_out) = (start_s.max(in_s), end_s.min(out_s));
            if clip_out <= clip_in {
                continue;
            }
            // The overlap at each end is the ramp there, never longer than the
            // clip itself. A join is where a neighbour's own end lies inside
            // this clip and its other end outside, which is the shape of a
            // crossfade; a clip dropped wholly inside another joins it at
            // neither end and both keep the seconds they store, rather than
            // the long one being ramped down across everything the short one
            // covers.
            let span = (end_s - start_s).max(0.0);
            // The row is in order of start, so the neighbours that can join a
            // clip are the few either side of it: a head join starts earlier
            // and a tail join starts inside the clip. Each walk stops where
            // nothing further on can reach, which is a step or two on a row
            // that is cut and not stacked. Where more than one neighbour joins
            // at an end the first of them as the clips are stored is the one
            // read, which is the one a scan of the whole row finds.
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
            // A stored fade is heard for its own seconds where the clip
            // overlaps nothing at that end; where it does overlap, the overlap
            // is the length and the stored seconds are not read. Either way
            // the clip's own stored shape is the curve.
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
                    .filter(|_| !visited.contains(&nested_id))
                else {
                    continue;
                };
                let nested = nested.as_ref();
                // Retimed, the comp is heard over the stretch of its own time
                // the map reaches, and the sum read through the map.
                let retime = retime.map(|retime| {
                    Arc::new(crate::mix::jobs::BusRetime {
                        retime,
                        separate_strips: false,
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
                let stacked = clip.fx && !clip.effects.is_empty();
                let mut inner = carriers.to_vec();
                inner.push(crate::mix::jobs::Carrier {
                    volume: layer.volume_db.clone(),
                    pan: layer.pan.clone(),
                    offset_s,
                    fade,
                    driven: driven.clone(),
                    // The row's rack as a bus over the comp's sum, as a
                    // Precomp layer's is.
                    chain: audio_chain_of(doc, comp, layer, offset_s, base_s),
                    // The retime is the clip's, so it goes on the innermost
                    // carrier and is heard ahead of both racks.
                    retime: if stacked { None } else { retime.clone() },
                    scope: crate::mix::jobs::ExpressionScope::of(doc, comp.id, layer.id, base_s),
                });
                // The clip's own rack is a bus inside the row's, so it
                // hears the comp first, as a footage clip's rack hears its
                // file ahead of the row's.
                if stacked {
                    inner.push(crate::mix::jobs::Carrier {
                        volume: lumit_core::anim::Property::zero(),
                        pan: lumit_core::anim::Property::zero(),
                        offset_s: start_s,
                        fade: None,
                        driven: None,
                        chain: clip_chain_of(doc, comp, layer, clip, start_s, base_s),
                        retime,
                        scope: None,
                    });
                }
                inner.extend(master_carrier(nested, nested_s));
                visited.push(nested_id);
                self.walk(
                    doc,
                    nested,
                    nested_s,
                    reach,
                    &inner,
                    Some(strip),
                    visited,
                    jobs,
                );
                visited.pop();
                continue;
            };

            jobs.push(AudioJob {
                item,
                layer: strip,
                // Which clip this is, so a filtered reading of the mix can ask
                // for one clip of one row (docs/impl/audio-nodes.md §2).
                clip: Some(clip.id),
                sound,
                in_s: clip_in,
                out_s: clip_out,
                // Where the clip's source sample 0 sits on the comp timeline:
                // the clip's own start, less how far it is trimmed in.
                offset_s: start_s - clip.source_in.to_f64(),
                volume: layer.volume_db.clone(),
                pan: layer.pan.clone(),
                carriers: carriers.to_vec(),
                fade,
                // The row's own duck, riding every clip exactly as the row's
                // Volume does — the layer's clock, not the clip's.
                driven: driven.clone(),
                // And the row's own rack, on each clip. See `AudioChain`: a
                // chain per clip is not a chain on the row's mixed output, so a
                // tail does not cross a join.
                chain: chain.clone(),
                clip_chain: clip_chain_of(doc, comp, layer, clip, start_s, base_s),
                retime: retime.map(Arc::new),
                scope: crate::mix::jobs::ExpressionScope::of(doc, comp.id, layer.id, base_s),
            });
        }
    }

    /// **Whether this layer could make a sound** — the question the timeline
    /// asks to decide whether to draw a mute switch on the row.
    ///
    /// The same two kinds [`Self::walk`] mixes, answered the same way, so the
    /// switch appears exactly where pressing it changes what the comp sounds
    /// like: a footage layer whose file carries an audio stream, or a **Precomp
    /// layer over a comp that holds one at any depth**. A Precomp is the case
    /// this exists for — `walk` has always scaled a nested comp's audio by the
    /// carrier layer's Volume and silenced it on that layer's mute, so the
    /// switch worked the whole time and simply was not being drawn.
    ///
    /// Deliberately blind to the audible and solo switches. Those say what a
    /// layer is *doing*; a switch that vanished the moment it was pressed could
    /// never be pressed back.
    ///
    /// Answered through the same per-item probe cache, so asking about every
    /// row of a comp probes each file once.
    pub fn layer_has_audio(
        &mut self,
        doc: &Arc<Document>,
        layer: &lumit_core::model::Layer,
    ) -> bool {
        let owner = doc.items.iter().find_map(|item| match item {
            ProjectItem::Composition(c) if c.layers.iter().any(|l| l.id == layer.id) => Some(c),
            _ => None,
        });
        layer.is_bus() || self.could_sound(doc, owner.map(|c| &**c), layer, &mut Vec::new())
    }

    fn could_sound(
        &mut self,
        doc: &Arc<Document>,
        owner: Option<&Composition>,
        layer: &lumit_core::model::Layer,
        visited: &mut Vec<Uuid>,
    ) -> bool {
        use lumit_core::sequence::ClipSource;
        use lumit_core::template::placed;
        let first = layer.in_point.0.to_f64();
        let local = |at: f64| lumit_core::time::layer_time(at, layer.start_offset.0);
        let start = layer.start_offset.0.to_f64();
        let file = |own: &mut Self, item: Uuid| match doc.item(item) {
            Some(ProjectItem::Footage(f)) => own.item_has_audio(item, &footage_path(f)),
            _ => false,
        };
        match &layer.kind {
            LayerKind::Footage { item, .. } => file(self, *item),
            LayerKind::Precomp { comp } => {
                // A copy of a template sounds as its own values make it.
                let made =
                    owner.and_then(|o| placed::for_layer(doc, o, layer, local(first), first, None));
                self.comp_has_audio(made.as_ref().unwrap_or(doc), *comp, visited)
            }
            LayerKind::Sequence { clips } => clips.iter().any(|clip| match clip.source {
                ClipSource::Footage(item) => file(self, item),
                ClipSource::Comp(comp) => {
                    let at = clip.place_start.to_f64();
                    let made =
                        owner.and_then(|o| placed::for_clip(doc, o, layer, clip, at, at + start));
                    self.comp_has_audio(made.as_ref().unwrap_or(doc), comp, visited)
                }
                ClipSource::Solid(_) => false,
            }),
            // Every other kind is silent, and a switch that did nothing would
            // be worse than no switch at all.
            _ => false,
        }
    }

    fn comp_has_audio(&mut self, doc: &Arc<Document>, id: Uuid, visited: &mut Vec<Uuid>) -> bool {
        // The same cycle guard the mixing walk carries: a comp that
        // (transitively) contains itself stops here.
        if visited.contains(&id) {
            return false;
        }
        let Some(nested) = doc.comp(id) else {
            return false;
        };
        visited.push(id);
        let mut layers = nested.layers.iter();
        // A node graph has no layers, so what could sound is its Read
        // boxes (docs/impl/node-graph-comp.md §5.10) - every one of
        // them, not only the Output's cone, because rewiring the graph
        // must not make the row's switch appear and vanish.
        let mut boxes = nested.graph.iter().flat_map(|graph| &graph.nodes);
        let has = layers.any(|l| self.could_sound(doc, Some(nested), l, visited))
            || boxes.any(|node| {
                let lumit_core::comp_graph::GraphNode::Read { id, item, .. } = node else {
                    return false;
                };
                let item = doc.item(*item);
                let read = item.and_then(|i| lumit_core::comp_graph::read_layer(*id, i, nested));
                read.is_some_and(|l| self.could_sound(doc, Some(nested), &l, visited))
            });
        visited.pop();
        has
    }

    /// What a layer or clip of footage `item` at `path` sounds, given the
    /// streams it has chosen: the file and the chosen streams it actually
    /// has. `None` when it has none of them, which is a silent file, or a
    /// choice of streams that are not there.
    pub(super) fn sound_of(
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

    pub(super) fn item_has_audio(&mut self, item: Uuid, path: &Path) -> bool {
        self.item_audio_streams(item, path) > 0
    }

    /// How many audio streams footage `item` at `path` carries, cached so each
    /// file is probed for audio at most once across a session.
    ///
    /// The memo is [`AUDIO_STREAMS`] — **per process, not per builder**: a builder
    /// is made afresh wherever the question is asked (the timeline asking each
    /// row for its mute switch, the audio engine preparing a plan, the Audio
    /// level driver reading the comp's mix on every frame it draws), and a
    /// probe is an FFmpeg open. Per builder, "once a session" was a sentence
    /// this comment made rather than a thing that happened.
    pub fn item_audio_streams(&mut self, item: Uuid, path: &Path) -> u32 {
        let now = SoundSource::file(path);
        if let Some(asked) = self.asked.as_mut().filter(|asked| !asked.contains(&now)) {
            asked.insert(now.clone());
        }
        let mut last = 0;
        if let Ok(memo) = AUDIO_STREAMS.lock() {
            if let Some((at, count)) = memo.get(&item).filter(|(at, _)| at.path == path) {
                if *at == now {
                    return *count;
                }
                last = *count;
            }
        }
        // A missing file isn't remembered, so a relinked clip is heard.
        if !lumit_media::is_file(path) {
            self.asked = None;
            return last;
        }
        // The lock is not held across the probe: FFI, and as slow as opening a
        // file (14-ENGINEERING-RULES §5). Two threads racing one new item probe
        // it twice and agree.
        let count = lumit_media::probe::probe(path)
            .map(|p| p.audio_streams().count() as u32)
            .unwrap_or(0);
        if let Ok(mut memo) = AUDIO_STREAMS.lock() {
            memo.insert(item, (now, count));
        }
        count
    }
}
