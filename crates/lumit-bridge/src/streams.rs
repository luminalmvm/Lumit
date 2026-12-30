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
