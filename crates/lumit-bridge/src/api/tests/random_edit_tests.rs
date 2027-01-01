use super::*;
use crate::api::captions::BridgeCaptionOptions;
use crate::api::composition::{BridgeGroupDrop, BridgeMarker};
use crate::api::cut::selection::BridgeSelectionEdit as Edit;
use crate::api::cut::{BridgeCutMove, BridgeCutResult};
use crate::api::layer::{
    BridgeClipFadeShape, BridgeLayerSwitch, BridgeMatte, BridgeSpan, BridgeTransformProp,
};
use crate::api::mixer::BridgeDuck;
use crate::api::transcript::{BridgeTranscript, BridgeWord};
use lumit_core::model::{Document, LayerKind};
use std::fmt::Debug;
use std::sync::Arc;

struct Random(u64);

impl Random {
    fn below(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) % n.max(1) as u64) as usize
    }
    fn yes(&mut self) -> bool {
        self.below(2) == 0
    }
    fn mostly(&mut self) -> bool {
        self.below(4) != 0
    }
    fn frame(&mut self, a: i64, b: i64) -> i64 {
        a + self.below((b - a) as usize) as i64
    }
    fn of<T: Clone>(&mut self, all: &[T]) -> Option<T> {
        all.get(self.below(all.len())).cloned()
    }
    fn some<T: Clone>(&mut self, all: &[T], most: usize) -> Vec<T> {
        (0..=self.below(most))
            .filter_map(|_| self.of(all))
            .collect()
    }
}

type Told = Result<Option<BridgeCutResult>, String>;

fn told<T>(result: Result<T, BridgeError>) -> Told {
    result.map(|_| None).map_err(|e| format!("{e:?}"))
}

fn cut(result: Result<BridgeCutResult, BridgeError>) -> Told {
    result.map(Some).map_err(|e| format!("{e:?}"))
}

fn rational(num: i64, den: i64) -> BridgeRational {
    BridgeRational { num, den }
}

fn scalar(random: &mut Random) -> BridgeScalar {
    let mut value = || random.frame(-200, 400) as f64;
    let (one, two) = (value(), value());
    if random.yes() {
        return BridgeScalar::Static(one);
    }
    let key = |at: i64, value: f64| BridgeKeyframe {
        time: rational(at, 30),
        value,
        interp_in: BridgeSideInterp::Linear,
        interp_out: BridgeSideInterp::Linear,
    };
    let from = random.frame(0, 40);
    BridgeScalar::Keyframed(vec![key(from, one), key(from + 20, two)])
}

struct Table {
    project: ProjectReference,
    footage: FootageReference,
}

impl Table {
    fn doc(&self) -> Arc<Document> {
        let state = self.project.state().expect("state");
        let state = state.read().expect("read");
        state.store.snapshot()
    }

    fn selection(
        &self,
        random: &mut Random,
        comp: &CompositionReference,
        rows: &[LayerReference],
        clips: &[Uuid],
    ) -> Option<(String, Told)> {
        let clip = random.of(clips)?;
        let some = random.some(clips, 3);
        let linked = random.mostly();
        let kind = [
            None,
            Some("linear_wipe".to_owned()),
            Some("iris_wipe".to_owned()),
        ];
        let edit = match random.below(18) {
            0 => Edit::Label {
                clips: some,
                label: random.of(&[None, Some(3), Some(200)])?,
            },
            1 => Edit::Fade {
                clips: some,
                end_edge: random.yes(),
                frames: random.frame(-5, 90),
            },
            2 => Edit::Transition {
                clip,
                end_edge: random.yes(),
                frames: random.frame(0, 40),
                linked,
            },
            3 => Edit::TransitionAt {
                layers: random.some(rows, 2).iter().map(|l| l.layer_id).collect(),
                frame: random.frame(0, 400),
                frames: random.frame(1, 40),
                kind: random.of(&kind)?,
                linked,
            },
            4 => Edit::FadeCurve {
                clip,
                into: random.yes(),
                linked,
                outgoing: Some(BridgeClipFadeShape::Smooth),
                incoming: random.of(&[None, Some(BridgeClipFadeShape::Slow)])?,
            },
            5 | 6 => Edit::Move {
                grabbed: some[0],
                clips: some,
                new_layer: random.below(5) == 0,
                by_frames: random.frame(-120, 160),
                target: random.of(rows).filter(|_| random.yes()),
                linked,
                copy: random.below(3) == 0,
                how: BridgeCutMove {
                    overlap: random.yes(),
                    ripple: random.yes(),
                    nudge_ticks: random.of(&[0, 0, 137])?,
                    transition: random.of(&kind)?,
                },
            },
            7 | 8 => {
                let start = random.frame(-10, 300);
                Edit::Trim {
                    clip,
                    start_frame: start,
                    end_frame: start + random.frame(-2, 150),
                    ripple: random.yes(),
                    linked,
                    overlap: random.yes(),
                    transition: random.of(&kind)?,
                }
            }
            9 => Edit::Roll {
                clip,
                end_edge: random.yes(),
                to_frame: random.frame(0, 400),
                linked,
            },
            10 => Edit::Slip {
                clip,
                by_frames: random.frame(-40, 40),
                linked,
            },
            11 => Edit::Slide {
                clip,
                by_frames: random.frame(-40, 40),
                linked,
            },
            12 => Edit::Link {
                clips: some,
                linked: random.yes(),
            },
            13 => Edit::Delete {
                clips: random.some(clips, 1),
                ripple: random.yes(),
                linked,
            },
            14 => Edit::Razor {
                layers: random.some(rows, 3),
                at_frame: random.frame(-5, 400),
                linked,
            },
            15 => Edit::Group {
                clips: some,
                join: random.yes(),
            },
            16 => Edit::Speed {
                clips: some,
                percent: random.of(&[50.0, 100.0, 237.5, -100.0, 0.0, 1.0e9])?,
                keep_direction: random.yes(),
                linked,
            },
            _ => Edit::Stretch {
                clips: some,
                frames: random.frame(-3, 200),
                from_start: random.yes(),
                ripple: random.yes(),
                linked,
            },
        };
        let told = comp.edit_selection(edit, None).map(|done| done.result);
        Some(("selection".into(), cut(told)))
    }

    fn clip(
        &self,
        random: &mut Random,
        comp: &CompositionReference,
        rows: &[LayerReference],
        clips: &[Uuid],
    ) -> Option<(String, Told)> {
        let clip = random.of(clips)?;
        let some = random.some(clips, 3);
        let row = random.of(rows)?;
        let linked = random.mostly();
        let at = random.frame(-5, 400);
        let past = at + random.frame(-2, 90);
        let (name, told) = match random.below(19) {
            0 => {
                let hold = random.frame(-1, 60);
                ("freeze", cut(comp.cut_freeze(clip, at, hold, linked)))
            }
            1 => {
                let made = comp.cut_clips_to_composition(some, linked, "Folded".into());
                ("clips to composition", told(made))
            }
            2 => ("join", cut(comp.cut_join(some, linked))),
            3 => ("close gap", cut(comp.cut_close_gap(&row, at))),
            4 => {
                let rows = random.some(rows, 3);
                let done = comp.cut_remove_span(at, past, rows, random.yes());
                ("remove span", cut(done))
            }
            5 => {
                let rows = random.some(rows, 3);
                let done = comp.cut_trim_span(at, random.yes(), rows, random.yes());
                ("trim span", cut(done.map(|(done, _)| done)))
            }
            6 => {
                comp.cut_copy(some, linked).ok()?;
                let to = random.yes().then_some(row);
                match random.yes() {
                    true => ("paste", told(comp.cut_paste(at, to))),
                    false => ("ripple paste", told(comp.cut_ripple_paste(at, to))),
                }
            }
            7 => ("add take", cut(comp.cut_add_take(clip, &self.footage))),
            8 => {
                let back = random.yes();
                ("next take", cut(comp.cut_next_take(some, back)))
            }
            9 => {
                let take = random.below(3) as u32;
                ("delete take", cut(comp.cut_delete_take(clip, take)))
            }
            10 => {
                let done = comp.cut_insert_adjustment(Some(row.layer_id), at, Some(past));
                ("adjustment clip", told(done))
            }
            11 => {
                let solid = crate::api::assets::BridgeSolidDef {
                    name: "Plain".into(),
                    colour: crate::api::assets::BridgeColourRgba {
                        r: 0.2,
                        g: 0.4,
                        b: 0.6,
                        a: 1.0,
                    },
                    width: 320,
                    height: 180,
                };
                let done = comp.cut_insert_solid(solid, Some(row.layer_id), at, Some(past));
                ("solid clip", told(done))
            }
            12 => ("detach sound", cut(comp.cut_detach_audio(some))),
            13 => ("attach sound", cut(comp.cut_attach_audio(some))),
            14 => ("cut at", told(row.cut_clip_at(at))),
            15 => {
                let effect = random.of(&["blur", "glow", "motion_blur", "transform"])?;
                (
                    "clip effect",
                    told(row.add_clip_effect(clip, effect.into())),
                )
            }
            16 => {
                let insert = random.yes();
                let from = random.frame(0, 3);
                let done = comp.cut_place(
                    random.yes().then_some(row),
                    &self.footage,
                    rational(from, 1),
                    rational(from + random.frame(-1, 4), 1),
                    at,
                    insert,
                    linked,
                    None,
                );
                ("place", cut(done))
            }
            17 => {
                let audio = random.below(4) == 0;
                let done = comp.cut_edit_region(at, past, audio, true, random.yes(), random.yes());
                ("region", cut(done))
            }
            _ => ("split", told(comp.split_timeline_layers(vec![row], at))),
        };
        Some((name.into(), told))
    }

    fn delete(
        &self,
        comp: &CompositionReference,
        layer: &LayerReference,
        at: i64,
    ) -> Result<(), BridgeError> {
        let before = self.doc();
        let scene = before.comp(comp.id).ok_or(BridgeError::InvalidComp)?;
        let time = scene.frame_rate.time_of_frame(at).expect("a time");
        let followers = scene.layers.iter();
        let followers = followers.filter(|l| l.parent == Some(layer.layer_id));
        let placed = followers.map(|l| {
            let t = time.0.to_f64();
            let ops = lumit_render::build::attach::parent_ops(&before, comp.id, l.id, None, t);
            let mut kept = l.transform.clone();
            for op in ops {
                if let lumit_core::ops::Op::SetTransformProperty {
                    prop, animation, ..
                } = op
                {
                    kept.get_mut(prop).expect("a property").animation = animation;
                }
            }
            (l.id, kept)
        });
        let placed: Vec<_> = placed.collect();
        layer.delete()?;
        let after = self.doc();
        let scene = after.comp(comp.id).expect("the comp");
        for (id, kept) in placed {
            let now = scene.layers.iter().find(|l| l.id == id).expect("kept");
            assert_eq!((now.parent, &now.transform), (None, &kept));
        }
        Ok(())
    }

    fn layer(
        &self,
        random: &mut Random,
        comp: &CompositionReference,
        layers: &[LayerReference],
    ) -> Option<(String, Told)> {
        let ids: Vec<Uuid> = layers.iter().map(|l| l.layer_id).collect();
        let some = random.some(&ids, 3);
        let layer = random.of(layers);
        let at = random.frame(-5, 400);
        let (name, told) = match (random.below(22), layer.clone()) {
            (0, _) => ("add text", told(comp.add_text_layer(Some(1)))),
            (1, _) => ("add solid", told(comp.add_solid_layer(None))),
            (2, _) => ("add null", told(comp.add_null_layer(None))),
            (3, _) => ("add adjustment", told(comp.add_adjustment_layer(Some(0)))),
            (4, _) => ("add row", told(comp.add_sequence_layer(None))),
            (5, _) => {
                let whole = random.yes();
                let made = comp.precompose(some, "Inside".into(), !whole, random.yes(), None);
                ("precompose", told(made))
            }
            (6, _) => {
                let ticks = random.of(&[0, 0, 91])?;
                ("slide", told(comp.slide_layers(some, at - 60, ticks)))
            }
            (7, _) => ("stagger", told(comp.stagger_layers(some, at - 60))),
            (8, _) => {
                let mark = |random: &mut Random| BridgeMarker {
                    id: Uuid::now_v7(),
                    time: rational(random.frame(0, 300), 30),
                    label: "Here".into(),
                    duration_frames: random.of(&[None, Some(20)]).flatten(),
                    colour: None,
                    is_beat: false,
                };
                let marks = (0..random.below(4)).map(|_| mark(random)).collect();
                match (random.yes(), layer) {
                    (true, Some(layer)) => ("layer markers", told(layer.set_markers(marks))),
                    _ => ("markers", told(comp.set_markers(marks))),
                }
            }
            (9, _) => {
                let span = BridgeSpan {
                    in_point: rational(at, 30),
                    out_point: rational(at + random.frame(-2, 200), 30),
                    start_offset: rational(0, 1),
                };
                let span = random.mostly().then_some(span);
                ("work area", told(comp.set_work_area(span)))
            }
            (10, _) if random.below(4) == 0 => {
                ("trim to work area", told(comp.trim_to_work_area()))
            }
            (11, Some(layer)) => {
                self.project.note_playhead(comp.id, at.max(0));
                ("delete", told(self.delete(comp, &layer, at.max(0))))
            }
            (12, Some(layer)) => ("duplicate", told(layer.duplicate())),
            (13, Some(layer)) => {
                let to = random.below(ids.len() + 2);
                ("reorder", told(layer.reorder(to)))
            }
            (14, Some(layer)) => {
                let parent = random.of(&ids).filter(|_| random.mostly());
                ("parent", told(layer.set_parent(parent, at)))
            }
            (15, Some(layer)) => {
                let speed = random.of(&[50.0, 200.0, -100.0, 0.0])?;
                ("stretch", told(layer.stretch(speed)))
            }
            (16, Some(layer)) => {
                let hold = random.frame(0, 40);
                ("freeze layer", told(layer.freeze_at_playhead(at, hold)))
            }
            (17, Some(layer)) => {
                use BridgeLayerSwitch::*;
                let which = random.of(&[Visible, Audible, Locked, ThreeD, Fx, Collapse, Guide])?;
                let on = which != Locked && random.yes();
                ("switch", told(layer.set_switch(which, on)))
            }
            (18, Some(layer)) => {
                use BridgeTransformProp::*;
                let which = random.of(&[PositionX, PositionY, ScaleX, Rotation, Opacity])?;
                let value = scalar(random);
                ("transform", told(layer.set_transform(which, value)))
            }
            (19, Some(layer)) => {
                let effect = random.of(&["blur", "glow", "echo", "transform"])?;
                ("effect", told(layer.add_effect(effect.into())))
            }
            (20, Some(layer)) => ("retime", told(layer.toggle_retime_property())),
            (_, Some(layer)) => {
                let span = BridgeSpan {
                    in_point: rational(at, 30),
                    out_point: rational(at + random.frame(-2, 200), 30),
                    start_offset: rational(random.frame(-20, 60), 30),
                };
                ("span", told(layer.set_span(span)))
            }
            _ => return None,
        };
        Some((name.into(), told))
    }

    fn links(
        &self,
        random: &mut Random,
        comp: &CompositionReference,
        layers: &[LayerReference],
        clips: &[Uuid],
    ) -> Option<(String, Told)> {
        let layer = random.of(layers)?;
        let other = random.of(layers)?;
        let to = random.mostly().then_some(other.layer_id);
        let (name, told) = match random.below(8) {
            0 | 1 => {
                let (luma, inverted) = (random.yes(), random.yes());
                let matte = to.map(|layer| BridgeMatte {
                    layer,
                    luma,
                    inverted,
                });
                ("matte", told(layer.set_matte(matte)))
            }
            2 | 3 => {
                let duck = to.map(|to| BridgeDuck::of(&lumit_core::mixer::Duck::behind(to)));
                ("duck", told(layer.set_duck(duck)))
            }
            4 => ("parent", told(layer.set_parent(to, 0))),
            5 => ("bus", told(comp.add_bus_layer(None))),
            6 if random.below(4) == 0 => {
                ("pack sound", told(comp.precompose_sound_mix("Mix".into())))
            }
            6 => ("route", told(layer.set_audio_routes(to, Vec::new()))),
            _ => {
                let clip = random.of(clips)?;
                let at = random.frame(-5, 400);
                let onto = random.mostly().then_some(other);
                let done = layer.move_clip(clip, onto, at, random.yes());
                ("move clip", told(done))
            }
        };
        Some((name.into(), told))
    }

    fn group(&self, random: &mut Random, comp: &CompositionReference) -> Option<(String, Told)> {
        let doc = self.doc();
        let shown = doc.comp(comp.id)?;
        let layers: Vec<Uuid> = shown.layers.iter().map(|l| l.id).collect();
        let groups: Vec<Uuid> = shown.groups.iter().map(|g| g.id).collect();
        let some = random.some(&layers, 3);
        let one = random.of(&groups);
        let (name, told) = match (random.below(9), one) {
            (0 | 1, _) | (_, None) => ("group", told(comp.group_layers(some, "Set".into()))),
            (2, Some(group)) => ("ungroup", told(comp.ungroup(group))),
            (3, Some(group)) => ("copy group", told(comp.duplicate_layer_group(group))),
            (4, Some(group)) => ("delete group", told(comp.delete_layer_group(group))),
            (5, Some(group)) => {
                let by = random.frame(-60, 60);
                ("shift group", told(comp.shift_group(group, by)))
            }
            (6, Some(group)) => ("name group", told(comp.set_group_name(group, "New".into()))),
            (7, Some(group)) => {
                let on = random.yes();
                ("pass through", told(comp.set_group_pass_through(group, on)))
            }
            (_, Some(group)) => {
                use BridgeGroupDrop::*;
                let all = [layers, groups].concat();
                let moved = random.some(&all, 2);
                let drop = random.of(&[Before, Inside, After, Outside])?;
                let other = all[random.below(all.len())];
                let to = random.of(&[group, other])?;
                (
                    "move into group",
                    told(comp.move_group_entries(moved, to, drop)),
                )
            }
        };
        Some((name.into(), told))
    }

    fn captions(&self, random: &mut Random, comp: &CompositionReference) -> Option<(String, Told)> {
        let layer = random.of(&comp.caption_layers().ok()?)?;
        let cues = layer.captions().ok()??.cues.len();
        let cue = random.below(cues + 1) as u32;
        let at = random.frame(0, 200);
        let (name, told) = match random.below(8) {
            0 | 1 => {
                let text = random.of(&["", "Hello again", "One two three four", "\u{1F600}"])?;
                ("cue text", told(layer.set_cue_text(cue, text.into())))
            }
            2 => {
                let to = rational(at + random.frame(-2, 60), 30);
                (
                    "cue span",
                    told(layer.set_cue_span(cue, rational(at, 30), to)),
                )
            }
            3 => {
                let word = random.below(5) as u32;
                ("split cue", told(layer.split_cue(cue, word)))
            }
            4 => {
                let count = random.below(4) as u32;
                ("merge cues", told(layer.merge_cues(cue, count)))
            }
            5 => (
                "add cue",
                told(layer.add_cue(rational(at, 30), "More".into())),
            ),
            6 => {
                let previous = random.yes();
                ("move word", told(layer.move_caption_word(cue, previous)))
            }
            _ => ("remove cues", told(layer.remove_cues(vec![cue]))),
        };
        Some((name.into(), told))
    }

    fn bins(&self, random: &mut Random) -> Option<(String, Told)> {
        let doc = self.doc();
        let ids: Vec<Uuid> = doc.items.iter().map(|i| i.id()).collect();
        let folders = doc.items.iter().filter_map(|i| match i {
            ProjectItem::Folder(folder) => Some(folder.id),
            _ => None,
        });
        let folders: Vec<Uuid> = folders.collect();
        let into = random.of(&folders).filter(|_| random.mostly());
        let comps = doc.items.iter().filter_map(comp_id).count();
        let item = &doc.items[random.below(ids.len())];
        let item = crate::api::project_item::item_reference(self.project.id, item);
        let (name, told) = match random.below(7) {
            0 => ("new bin", told(self.project.new_folder("Bin".into(), into))),
            1 | 2 => {
                let some = random.some(&ids, 3);
                ("move items", told(self.project.move_items(some, into)))
            }
            3 => ("rename item", told(item.rename("Renamed".into()))),
            4 => ("copy item", told(item.duplicate())),
            5 if comps > 2 && random.yes() => ("delete item", told(item.delete())),
            _ => ("label item", told(item.set_label(4))),
        };
        Some((name.into(), told))
    }

    fn step(&self, random: &mut Random) -> Option<(String, Told)> {
        let doc = self.doc();
        let comps: Vec<Uuid> = doc.items.iter().filter_map(comp_id).collect();
        let count = |id: &Uuid| {
            let layers = doc.comp(*id).into_iter().flat_map(|c| &c.layers);
            layers
                .map(|l| match &l.kind {
                    LayerKind::Sequence { clips } => clips.len(),
                    _ => 0,
                })
                .sum::<usize>()
        };
        let fullest = comps.iter().copied().max_by_key(&count);
        let shown = match random.mostly() {
            true => fullest?,
            false => random.of(&comps)?,
        };
        let comp = CompositionReference::new(self.project.id, shown);
        if count(&shown) < 6 && random.yes() {
            let (from, at) = (random.frame(0, 3), random.frame(0, 300));
            let row = comp.get_layers().ok()?;
            let row = random.of(&row).filter(|_| random.yes());
            let (start, end) = (rational(from, 1), rational(from + 2, 1));
            let done = comp.cut_place(row, &self.footage, start, end, at, false, true, None);
            return Some(("place more".into(), cut(done)));
        }
        let layers = comp.get_layers().ok()?;
        let model = doc.comp(shown)?;
        let mut rows = Vec::new();
        let mut clips = Vec::new();
        for (layer, reference) in model.layers.iter().zip(&layers) {
            if let LayerKind::Sequence { clips: own } = &layer.kind {
                rows.push(reference.clone());
                clips.extend(own.iter().map(|c| c.id));
            }
        }
        match random.below(23) {
            0..=6 => self.selection(random, &comp, &rows, &clips),
            7..=11 => self.clip(random, &comp, &rows, &clips),
            12..=15 => self.layer(random, &comp, &layers),
            16 | 17 => self.group(random, &comp),
            18 => self.captions(random, &comp),
            19..=21 => self.links(random, &comp, &layers, &clips),
            _ => self.bins(random),
        }
    }

    fn read(&self, doc: &Document) {
        for id in doc.items.iter().filter_map(comp_id) {
            let comp = CompositionReference::new(self.project.id, id);
            comp.read_timeline(None, None).expect("the timeline reads");
            for layer in comp.get_layers().expect("the layers read") {
                layer.get_info().expect("a layer reads");
                layer.get_clips().expect("its clips read");
            }
        }
    }
}

fn comp_id(item: &ProjectItem) -> Option<Uuid> {
    match item {
        ProjectItem::Composition(comp) => Some(comp.id),
        _ => None,
    }
}

fn faults(doc: &Document) -> Vec<String> {
    let mut faults = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut once = |id: Uuid, what: &str| {
        if !seen.insert(id) {
            faults.push(format!("{what} {id} is there twice"));
        }
    };
    let comps = doc.items.iter().filter_map(|i| match i {
        ProjectItem::Composition(comp) => Some(comp),
        _ => None,
    });
    let comps: Vec<_> = comps.collect();
    for item in &doc.items {
        once(item.id(), "item");
    }
    for comp in &comps {
        for layer in &comp.layers {
            once(layer.id, "layer");
            if let LayerKind::Sequence { clips } = &layer.kind {
                for clip in clips.iter() {
                    once(clip.id, "clip");
                }
            }
        }
    }
    for comp in &comps {
        let has = |id: Uuid| comp.layers.iter().any(|l| l.id == id);
        let missing = comp.groups.iter().flat_map(|g| &g.members);
        for member in missing.filter(|m| !has(**m)) {
            faults.push(format!("a group holds {member}, which is gone"));
        }
        for layer in &comp.layers {
            if layer.parent.is_some_and(|p| !has(p)) {
                faults.push(format!("layer {} follows one that is gone", layer.name));
            }
            let routes = &layer.audio_routes;
            let linked = (layer.matte.iter().map(|m| m.layer))
                .chain(layer.duck.map(|d| d.behind))
                .chain(routes.output)
                .chain(routes.sends.iter().map(|s| s.bus))
                .chain(routes.sidechains.iter().map(|s| s.source));
            if linked.into_iter().any(|id| !has(id)) {
                faults.push(format!("layer {} is tied to one that is gone", layer.name));
            }
            if layer.out_point.0 <= layer.in_point.0 {
                faults.push(format!("layer {} has no length", layer.name));
            }
            if let LayerKind::Sequence { clips } = &layer.kind {
                for clip in clips.iter() {
                    if clip.place_duration <= lumit_core::time::Rational::ZERO {
                        faults.push(format!("a clip on {} has no length", layer.name));
                    }
                }
            }
        }
    }
    faults
}

fn differs(before: &Document, after: &Document) -> String {
    let (a, b) = (
        serde_json::to_string_pretty(before).expect("written"),
        serde_json::to_string_pretty(after).expect("written"),
    );
    let lines = a.lines().zip(b.lines()).enumerate();
    let odd = lines.filter(|(_, (a, b))| a != b).take(6);
    odd.map(|(n, (a, b))| format!("\n  {n}: {} | {}", a.trim(), b.trim()))
        .collect()
}

fn table() -> Table {
    let (project, comp, row, _) = cut_row(4);
    let state = project.state().expect("state");
    let footage = {
        let state = state.read().expect("read");
        let doc = state.store.snapshot();
        let found = doc.items.iter().find_map(|i| match i {
            ProjectItem::Footage(footage) => Some(footage.id),
            _ => None,
        });
        FootageReference::new(project.id, found.expect("a file"))
    };
    let word = |text: &str, from: i64, to: i64| BridgeWord {
        text: text.into(),
        start: rational(from, 1000),
        end: rational(to, 1000),
        confidence: 0.9,
        speaker: None,
        paragraph: false,
    };
    footage
        .set_transcript(BridgeTranscript {
            language: "en".into(),
            stream: 0,
            model: "test".into(),
            speakers: Vec::new(),
            words: vec![
                word("Hello", 1100, 1300),
                word("there.", 1350, 1500),
                word("How", 2000, 2200),
                word("are", 2250, 2400),
                word("you?", 2450, 2900),
            ],
        })
        .expect("transcribed");
    let text = comp.add_text_layer(None).expect("text");
    let look = text.get_text().expect("read").expect("a text layer");
    let options = BridgeCaptionOptions {
        limits: comp.caption_limits_for("en".into()).expect("limits"),
        name: "Captions".into(),
        fillers: false,
    };
    comp.create_captions(row, options, look, None)
        .expect("captions");
    Table { project, footage }
}

fn from_env(name: &str, otherwise: u64) -> u64 {
    let given = std::env::var(name).ok();
    given.and_then(|v| v.parse().ok()).unwrap_or(otherwise)
}

fn hold<T: Debug + PartialEq>(seed: u64, step: u64, edit: &str, what: &str, a: &T, b: &T) -> bool {
    let same = a == b;
    if !same {
        println_fault(&format!("seed {seed} step {step} {edit}: {what}"));
    }
    same
}

fn println_fault(text: &str) {
    use std::io::Write;
    writeln!(std::io::stderr(), "{text}").expect("written");
}

#[test]
fn random_timeline_edits_undo_redo_and_reopen_as_they_were() {
    let _clipboard = clipboard();
    let _correction = correction();
    let from = from_env("LUMIT_RANDOM_FROM", 1);
    let (seeds, steps) = (
        from_env("LUMIT_RANDOM_SEEDS", 3),
        from_env("LUMIT_RANDOM_STEPS", 150),
    );
    let trace = std::env::var_os("LUMIT_RANDOM_TRACE").is_some();
    let mut wrong = 0;
    for seed in from..from + seeds {
        let mut random = Random(seed);
        let table = table();
        let mut landed = std::collections::BTreeMap::<String, (u32, u32)>::new();
        for step in 0..steps {
            let before = table.doc();
            let Some((edit, told)) = table.step(&mut random) else {
                continue;
            };
            let after = table.doc();
            let changed = *before != *after;
            if trace {
                println_fault(&format!("{seed}/{step} {edit} {told:?} {changed}"));
            }
            let count = landed.entry(edit.clone()).or_default();
            let refused = !matches!(told, Ok(None | Some(BridgeCutResult::Done)));
            count.0 += u32::from(changed);
            count.1 += 1;
            let mut good = true;
            if refused && changed {
                let what = format!("{told:?} but it changed{}", differs(&before, &after));
                good &= hold(seed, step, &edit, &what, &true, &false);
            }
            let odd = faults(&after);
            good &= hold(
                seed,
                step,
                &edit,
                &format!("{odd:?}"),
                &odd.is_empty(),
                &true,
            );
            if changed {
                table.project.undo().expect("undone");
                let undone = table.doc();
                let what = format!("undo differs{}", differs(&before, &undone));
                good &= hold(seed, step, &edit, &what, &(*before == *undone), &true);
                table.project.redo().expect("redone");
                let redone = table.doc();
                let what = format!("redo differs{}", differs(&after, &redone));
                good &= hold(seed, step, &edit, &what, &(*after == *redone), &true);
                let text = serde_json::to_string(&*after).expect("written");
                let opened: Document = serde_json::from_str(&text).expect("opens");
                let again = serde_json::to_string(&opened).expect("written again");
                let what = format!("reopened differs{}", differs(&after, &opened));
                good &= hold(seed, step, &edit, &what, &(text == again), &true);
                table.read(&after);
            }
            if !good {
                wrong += 1;
                break;
            }
        }
        if trace {
            println_fault(&format!("{seed}: {landed:?}"));
        }
        table.project.close().expect("closed");
    }
    assert_eq!(wrong, 0, "sequences that went wrong");
}
