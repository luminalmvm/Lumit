use lumit_audio::stream::{self, checks};
use lumit_media::audio::{SoundReader, SoundSource};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};

pub const DIRECTORY: &str = "wave-source-peaks-v1";
pub const RATE: u32 = 48_000;

#[must_use]
pub fn base(sound: &SoundSource) -> Option<PathBuf> {
    Some(
        lumit_project::media_index_dir()?
            .join(DIRECTORY)
            .join(source_key(sound)?),
    )
}

pub(crate) fn source(sound: &SoundSource) -> Arc<stream::Source> {
    let source = stream::pool().source(sound, RATE);
    source.use_sample_index(|| Some(base(sound)?.with_extension(checks::EXTENSION)));
    source
}

fn source_key(sound: &SoundSource) -> Option<String> {
    static KEYS: OnceLock<Mutex<VecDeque<(SoundSource, String)>>> = OnceLock::new();
    let keys = KEYS.get_or_init(Mutex::default);
    if let Some((_, key)) = keys.lock().ok()?.iter().find(|(s, _)| s == sound) {
        return Some(key.clone());
    }
    let fp = lumit_media::Fingerprint::of(&sound.path).ok()?;
    let modified = std::fs::metadata(&sound.path)
        .ok()?
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_nanos();
    if &SoundSource::streams_of(&sound.path, sound.streams()) != sound {
        return None;
    }
    let streams = sound
        .streams()
        .iter()
        .map(u32::to_string)
        .collect::<Vec<_>>()
        .join("-");
    let timing = SoundReader::TIMING_VERSION;
    let key = format!("{timing}-{}-{modified}-{RATE}-{streams}", fp.cache_key());
    let mut keys = keys.lock().ok()?;
    keys.push_back((sound.clone(), key.clone()));
    if keys.len() > 32 {
        keys.pop_front();
    }
    Some(key)
}
