//! Audio streams: which of a file's streams a layer sounds, and the two edits
//! that take them apart and put them back.
//!
//! # In plain terms
//!
//! A recording can carry several sounds side by side, a screen capture with
//! the game on one stream and the microphone on another being the usual one.
//! A layer of such a file sounds the first stream until it is told otherwise.
//! **Splitting** gives every stream a row of its own, so each has its own
//! Volume, its own effects and its own mute. **Merging** is the way back: one
//! row sounding the streams mixed, and the rows that were split off gone.

use lumit_core::model::{AudioStreams, FootageItem};

use crate::api::state::LumitBridgeState;

pub(crate) struct Stream {
    pub codec: String,
    pub channels: u32,
    pub sample_rate: u32,
    pub title: Option<String>,
    pub language: Option<String>,
}

/// The audio streams of this item's file, in the file's own order. Empty for
/// a file with no sound, a file that will not probe, and a build with no
/// media feature.
pub(crate) fn of_item(state: &LumitBridgeState, footage: &FootageItem) -> Vec<Stream> {
    at(state.path.as_deref(), footage)
}

pub(crate) fn at(file: Option<&std::path::Path>, footage: &FootageItem) -> Vec<Stream> {
    #[cfg(feature = "media")]
    {
        let probed = crate::api::footage::FootageReference::source_at(file, footage)
            .and_then(|src| crate::probe::ensure_probed(&src));
        let Some(info) = probed else {
            return Vec::new();
        };
        described(&info)
    }

    #[cfg(not(feature = "media"))]
    {
        let _ = (file, footage);
        Vec::new()
    }
}

#[cfg(feature = "media")]
pub(crate) fn described(info: &lumit_media::probe::MediaProbe) -> Vec<Stream> {
    info.audio_streams()
        .map(|a| Stream {
            codec: a.codec.clone(),
            channels: u32::try_from(a.channels).unwrap_or(0),
            sample_rate: u32::try_from(a.sample_rate).unwrap_or(0),
            title: a.title.clone(),
            language: a.language.clone(),
        })
        .collect()
}

pub(crate) fn kept(chosen: &AudioStreams, count: usize) -> AudioStreams {
    let there = |place: &u32| count == 0 || (*place as usize) < count;
    let kept: Vec<u32> = chosen.places().iter().copied().filter(there).collect();
    AudioStreams::of(&kept)
}

pub(crate) fn all(count: usize) -> AudioStreams {
    AudioStreams::of(&(0..count as u32).collect::<Vec<_>>())
}

/// What a row split off for the stream at `place` is called: the row it came
/// off, and the stream's own name where the file gives it one, else its
/// number as the interface counts them. No word of ours is in it, so there is
/// nothing to translate.
pub(crate) fn split_name(base: &str, place: u32, streams: &[Stream]) -> String {
    let title = streams.get(place as usize).and_then(|s| s.title.as_deref());
    match title {
        Some(title) => format!("{base} \u{b7} {title}"),
        None => format!("{base} \u{b7} {}", place + 1),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use lumit_core::model::{Composition, Document, Layer, LayerKind, ProjectItem};
    use lumit_core::sequence::{
        edit::{self, streams::Change, EditError},
        placement, Clip,
    };
    use lumit_core::time::Rational;
    use uuid::Uuid;

    fn stream(title: Option<&str>) -> Stream {
        Stream {
            codec: "aac".into(),
            channels: 2,
            sample_rate: 48_000,
            title: title.map(str::to_string),
            language: None,
        }
    }

    fn recording() -> (Document, Uuid, Uuid) {
        let mut doc = Document::new();
        let item = Uuid::now_v7();
        let layer = crate::edits::base_layer(
            "take.mkv".into(),
            LayerKind::Footage { item },
            Rational::new(4, 1).unwrap(),
            Default::default(),
        );
        let layer_id = layer.id;
        let comp = Composition {
            graph: None,
            master_volume_db: 0.0,
            master_keys: None,
            master_automation: Default::default(),
            loudness_target: None,
            lighting: Default::default(),
            blending: Default::default(),
            sound_mix: false,
            groups: Vec::new(),
            beat_grid: None,
            id: Uuid::now_v7(),
            name: "cut".into(),
            width: 64,
            height: 64,
            frame_rate: lumit_core::time::FrameRate::FPS_25,
            duration: lumit_core::time::Duration(Rational::new(10, 1).unwrap()),
            background: lumit_core::model::LinearColour::BLACK,
            work_area: None,
            layers: vec![layer],
            markers: Vec::new(),
            motion_blur: Default::default(),
            extra: serde_json::Map::new(),
        };
        let comp_id = comp.id;
        doc.items.push(ProjectItem::Composition(comp.into()));
        (doc, comp_id, layer_id)
    }

    fn change(
        doc: &mut Document,
        id: Uuid,
        row: usize,
        streams: &[Stream],
        change: Change,
    ) -> Result<bool, EditError> {
        let original = doc.comp(id).unwrap();
        let mut comp = original.clone();
        let mut rows = edit::project(&mut comp)?;
        let clips = rows[row]
            .clips
            .iter()
            .map(|clip| clip.id)
            .collect::<Vec<_>>();
        let mut gone = Vec::new();
        let result = change.apply(&comp, &mut rows, &mut gone, &clips, |_| {
            (0..streams.len() as u32)
                .map(|p| split_name("take.mkv", p, streams))
                .collect()
        });
        if matches!(result, Err(EditError::Empty)) {
            return Ok(false);
        }
        result?;
        let plan = edit::Plan {
            comp,
            rows,
            first: vec![],
            carried: vec![],
            gone,
        };
        let Some(op) = plan.batch(original)? else {
            return Ok(false);
        };
        lumit_core::ops::apply(doc, &op).unwrap();
        Ok(true)
    }

    fn clip(layer: &Layer) -> Clip {
        let LayerKind::Sequence { clips } = &layer.kind else {
            return placement::from_layer(layer).unwrap().unwrap();
        };
        clips[0].clone()
    }

    #[test]
    fn splitting_gives_each_stream_a_row_and_merging_folds_them_back() {
        let streams = [stream(None), stream(Some("Microphone")), stream(None)];
        let (mut doc, id, first) = recording();
        let original = &mut doc.comp_mut(id).unwrap().layers[0];
        let offset = lumit_core::time::CompTime(Rational::new(1, 1).unwrap());
        original.in_point = offset;
        original.start_offset = offset;
        assert!(change(&mut doc, id, 0, &streams, Change::Split).unwrap());
        let comp = doc.comp(id).unwrap();
        let rows: Vec<_> = comp
            .layers
            .iter()
            .map(|layer| {
                assert_eq!(layer.in_point, offset);
                assert_eq!(layer.start_offset, offset);
                (
                    layer.name.as_str(),
                    layer.audio_only,
                    clip(layer).audio_streams.places().to_vec(),
                )
            })
            .collect();
        assert_eq!(
            rows,
            [
                ("take.mkv", false, vec![0]),
                ("take.mkv \u{b7} Microphone", true, vec![1]),
                ("take.mkv \u{b7} 3", true, vec![2])
            ]
        );
        assert!(!change(&mut doc, id, 1, &streams, Change::Split).unwrap());
        assert!(change(&mut doc, id, 2, &streams, Change::Merge).unwrap());
        let layers = &doc.comp(id).unwrap().layers;
        assert_eq!(layers.len(), 1);
        assert_eq!(layers[0].id, first);
        assert_eq!(clip(&layers[0]).audio_streams.places(), [0, 1, 2]);
        assert!(!change(&mut doc, id, 0, &streams, Change::Merge).unwrap());
        assert!(change(&mut doc, id, 0, &streams, Change::Split).unwrap());
        assert_eq!(doc.comp(id).unwrap().layers.len(), 3);
    }

    #[test]
    fn a_grouped_recording_keeps_its_sound_in_its_group() {
        let streams = [stream(None), stream(None), stream(None)];
        let (mut doc, id, take) = recording();
        let comp = doc.comp_mut(id).unwrap();
        let mut below = comp.layers[0].clone();
        below.id = Uuid::now_v7();
        below.kind = LayerKind::Null;
        let last = below.id;
        comp.layers.push(below);
        comp.groups.push(lumit_core::group::LayerGroup {
            id: Uuid::now_v7(),
            name: "Take".into(),
            label: 0,
            position: None,
            pass_through: true,
            retime: None,
            members: vec![take],
            effects: Vec::new(),
        });
        assert!(change(&mut doc, id, 0, &streams, Change::Split).unwrap());
        let comp = doc.comp(id).unwrap();
        let stack: Vec<_> = comp.layers.iter().map(|layer| layer.id).collect();
        assert_eq!(comp.groups[0].members, stack[..3]);
        assert_eq!((stack.len(), stack[0], stack[3]), (4, take, last));
        for (place, layer) in comp.layers[..3].iter().enumerate() {
            assert_eq!(clip(layer).audio_streams.places(), [place as u32]);
        }
    }

    #[test]
    fn a_detached_picture_is_split_through_its_sound() {
        let streams = [stream(None), stream(None), stream(None)];
        let (mut doc, id, picture) = recording();
        let comp = doc.comp_mut(id).unwrap();
        let mut sound =
            lumit_core::edits::layers::split_precomp_sound(&mut comp.layers[0], "Audio".into())
                .unwrap();
        comp.layers[0].switches.audible = false;
        sound.audio_gain_db = -6.0;
        comp.layers.push(sound);
        assert!(change(&mut doc, id, 0, &streams, Change::Split).unwrap());
        let layers = &doc.comp(id).unwrap().layers;
        assert_eq!(layers.len(), 4);
        for (index, layer) in layers[1..].iter().enumerate() {
            assert_eq!(layer.audio_gain_db, -6.0);
            assert_eq!(clip(layer).audio_streams.places(), [index as u32]);
        }
        let mic = layers[2].id;
        doc.comp_mut(id).unwrap().layers[2].switches.locked = true;
        assert!(
            matches!(change(&mut doc, id, 0, &streams, Change::Merge), Err(EditError::Locked(key)) if key == mic)
        );
        let layer = &mut doc.comp_mut(id).unwrap().layers[2];
        layer.switches.locked = false;
        layer.audio_gain_db = -9.0;
        assert!(!change(&mut doc, id, 0, &streams, Change::Merge).unwrap());
        let layers = &mut doc.comp_mut(id).unwrap().layers;
        layers[2].audio_gain_db = -6.0;
        layers[0].duck = Some(lumit_core::mixer::Duck::behind(mic));
        assert!(!change(&mut doc, id, 0, &streams, Change::Merge).unwrap());
        let layers = &mut doc.comp_mut(id).unwrap().layers;
        layers[0].duck = None;
        let saved = layers[2].kind.clone();
        if let LayerKind::Sequence { clips } = &mut layers[2].kind {
            clips[0].source_out = Rational::new(3, 1).unwrap();
        }
        assert!(!change(&mut doc, id, 0, &streams, Change::Merge).unwrap());
        doc.comp_mut(id).unwrap().layers[2].kind = saved;
        assert!(change(&mut doc, id, 0, &streams, Change::Merge).unwrap());
        let layers = &doc.comp(id).unwrap().layers;
        assert_eq!((layers[0].id, layers[0].switches.audible), (picture, false));
        assert_eq!(clip(&layers[1]).audio_streams.places(), [0, 1, 2]);
        assert_eq!(
            layers
                .iter()
                .filter(|l| matches!(&l.kind, LayerKind::Sequence { clips } if !clips.is_empty()))
                .count(),
            2
        );
    }

    #[test]
    fn a_layer_alone_merges_to_every_stream_of_its_file() {
        let (mut doc, id, _) = recording();
        assert!(!change(&mut doc, id, 0, &[stream(None)], Change::Merge).unwrap());
        assert!(!change(&mut doc, id, 0, &[stream(None)], Change::Split).unwrap());
        assert!(change(
            &mut doc,
            id,
            0,
            &[stream(None), stream(None)],
            Change::Merge
        )
        .unwrap());
        let layers = &doc.comp(id).unwrap().layers;
        assert_eq!(clip(&layers[0]).audio_streams.places(), [0, 1]);
    }

    #[test]
    fn coincident_recordings_stay_independent_even_when_moved_together() {
        let streams = [stream(None), stream(None)];
        for mode in 0..4 {
            let (mut doc, id, _) = recording();
            let comp = doc.comp_mut(id).unwrap();
            let mut independent = comp.layers[0].clone();
            independent.id = Uuid::now_v7();
            independent.audio_only = true;
            independent.audio_streams = AudioStreams::only(1);
            comp.layers.push(independent);
            if mode != 0 {
                let key = Uuid::now_v7();
                for layer in &mut comp.layers {
                    let mut part = clip(layer);
                    if mode == 2 {
                        part.group = Some(key)
                    }
                    if mode == 3 {
                        part.link = Some(key);
                        part.linked_by_user = true
                    }
                    layer.kind = LayerKind::Sequence {
                        clips: vec![part].into(),
                    };
                    layer.audio_streams = Default::default();
                }
            }
            let before = comp.layers[1].clone();
            assert!(change(&mut doc, id, 0, &streams, Change::Merge).unwrap());
            let layers = &doc.comp(id).unwrap().layers;
            assert_eq!(layers.len(), 2);
            assert_eq!(layers[1], before);
            assert!(change(&mut doc, id, 0, &streams, Change::Split).unwrap());
            assert_eq!(doc.comp(id).unwrap().layers.len(), 3);
            assert!(change(&mut doc, id, 0, &streams, Change::Merge).unwrap());
            assert_eq!(doc.comp(id).unwrap().layers[1], before);
        }
    }

    #[test]
    fn each_half_of_a_cut_recording_keeps_its_own_sounds() {
        let streams = [stream(None), stream(None)];
        let (mut doc, comp_id, first) = recording();
        let at = |n, d| lumit_core::time::CompTime(Rational::new(n, d).unwrap());
        let second = Uuid::now_v7();
        {
            let comp = doc.comp_mut(comp_id).unwrap();
            let mut half = comp.layers[0].clone();
            half.id = second;
            half.in_point = at(2, 1);
            comp.layers[0].out_point = at(2, 1);
            comp.layers.push(half);
        }
        let split = |doc: &mut Document, id: Uuid| {
            let layers = &doc.comp(comp_id).unwrap().layers;
            let row = layers.iter().position(|l| l.id == id).unwrap();
            assert!(change(doc, comp_id, row, &streams, Change::Split).unwrap());
        };
        split(&mut doc, first);
        split(&mut doc, second);
        let heard = |doc: &Document| {
            let layers = &doc.comp(comp_id).unwrap().layers;
            let mut clips: Vec<lumit_core::sequence::Clip> = layers
                .iter()
                .filter(|l| l.id != first && l.id != second)
                .filter_map(|l| match &l.kind {
                    LayerKind::Sequence { clips } => Some(clips.to_vec()),
                    _ => None,
                })
                .flatten()
                .collect();
            clips.sort_by_key(|c| c.place_start);
            clips
        };
        let split = heard(&doc);
        assert_eq!(split.len(), 2);
        assert!(split.iter().all(|c| c.link.is_some()));
        assert_ne!(split[0].link, split[1].link);

        let layers = &doc.comp(comp_id).unwrap().layers;
        let row = layers.iter().position(|l| l.id == second).unwrap();
        assert!(change(&mut doc, comp_id, row, &streams, Change::Merge).unwrap());
        assert_eq!(heard(&doc), split[..1]);
    }
}
