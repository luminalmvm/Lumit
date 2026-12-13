use super::cache::{Cache, File, Stamp};
use lumit_cache::ByteSized;
use lumit_media::{
    probe::{probe_file, MediaProbe},
    sequence::MediaSource,
    Fingerprint, MediaError,
};
use std::{
    fs,
    io::{Read, Write},
    path::PathBuf,
    sync::{Arc, LazyLock},
    time::SystemTime,
};

#[derive(Clone)]
struct Header(Arc<MediaProbe>);

impl ByteSized for Header {
    fn byte_size(&self) -> usize {
        let info = &self.0;
        std::mem::size_of::<MediaProbe>()
            + info.container.len()
            + info.timecode.as_ref().map_or(0, String::len)
            + info.video.as_ref().map_or(0, |v| v.codec.len())
            + info
                .audio_streams()
                .map(|a| {
                    std::mem::size_of_val(a)
                        + a.codec.len()
                        + a.title.as_ref().map_or(0, String::len)
                        + a.language.as_ref().map_or(0, String::len)
                })
                .sum::<usize>()
    }
}

pub(super) fn get(src: &MediaSource, stamp: Stamp) -> Result<Arc<MediaProbe>, MediaError> {
    static HEADERS: LazyLock<Cache<Header>> = LazyLock::new(|| Cache::new(4 * 1024 * 1024));
    let header = HEADERS.get(
        src,
        stamp,
        || false,
        |file| {
            let sidecar = Sidecar::for_file(file);
            if let Some(saved) = sidecar.as_ref().and_then(Sidecar::load) {
                return Ok(Header(Arc::new(saved)));
            }
            let probe = probe_file(src)?;
            if let Some(file) = sidecar.filter(|_| src.refresh_stamp() == Some(stamp)) {
                file.store(&probe);
            }
            Ok(Header(Arc::new(probe)))
        },
    )?;
    Ok(header.0)
}

#[derive(serde::Serialize, serde::Deserialize, PartialEq)]
struct Identity {
    fingerprint: Fingerprint,
    modified: SystemTime,
    format: String,
    extension: String,
}

struct Sidecar {
    path: PathBuf,
    identity: Identity,
}

impl Sidecar {
    fn for_file(file: &File) -> Option<Self> {
        if lumit_media::sequence::is_still(&file.path) || lumit_media::ai::is_ai(&file.path) {
            return None;
        }
        let dir = super::cache_dir()?;
        let fingerprint = Fingerprint::of(&file.path).ok()?;
        let path = dir.join(format!("{}.1.header", fingerprint.cache_key()));
        Some(Self {
            path,
            identity: Identity {
                fingerprint,
                modified: file.stamp.1,
                format: lumit_media::ffmpeg_version(),
                extension: file
                    .path
                    .extension()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned(),
            },
        })
    }

    fn load(&self) -> Option<MediaProbe> {
        let file = fs::File::open(&self.path).ok()?;
        let mut bytes = Vec::new();
        file.take(1024 * 1024).read_to_end(&mut bytes).ok()?;
        let (identity, probe): (Identity, MediaProbe) = serde_json::from_slice(&bytes).ok()?;
        (identity == self.identity).then_some(probe)
    }

    fn store(self, probe: &MediaProbe) {
        let Some(dir) = self.path.parent() else {
            return;
        };
        if fs::create_dir_all(dir).is_err() {
            return;
        }
        let Ok(mut file) = tempfile::NamedTempFile::new_in(dir) else {
            return;
        };
        let Ok(bytes) = serde_json::to_vec(&(&self.identity, probe)) else {
            return;
        };
        if file.write_all(&bytes).is_ok() {
            let _ = file.persist(&self.path);
        }
    }
}
