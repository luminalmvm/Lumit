use super::*;
use crate::api::template::media_library::{self, Unpacked};
use lumit_core::edits::layers::{has_default_track_name, let_go, track_names};
use lumit_core::group::{order::GroupOrder, retime::active};
use lumit_core::model::Document;
use lumit_core::sequence::transfer::{placement::Placement, Clock};
use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

#[frb(non_opaque)]
pub enum BridgeUnpack {
    Project {
        composition: Uuid,
        frame: i64,
        track: Option<Uuid>,
    },
    Library {
        path: String,
        frame: i64,
        track: Option<Uuid>,
    },
    Clip {
        clip: Uuid,
    },
    Layer {
        layer: Uuid,
    },
}

struct Landing {
    index: usize,
    replaced: Vec<(usize, Uuid)>,
    clock: Clock,
    window: Option<(Rational, Rational)>,
    placement: Option<Placement>,
    picture: bool,
    audio: bool,
}

fn local(doc: &Document, source: Uuid) -> Result<Unpacked, BridgeError> {
    let mut body = doc.comp(source).ok_or(BridgeError::InvalidComp)?.clone();
    if sequence::ownership::is_artwork(&body) {
        return Err(BridgeError::InvalidComp);
    }
    lumit_render::passes::fresh_ids_keeping_parts(doc, std::slice::from_mut(&mut body))
        .ok_or(BridgeError::InvalidComp)?;
    Ok(Unpacked {
        body,
        ops: vec![],
        files: vec![],
    })
}

fn reusable(layer: &Layer, target: &Composition) -> bool {
    open_track(layer, target)
        && layer.grade_versions.is_none()
        && !layer.switches.collapse
        && layer.graph_inputs.is_none()
        && layer.automation == Default::default()
}

fn merged(
    dest: &Layer,
    incoming: &Layer,
    remove: Option<Uuid>,
) -> Result<Option<Vec<Clip>>, BridgeError> {
    let mut clips: Vec<_> = match &dest.kind {
        LayerKind::Sequence { clips } => clips
            .iter()
            .filter(|c| Some(c.id) != remove)
            .cloned()
            .collect(),
        _ => vec![],
    };
    let mut add = match &incoming.kind {
        LayerKind::Sequence { clips } => clips.to_vec(),
        _ => {
            match sequence::placement::from_layer(incoming).map_err(|_| BridgeError::InvalidTime)? {
                Some(clip) => vec![clip],
                None => return Ok(None),
            }
        }
    };
    let shift = incoming
        .start_offset
        .delta(dest.start_offset)
        .map_err(|_| BridgeError::InvalidTime)?
        .0;
    for clip in &mut add {
        clip.place_start = clip
            .place_start
            .checked_add(shift)
            .map_err(|_| BridgeError::InvalidTime)?;
        if clips
            .iter()
            .any(|existing| covers(existing, clip.place_start, clip.place_end()))
        {
            return Ok(None);
        }
        if !incoming.switches.audible {
            clip.audible = false;
        }
    }
    clips.extend(add);
    clips.sort_by_key(|c| c.place_start);
    Ok(Some(clips))
}

impl Landing {
    fn at(target: &Composition, frame: i64, track: Option<Uuid>) -> Result<Self, BridgeError> {
        let start = target
            .frame_rate
            .time_of_frame(frame.max(0))
            .map_err(|_| BridgeError::InvalidTime)?;
        let index = match track {
            Some(id) => target
                .layers
                .iter()
                .position(|l| l.id == id)
                .ok_or(BridgeError::StaleEdit)?,
            None => Self::first_track(target, false),
        };
        Ok(Self {
            index,
            replaced: vec![],
            clock: Clock::translation(Rational::ZERO, start.0),
            window: None,
            placement: None,
            picture: true,
            audio: true,
        })
    }

    fn first_track(target: &Composition, sound: bool) -> usize {
        let mut rows = target.layers.iter();
        if sound {
            rows.position(|l| l.audio_only)
                .unwrap_or(target.layers.len())
        } else {
            rows.rposition(|l| !l.audio_only).unwrap_or(0)
        }
    }

    fn start_track(&self, target: &Composition, sound: bool) -> usize {
        self.replaced
            .iter()
            .map(|(i, _)| *i)
            .chain(std::iter::once(self.index))
            .find(|&i| target.layers.get(i).is_some_and(|l| l.audio_only == sound))
            .unwrap_or_else(|| Self::first_track(target, sound))
    }

    fn place(
        &self,
        target: &Composition,
        layers: Vec<Layer>,
        grouped: bool,
        ops: &mut Vec<Op>,
        mut placed_row: impl FnMut(&Layer, Uuid, Option<usize>) -> Result<(), BridgeError>,
    ) -> Result<(), BridgeError> {
        let mut placements = Vec::new();
        let mut replaced = self.replaced.clone();
        let mut extra = vec![];
        let linked = grouped
            || layers.iter().any(|l| {
                l.parent.is_some()
                    || l.matte.is_some()
                    || l.duck.is_some()
                    || !l.audio_routes.sidechains.is_empty()
            });
        for sound in [false, true] {
            let at = self.start_track(target, sound);
            let mut slot = at;
            let mut next = Some(at);
            let mut rows: Vec<_> = layers
                .iter()
                .enumerate()
                .filter(|(_, l)| l.audio_only == sound)
                .collect();
            if !sound {
                rows.reverse();
            }
            let mut names = None;
            for (order, layer) in rows {
                let mut placed = false;
                if !linked
                    && reusable(layer, target)
                    && layer.markers.is_empty()
                    && layer.extra.is_empty()
                {
                    let mut candidate = next;
                    while let Some(i) = candidate.filter(|i| *i < target.layers.len()) {
                        candidate = if sound { Some(i + 1) } else { i.checked_sub(1) };
                        let dest = &target.layers[i];
                        if dest.audio_only != sound
                            || !reusable(dest, target)
                            || dest.switches.motion_blur != layer.switches.motion_blur
                            || dest.pitch_follows_speed != layer.pitch_follows_speed
                            || dest.audio_routes != layer.audio_routes
                        {
                            continue;
                        }
                        let remove = replaced
                            .iter()
                            .find(|(index, _)| *index == i)
                            .map(|(_, id)| *id);
                        if !matches!(dest.kind, LayerKind::Sequence { .. }) && remove.is_none() {
                            continue;
                        }
                        if let Some(clips) = merged(dest, layer, remove)? {
                            placements.extend(
                                sequence::edit::row_ops(target, dest, clips, dest.start_offset)
                                    .map_err(|_| BridgeError::InvalidLayer)?,
                            );
                            placed_row(layer, dest.id, None)?;
                            replaced.retain(|(index, _)| *index != i);
                            slot = if sound { i + 1 } else { i };
                            next = candidate;
                            placed = true;
                            break;
                        }
                    }
                }
                if !placed {
                    let mut fresh = Box::new(layer.clone());
                    if has_default_track_name(layer) {
                        let available = names.get_or_insert_with(|| {
                            track_names(
                                target
                                    .layers
                                    .iter()
                                    .chain(layers.iter().filter(|l| !has_default_track_name(l)))
                                    .map(|l| l.name.as_str()),
                                sound,
                            )
                        });
                        fresh.name = available.next().ok_or(BridgeError::InvalidLayer)?;
                    }
                    extra.push((if linked { self.index } else { slot }, order, fresh));
                    next = if sound {
                        Some(slot)
                    } else {
                        slot.checked_sub(1)
                    };
                }
            }
        }
        extra.sort_by_key(|(slot, order, _)| (*slot, *order));
        for (index, _, layer) in &extra {
            placed_row(layer, layer.id, Some(*index))?;
        }
        for (index, _, layer) in extra.into_iter().rev() {
            ops.push(Op::AddLayer {
                comp: target.id,
                index,
                layer,
            });
        }
        ops.extend(placements);
        let mut gone = BTreeSet::new();
        for (i, id) in replaced {
            let layer = &target.layers[i];
            if let LayerKind::Sequence { clips } = &layer.kind {
                if clips.len() > 1 {
                    let stay = clips.iter().filter(|c| c.id != id).cloned().collect();
                    ops.extend(
                        sequence::edit::row_ops(target, layer, stay, layer.start_offset)
                            .map_err(|_| BridgeError::InvalidLayer)?,
                    );
                    continue;
                }
            }
            gone.insert(layer.id);
        }
        ops.extend(let_go(target, &gone));
        ops.extend(gone.into_iter().map(|layer| Op::RemoveLayer {
            comp: target.id,
            layer,
        }));
        Ok(())
    }

    fn insert(
        self,
        target: &Composition,
        body: Composition,
        ops: &mut Vec<Op>,
        placed_row: impl FnMut(&Layer, Uuid, Option<usize>) -> Result<(), BridgeError>,
    ) -> Result<(), BridgeError> {
        if target.graph.is_some()
            || body.graph.is_some()
            || body.is_multicam()
            || body.layers.iter().any(|l| l.switches.solo)
            || (self.window.is_some() && body.groups.iter().any(active))
            || (self.audio && (body.master_volume_db != 0. || body.master_keys.is_some()))
        {
            return Err(BridgeError::InvalidLayer);
        }
        let mut kept = HashSet::new();
        let mut layers = vec![];
        for mut layer in body.layers.iter().cloned() {
            if (layer.audio_only && !self.audio) || (!layer.audio_only && !self.picture) {
                continue;
            }
            if !self.audio {
                layer.switches.audible = false;
            }
            if let Some((start, end)) = self.window {
                if !trim(&mut layer, start, end).ok_or(BridgeError::InvalidTime)? {
                    continue;
                }
            }
            let mut out = self.clock.layer(layer).ok_or(BridgeError::InvalidTime)?;
            if let Some(placement) = self.placement {
                if out.parent.is_none() && !out.audio_only {
                    placement
                        .apply(&mut out.transform)
                        .ok_or(BridgeError::InvalidLayer)?;
                }
            }
            kept.insert(out.id);
            layers.push(out);
        }
        if kept.is_empty()
            || layers.iter().any(|l| {
                l.parent
                    .into_iter()
                    .chain(l.matte.iter().map(|m| m.layer))
                    .chain(l.audio_routes.sidechains.iter().map(|s| s.source))
                    .chain(l.duck.iter().map(|d| d.behind))
                    .any(|id| !kept.contains(&id))
            })
        {
            return Err(BridgeError::InvalidLayer);
        }
        self.place(target, layers, !body.groups.is_empty(), ops, placed_row)?;
        let groups =
            GroupOrder::innermost_first(&body, &kept).map_err(|_| BridgeError::InvalidLayer)?;
        for (index, group) in (target.groups.len()..).zip(groups) {
            let group = self.clock.group(group).ok_or(BridgeError::InvalidTime)?;
            ops.push(Op::GroupLayers {
                comp: target.id,
                index,
                group: Box::new(group),
            });
        }
        Ok(())
    }
}

fn trim(layer: &mut Layer, start: Rational, end: Rational) -> Option<bool> {
    let mut lo = start.max(layer.in_point.0);
    let mut hi = end.min(layer.out_point.0);
    if hi <= lo {
        return Some(false);
    }
    if let LayerKind::Sequence { clips } = &mut layer.kind {
        let offset = layer.start_offset.0;
        let left = lo.checked_sub(offset).ok()?;
        let right = hi.checked_sub(offset).ok()?;
        let mut take = vec![];
        for clip in clips.iter() {
            if clip.place_end() <= left || clip.place_start >= right {
                continue;
            }
            let mut c = clip.clone();
            if c.place_start < left {
                c = c.trim_start(left)?;
            }
            if c.place_end() > right {
                c = c.trim_end(right)?;
            }
            take.push(c);
        }
        let Some((a, b)) = sequence::clips_span(&take) else {
            return Some(false);
        };
        lo = offset.checked_add(a).ok()?;
        hi = offset.checked_add(b).ok()?;
        *clips = take.into();
    }
    layer.in_point = CompTime(lo);
    layer.out_point = CompTime(hi);
    Some(true)
}

fn plain(clip: &Clip) -> bool {
    transfer::transparent_placement(clip)
        && clip.edges.iter().all(Option::is_none)
        && clip.fade_in.seconds.is_zero()
        && clip.fade_out.seconds.is_zero()
        && clip.masks.is_empty()
        && clip.puppet.is_none()
        && clip.effects.is_empty()
}

impl CompositionReference {
    fn unpack_source(
        &self,
        doc: &Document,
        action: BridgeUnpack,
    ) -> Result<Option<(Landing, Unpacked)>, BridgeError> {
        let target = doc.comp(self.id()).ok_or(BridgeError::InvalidComp)?;
        let pair = match action {
            BridgeUnpack::Library { path, frame, track } => (
                Landing::at(target, frame, track)?,
                media_library::unpack(doc, path.as_ref())?,
            ),
            BridgeUnpack::Project {
                composition,
                frame,
                track,
            } => {
                if doc.would_nest_itself(self.id(), composition) {
                    return Ok(None);
                }
                (Landing::at(target, frame, track)?, local(doc, composition)?)
            }
            _ => return Err(BridgeError::InvalidItem),
        };
        Ok(Some(pair))
    }

    pub fn unpack_composition(&self, action: BridgeUnpack) -> Result<BridgeCutResult, BridgeError> {
        let doc = self.document()?;
        let target = doc.comp(self.id()).ok_or(BridgeError::InvalidComp)?;
        let (landing, mut source) = match action {
            BridgeUnpack::Project { .. } | BridgeUnpack::Library { .. } => {
                let Some(pair) = self.unpack_source(&doc, action)? else {
                    return Ok(BridgeCutResult::NestingLoop);
                };
                pair
            }
            BridgeUnpack::Clip { .. } | BridgeUnpack::Layer { .. } => {
                let edit =
                    Edit::from_comp(self, target.clone()).map_err(|_| BridgeError::InvalidLayer)?;
                let focus = match action {
                    BridgeUnpack::Clip { clip } => edit
                        .rows
                        .iter()
                        .flat_map(|r| &r.clips)
                        .find(|c| c.id == clip),
                    BridgeUnpack::Layer { layer } => edit
                        .rows
                        .iter()
                        .find(|r| r.id == layer && r.clips.len() == 1)
                        .and_then(|r| r.clips.first()),
                    _ => None,
                }
                .ok_or(BridgeError::StaleEdit)?;
                let ClipSource::Comp(id) = focus.source else {
                    return Err(BridgeError::InvalidComp);
                };
                let source = local(&doc, id)?;
                let clock = Clock::of(focus).ok_or(BridgeError::InvalidLayer)?;
                let mut landing = Landing {
                    clock: clock.inverse().ok_or(BridgeError::InvalidTime)?,
                    window: Some((focus.source_in, focus.source_out)),
                    index: 0,
                    replaced: vec![],
                    placement: None,
                    picture: false,
                    audio: false,
                };
                let mut ids = HashSet::new();
                let mut rows = HashSet::new();
                for row in &edit.rows {
                    let Some(wrapper) = row.clips.iter().find(|c| c.shares_placement(focus)) else {
                        continue;
                    };
                    let (i, layer) = target
                        .layers
                        .iter()
                        .enumerate()
                        .find(|(_, layer)| layer.id == row.id)
                        .ok_or(BridgeError::StaleEdit)?;
                    if row.locked {
                        return Ok(BridgeCutResult::Locked);
                    }
                    if !plain(wrapper)
                        || !Clock::of(wrapper).is_some_and(|c| clock.same_mapping(c))
                        || wrapper.place_start != focus.place_start
                        || wrapper.place_end() != focus.place_end()
                        || layer.switches.solo
                        || target.groups.iter().any(|g| g.members.contains(&layer.id))
                    {
                        return Err(BridgeError::InvalidLayer);
                    }
                    if !landing.picture {
                        landing.index = i;
                    }
                    if row.audio_only {
                        if !unprocessed_sound(layer) || !wrapper.audible || !row.audible {
                            return Err(BridgeError::InvalidLayer);
                        }
                    } else {
                        if landing.picture || !neutral_picture(layer) {
                            return Err(BridgeError::InvalidLayer);
                        }
                        landing.placement =
                            Some(Placement::of(layer, wrapper).ok_or(BridgeError::InvalidLayer)?);
                        landing.picture = true;
                    }
                    landing.audio |= wrapper.audible && row.audible;
                    ids.insert(wrapper.id);
                    rows.insert(layer.id);
                    landing.replaced.push((i, wrapper.id));
                }
                if boundary::issue(
                    &edit,
                    &doc,
                    &ids,
                    &rows,
                    focus.place_start..focus.place_end(),
                    false,
                    None,
                )
                .is_some()
                {
                    return Err(BridgeError::InvalidLayer);
                }
                (landing, source)
            }
        };
        landing.insert(target, source.body, &mut source.ops, |_, _, _| Ok(()))?;
        self.commit_unpack(&doc, source.ops, source.files)
    }

    fn commit_unpack(
        &self,
        doc: &Arc<Document>,
        ops: Vec<Op>,
        files: Vec<std::path::PathBuf>,
    ) -> Result<BridgeCutResult, BridgeError> {
        let op = crate::freed::over(self.project_id(), doc, Op::Batch { ops })?;
        let handle = self.project()?;
        let current = handle
            .write()
            .map_err(|_| BridgeError::WriteFailed)?
            .store
            .commit_if_current(doc, op)
            .map_err(BridgeError::OpError)?;
        if !current {
            return Ok(BridgeCutResult::Stale);
        }
        for file in files {
            crate::probe::request(file);
        }
        Ok(BridgeCutResult::Done)
    }
}

#[frb(non_opaque)]
pub struct BridgeUnpackSpan {
    pub start_frame: i64,
    pub end_frame: i64,
    pub label: String,
}

#[frb(non_opaque)]
pub struct BridgeUnpackRow {
    pub layer: Uuid,
    pub insert_at: Option<usize>,
    pub audio_only: bool,
    pub clips: Vec<BridgeUnpackSpan>,
}

struct PlannedDrop {
    frame: i64,
    track: Option<Uuid>,
    ops: Vec<Op>,
}

#[frb(opaque)]
pub struct UnpackDrag {
    dest: CompositionReference,
    doc: Arc<Document>,
    source: Unpacked,
    names: HashMap<Uuid, String>,
    plan: Option<PlannedDrop>,
}

fn item_label(item: &ProjectItem) -> String {
    if let ProjectItem::Composition(c) = item {
        if let Some((_, text)) = lumit_core::captions::titles::source(c) {
            return text.text.replace('\n', " ");
        }
    }
    item.name().to_owned()
}

impl CompositionReference {
    pub fn prepare_unpack(&self, action: BridgeUnpack) -> Result<Option<UnpackDrag>, BridgeError> {
        let doc = self.document()?;
        let Some((_, source)) = self.unpack_source(&doc, action)? else {
            return Ok(None);
        };
        let mut names = HashMap::new();
        for op in &source.ops {
            if let Op::AddItem { item, .. } = op {
                names.insert(item.id(), item_label(item));
            }
        }
        for layer in &source.body.layers {
            if let LayerKind::Sequence { clips } = &layer.kind {
                for clip in clips.iter() {
                    let id = clip.source.id();
                    if let Some(item) = doc.item(id) {
                        names.entry(id).or_insert_with(|| item_label(item));
                    }
                }
            }
        }
        Ok(Some(UnpackDrag {
            dest: self.clone(),
            doc,
            source,
            names,
            plan: None,
        }))
    }
}

impl UnpackDrag {
    pub fn landings(
        &mut self,
        frame: i64,
        track: Option<Uuid>,
    ) -> Result<Vec<BridgeUnpackRow>, BridgeError> {
        self.plan = None;
        let target = self
            .doc
            .comp(self.dest.id())
            .ok_or(BridgeError::InvalidComp)?;
        let mut rows = Vec::new();
        let mut ops = Vec::new();
        let landing = Landing::at(target, frame, track)?;
        let rate = target.frame_rate;
        landing.insert(
            target,
            self.source.body.clone(),
            &mut ops,
            |layer, id, insert_at| {
                let at = |time| {
                    layer
                        .start_offset
                        .0
                        .checked_add(time)
                        .map(|t| rate.frame_at(CompTime(t)))
                        .map_err(|_| BridgeError::InvalidTime)
                };
                let mut spans = Vec::new();
                if let LayerKind::Sequence { clips } = &layer.kind {
                    for clip in clips.iter() {
                        spans.push(BridgeUnpackSpan {
                            start_frame: at(clip.place_start)?,
                            end_frame: at(clip.place_end())?,
                            label: self
                                .names
                                .get(&clip.source.id())
                                .filter(|s| !s.is_empty())
                                .unwrap_or(&layer.name)
                                .clone(),
                        });
                    }
                } else {
                    spans.push(BridgeUnpackSpan {
                        start_frame: rate.frame_at(layer.in_point),
                        end_frame: rate.frame_at(layer.out_point),
                        label: layer.name.clone(),
                    });
                }
                rows.push(BridgeUnpackRow {
                    layer: id,
                    insert_at,
                    audio_only: layer.audio_only,
                    clips: spans,
                });
                Ok(())
            },
        )?;
        self.plan = Some(PlannedDrop { frame, track, ops });
        Ok(rows)
    }

    pub fn place_at(
        &mut self,
        frame: i64,
        track: Option<Uuid>,
    ) -> Result<BridgeCutResult, BridgeError> {
        if !self
            .plan
            .as_ref()
            .is_some_and(|p| p.frame == frame && p.track == track)
        {
            self.landings(frame, track)?;
        }
        let plan = self.plan.take().ok_or(BridgeError::StaleEdit)?;
        let mut ops = std::mem::take(&mut self.source.ops);
        ops.extend(plan.ops);
        self.dest
            .commit_unpack(&self.doc, ops, std::mem::take(&mut self.source.files))
    }
}
