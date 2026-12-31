//! A clip or a selection of clips made into a composition that one clip then
//! plays.

use super::*;
use lumit_core::group::retime::GroupClocks;
use lumit_core::model::Switches;
use std::collections::HashSet;

pub(super) mod boundary;
pub mod decompose;
mod routing;
mod transfer;

#[frb(non_opaque)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BridgeFoldIssue {
    LayerLink,
    SoundRouting,
    LayerOrder,
    Group,
    SharedSource,
    OccurrenceTiming,
    PlacementEffects,
}

#[frb(non_opaque)]
pub struct BridgeCompositionEdit {
    pub composition: Option<CompositionReference>,
    pub result: BridgeCutResult,
    pub issue: Option<BridgeFoldIssue>,
    pub frame: Option<i64>,
}

/// A clip that plays the whole of composition `id`, `length` long, at `at`.
#[frb(ignore)]
fn playing(id: Uuid, length: Rational, at: Rational) -> Clip {
    Clip::new(ClipSource::Comp(id), Rational::ZERO, length, at, length)
}

/// Whether a composition-sized picture placed on this row lands exactly as it
/// does in the composition, with nothing on the row to act on it a second time.
#[frb(ignore)]
pub(super) fn plain_row(layer: &Layer, comp: &Composition) -> bool {
    (!layer.audio_only || layer.switches.audible) && unprocessed_row(layer, comp)
}

fn open_track(layer: &Layer, comp: &Composition) -> bool {
    plain_row(layer, comp)
        && !layer.switches.locked
        && !layer.switches.solo
        && !layer.switches.guide
        && layer.switches.fx
        && !lumit_core::captions::titles::is_row(layer)
        && !comp.groups.iter().any(|g| g.members.contains(&layer.id))
        && !comp
            .layers
            .iter()
            .any(|l| l.matte.as_ref().is_some_and(|m| m.layer == layer.id))
}

fn unprocessed_sound(layer: &Layer) -> bool {
    layer.audio_routes.is_master() && neutral_sound(layer)
}

fn neutral_sound(layer: &Layer) -> bool {
    layer.effects.is_empty()
        && layer.volume_db == lumit_core::anim::Property::zero()
        && layer.pan == lumit_core::anim::Property::zero()
        && layer.audio_gain_db == 0.0
        && layer.duck.is_none()
        && layer.retime.is_none()
        && layer.graph.is_empty()
}

fn unprocessed_row(layer: &Layer, comp: &Composition) -> bool {
    if layer.audio_only {
        return unprocessed_sound(layer);
    }
    let placed = crate::edits::centred_transform(
        f64::from(comp.width),
        f64::from(comp.height),
        comp.width,
        comp.height,
    );
    layer.transform == placed
        && layer.matte.is_none()
        && layer.parent.is_none()
        && neutral_picture(layer)
}

fn neutral_picture(layer: &Layer) -> bool {
    unprocessed_sound(layer)
        && layer.styles.is_empty()
        && layer.paint.is_empty()
        && layer.puppet.is_none()
        && layer.switches.visible
        && !layer.is_adjustment()
        && layer.masks.is_empty()
        && layer.blend == lumit_core::model::BlendMode::Normal
        && !layer.switches.three_d
        && layer.volume_db == lumit_core::anim::Property::zero()
        && layer.pan == lumit_core::anim::Property::zero()
        && layer.audio_gain_db == 0.0
}

impl Edit<'_> {
    /// The rows of the composition being made, one for each row holding a
    /// chosen clip, top first: a copy of that row with fresh ids, so its own
    /// effects, masks and keys still act on the clips as they did, its clips
    /// the chosen ones and its zero moved so they fall from the composition's
    /// start.
    fn folded_rows(&self, chosen: &HashSet<Uuid>, from: Rational) -> Cut<Vec<Layer>> {
        let mut inner = Vec::new();
        for row in &self.rows {
            let clips: Vec<Clip> = row
                .clips
                .iter()
                .filter(|c| chosen.contains(&c.id))
                .map(|c| {
                    let mut clip = c.clone();
                    clip.place_start = c.place_start.checked_sub(row.offset)?;
                    Ok(clip)
                })
                .collect::<Result<_, TimeError>>()?;
            let Some(layer) = self.comp.layers.iter().find(|l| l.id == row.id) else {
                continue;
            };
            let Some((start, end)) = sequence::clips_span(&clips) else {
                continue;
            };
            let zero = row.offset.checked_sub(from)?;
            let mut copy = layer.clone();
            copy.start_offset = CompTime(zero);
            copy.in_point = CompTime(zero.checked_add(start)?);
            copy.out_point = CompTime(zero.checked_add(end)?);
            copy.kind = LayerKind::Sequence {
                clips: clips.into(),
            };
            copy.switches = Switches {
                locked: false,
                ..copy.switches
            };
            inner.push(copy);
        }
        Ok(inner)
    }

    /// Move the clips named, and with `linked` the clips linked to them, into
    /// a new composition called `name`, on the same rows and in the same
    /// places, and put one clip playing it across the span they took. It goes
    /// on the first of their rows when nothing there would act on it twice and
    /// nothing else stands in its way, and on a new row at the top otherwise,
    /// so the picture is what it was. A row left with nothing on it goes.
    pub(super) fn fold(
        mut self,
        clips: &[Uuid],
        linked: bool,
        name: String,
        made: &mut Option<Uuid>,
        issue: &mut Option<BridgeFoldIssue>,
    ) -> Cut {
        let chosen: HashSet<_> = self.chosen(clips, linked)?.into_iter().collect();
        let moving: HashSet<_> = self
            .rows
            .iter()
            .filter(|row| row.clips.iter().any(|c| chosen.contains(&c.id)))
            .map(|row| row.id)
            .collect();
        let all = self.rows.iter().flat_map(|row| &row.clips);
        let picked: Vec<&Clip> = all.filter(|c| chosen.contains(&c.id)).collect();
        let (Some(from), Some(to)) = (
            picked.iter().map(|c| c.place_start).min(),
            picked.iter().map(|c| c.place_end()).max(),
        ) else {
            return Err(BridgeCutResult::Nothing.into());
        };
        let length = self.time(self.frame_up(to.checked_sub(from)?)?)?;
        let carrier = boundary::linked_carrier(&self, &chosen, &moving);
        let (id, ops, routes, has_audio) = {
            let proj = self.of.project()?;
            let state = proj.read().map_err(|_| BridgeError::ReadFailed)?;
            let doc = state.store.snapshot();
            let routes = match routing::shared(&self, &doc, &chosen) {
                Ok(routes) => routes,
                Err(why) => {
                    *issue = Some(why);
                    return Err(BridgeCutResult::Nothing.into());
                }
            };
            if let Some(why) =
                boundary::issue(&self, &doc, &chosen, &moving, from..to, true, carrier)
            {
                *issue = Some(why);
                return Err(BridgeCutResult::Nothing.into());
            }
            let mut inner = self.folded_rows(&chosen, from)?;
            let mut audio = lumit_render::headless::AudioJobsBuilder::new();
            let has_audio = inner.iter().any(|layer| {
                layer.switches.audible
                    && matches!(&layer.kind, LayerKind::Sequence { clips } if clips.iter().any(|clip| clip.audible))
                    && audio.layer_has_audio(&doc, layer)
            });
            for layer in &mut inner {
                layer.audio_routes = lumit_core::routes::AudioRoutes {
                    sidechains: std::mem::take(&mut layer.audio_routes.sidechains),
                    layout: layer.audio_routes.layout,
                    ..Default::default()
                };
                if Some(layer.id) == carrier {
                    layer.parent = None;
                    layer.matte = None;
                }
            }
            let rate = self.comp.frame_rate;
            let settings = BridgeCompSettings {
                width: self.comp.width,
                height: self.comp.height,
                fps_num: rate.num(),
                fps_den: rate.den(),
                duration: BridgeRational {
                    num: length.num(),
                    den: length.den(),
                },
                ..BridgeCompSettings::defaults()
            };
            let (id, mut ops) = ProjectReference::new_comp_ops(&doc, name, Some(settings), None)?;
            for op in &mut ops {
                if let Op::AddItem { item, .. } = op {
                    if let ProjectItem::Composition(made) = item.as_mut() {
                        let made = std::sync::Arc::make_mut(made);
                        made.layers.clone_from(&inner);
                        made.background = lumit_core::model::LinearColour([0.0; 4]);
                        made.motion_blur = self.comp.motion_blur;
                        made.lighting = self.comp.lighting;
                        made.blending = self.comp.blending;
                        lumit_render::passes::fresh_ids_keeping_parts(
                            &doc,
                            std::slice::from_mut(made),
                        )
                        .ok_or(BridgeError::InvalidComp)?;
                    }
                }
            }
            (id, ops, routes, has_audio)
        };
        self.first = ops;
        // The row it goes on: the first with a chosen picture, or sound when
        // no picture was chosen. Picture first, so sound comes along with it.
        let holds = |row: &Row| row.clips.iter().any(|c| chosen.contains(&c.id));
        let sound_only = !self.rows.iter().any(|row| !row.audio_only && holds(row));
        let first = self
            .rows
            .iter()
            .position(|row| holds(row) && row.audio_only == sound_only);
        let picked_sound = self
            .rows
            .iter()
            .position(|row| row.audio_only && holds(row));
        for row in self.rows.iter_mut().filter(|r| moving.contains(&r.id)) {
            row.clips.retain(|c| !chosen.contains(&c.id));
        }
        let end = from.checked_add(length)?;
        let available = |r: usize| {
            let row = &self.rows[r];
            if row.locked || row.clips.iter().any(|c| covers(c, from, end)) {
                return false;
            }
            if let Some(id) = carrier {
                return row.id == id;
            }
            (!row.audio_only || routes.is_master())
                && self
                    .comp
                    .layers
                    .iter()
                    .find(|l| l.id == row.id)
                    .is_some_and(|l| {
                        plain_row(l, &self.comp) && !lumit_core::captions::titles::is_row(l)
                    })
        };
        let target = first.and_then(|r| {
            if available(r) {
                return Some(r);
            }
            if sound_only {
                return None;
            }
            let at = self
                .comp
                .layers
                .iter()
                .position(|l| l.id == self.rows[r].id)?;
            self.comp.layers[..at]
                .iter()
                .rev()
                .filter(|layer| !layer.audio_only && open_track(layer, &self.comp))
                .filter_map(|layer| self.row_of(layer.id))
                .find(|&i| available(i))
        });
        let r = match target {
            Some(r) => r,
            None => {
                let (w, h) = (f64::from(self.comp.width), f64::from(self.comp.height));
                let row = self.add_row(None, sound_only, w, h);
                self.rows[row].at = first
                    .and_then(|r| {
                        self.comp
                            .layers
                            .iter()
                            .position(|l| l.id == self.rows[r].id)
                    })
                    .unwrap_or(0);
                row
            }
        };
        let keeps_time = |comp: &Composition, row: Uuid| {
            let clocks = GroupClocks::new(comp);
            let mut rows = moving.iter();
            rows.all(|id| super::clocks::share_clock(&clocks, Some(*id), row))
        };
        if !keeps_time(&self.comp, self.rows[r].id) {
            *issue = Some(BridgeFoldIssue::Group);
            return Err(BridgeCutResult::Nothing.into());
        }
        let mut clip = playing(id, length, from);
        clip.audible = sound_only;
        if has_audio || sound_only {
            let sound = if sound_only {
                r
            } else {
                picked_sound
                    .filter(|&index| {
                        let row = &self.rows[index];
                        !row.locked
                            && !row.clips.iter().any(|clip| covers(clip, from, end))
                            && self
                                .comp
                                .layers
                                .iter()
                                .find(|layer| layer.id == row.id)
                                .is_some_and(|layer| plain_row(layer, &self.comp))
                            && routes.is_master()
                    })
                    .unwrap_or_else(|| {
                        self.add_row(
                            None,
                            true,
                            f64::from(self.comp.width),
                            f64::from(self.comp.height),
                        )
                    })
            };
            if !keeps_time(&self.comp, self.rows[sound].id) {
                *issue = Some(BridgeFoldIssue::Group);
                return Err(BridgeCutResult::Nothing.into());
            }
            if let Some(layer) = self.rows[sound].fresh.as_mut() {
                layer.audio_routes = routes;
            } else if !routes.is_master() {
                self.first.push(Op::SetLayerRoutes {
                    comp: self.comp.id,
                    layer: self.rows[sound].id,
                    routes,
                });
            }
            if !sound_only {
                let link = Some(Uuid::now_v7());
                clip.link = link;
                let mut sound_clip = playing(id, length, from);
                sound_clip.link = link;
                self.rows[sound].clips.push(sound_clip);
            }
        }
        self.rows[r].clips.push(clip);
        // What is left of the rows the clips came off.
        let leaning = |id: Uuid| {
            self.comp
                .layers
                .iter()
                .any(|l| l.parent == Some(id) || l.matte.as_ref().is_some_and(|m| m.layer == id))
        };
        let empty: Vec<Uuid> = self
            .rows
            .iter()
            .filter(|row| row.clips.is_empty() && row.fresh.is_none() && !leaning(row.id))
            .filter(|row| moving.contains(&row.id))
            .map(|row| row.id)
            .collect();
        self.gone.extend(empty);
        *made = Some(id);
        self.commit()
    }

    /// Point a clip at a composition holding its footage, made here, and
    /// answer which. A clip that already plays a composition answers that
    /// one and changes nothing.
    pub(super) fn make_composition(mut self, clip: Uuid, made: &mut Option<Uuid>) -> Cut {
        let (r, c) = self.find(clip)?;
        let this = self.rows[r].clips[c].clone();
        let item = match this.source {
            ClipSource::Comp(id) => {
                *made = Some(id);
                return Ok(());
            }
            ClipSource::Footage(item) => item,
            // A colour has nothing inside it to open.
            ClipSource::Solid(_) | ClipSource::Adjustment => {
                return Err(BridgeCutResult::Nothing.into())
            }
        };
        if self.rows[r].locked {
            return Err(BridgeCutResult::Locked.into());
        }
        let (id, ops) = {
            let proj = self.of.project()?;
            let state = proj.read().map_err(|_| BridgeError::ReadFailed)?;
            let doc = state.store.snapshot();
            let Some(ProjectItem::Footage(f)) = doc.item(item) else {
                return Err(BridgeError::InvalidItem.into());
            };
            // The file's whole length and its own size. A still has no
            // length and a sound file no size, and each takes this
            // composition's. Never shorter than what the clip plays, which
            // a still held past the composition's end would be.
            let file = state.path.clone();
            drop(state);
            let source = Source::footage(file.as_deref(), f);
            let (length, width, height) = source.span_and_size(&self.comp);
            let length = length.max(self.time(self.frame_up(this.source_out)?)?);
            let rate = self.comp.frame_rate;
            let settings = BridgeCompSettings {
                width: width as u32,
                height: height as u32,
                fps_num: rate.num(),
                fps_den: rate.den(),
                duration: BridgeRational {
                    num: length.num(),
                    den: length.den(),
                },
                ..BridgeCompSettings::defaults()
            };
            let (id, mut ops) =
                ProjectReference::new_comp_ops(&doc, f.name.clone(), Some(settings), None)?;
            for op in &mut ops {
                let Op::AddItem { item: added, .. } = op else {
                    continue;
                };
                let ProjectItem::Composition(inner) = added.as_mut() else {
                    continue;
                };
                let inner = std::sync::Arc::make_mut(inner);
                let mut layer = crate::edits::base_layer(
                    f.name.clone(),
                    LayerKind::Footage { item },
                    length,
                    crate::edits::centred_transform(width, height, inner.width, inner.height),
                );
                layer.audio_only = !source.picture();
                // The composition sounds the streams the clip did.
                layer.audio_streams = this.audio_streams.clone();
                inner.layers = vec![layer];
                // Composition time is source time in there, so the work
                // area is the stretch the clip plays.
                let start = this.source_in.max(Rational::ZERO);
                if start < this.source_out {
                    inner.work_area = Some((CompTime(start), CompTime(this.source_out)));
                }
            }
            (id, ops)
        };
        self.first = ops;
        self.rows[r].clips[c].source = ClipSource::Comp(id);
        self.rows[r].clips[c].audio_streams = AudioStreams::default();
        *made = Some(id);
        self.commit()
    }
}

/// [`Edit::fold`] as one edit on `of`: the composition made, or `None` when the
/// edit was refused.
#[frb(ignore)]
pub(crate) fn fold_clips(
    of: &CompositionReference,
    clips: &[Uuid],
    linked: bool,
    name: String,
) -> Result<Option<Uuid>, BridgeError> {
    Ok(of
        .cut_fold_selection(clips.to_vec(), linked, name)?
        .composition
        .map(|c| c.id()))
}

impl CompositionReference {
    #[frb(sync)]
    pub fn cut_fold_selection(
        &self,
        clips: Vec<Uuid>,
        linked: bool,
        name: String,
    ) -> Result<BridgeCompositionEdit, BridgeError> {
        let mut made = None;
        let mut issue = None;
        let result = cut(self, |edit| {
            edit.fold(&clips, linked, name, &mut made, &mut issue)
        })?;
        let composition = made
            .filter(|_| result == BridgeCutResult::Done)
            .map(|id| CompositionReference::new(self.project_id(), id));
        Ok(BridgeCompositionEdit {
            composition,
            frame: None,
            result,
            issue,
        })
    }
}
