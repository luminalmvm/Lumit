//! Making a proxy: transcoding one footage file into its low-resolution
//! stand-in (docs/06-RENDER-PIPELINE.md §5.7).
//!
//! # In plain terms
//!
//! A proxy is a small copy of a clip that the Viewer decodes while you work
//! (see [`crate::source::effective_media`] for how it is chosen). *Making* one
//! is the dullest job in the application: open the original, read every frame,
//! write each one out half as wide, close the file. It runs on its own thread
//! and reports progress the same way an export does, because to the person
//! waiting it is the same kind of wait.
//!
//! It writes through the same encoder every export writes through
//! ([`lumit_media::encode::Encoder`]), so a proxy is made by the code path that
//! is already exercised on every delivery rather than by a second, quieter one.
//! What it deliberately does **not** reuse is the compositor: a proxy stands in
//! for a *file*, not for a composition, so nothing here builds a draw list,
//! touches the GPU or needs a document.
//!
//! Sound is not copied. The audio path reads the item's original reference and
//! always did (`AudioJobsBuilder`), so a proxy carrying a re-encoded copy of the
//! sound would be a second, worse answer to a question nobody asked.

use lumit_media::decode::DecodedFrame;
use lumit_media::encode::{ColourTags, Encoder, Metadata, VideoCodec, VideoSettings};
use lumit_media::sequence::MediaSource;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;

/// How a MAKE-PROXY job reports itself — deliberately the same three-beat shape
/// [`crate::export::ExportEvent`] has, since the interface waits on both the
/// same way.
pub enum ProxyEvent {
    Progress { frame: usize, total: usize },
    Done(PathBuf),
    Failed(String),
}

pub struct ProxyHandle {
    pub events: Receiver<ProxyEvent>,
    cancel: Arc<AtomicBool>,
}

impl ProxyHandle {
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

/// The denominator the proxy's width is divided by: half size, which is
/// a quarter of the pixels — enough to be several times cheaper to decode, and
/// still enough picture to judge framing and timing by.
pub const PROXY_DIVISOR: u32 = 2;

/// Where a proxy for `source` is written: beside the original, with
/// `_proxy` before a `.mov` extension — `shot.mp4` makes `shot_proxy.mov`.
///
/// Beside the original rather than in a project-relative folder, because a
/// proxy belongs to the *footage*: the same clip used by three projects wants
/// one proxy, not three, and a folder of clips carries its proxies with it when
/// it is moved. `.mov` for every source whatever the original's container is, so
/// the extension alone says which of the two files in a folder is the stand-in.
#[must_use]
pub fn proxy_path_for(source: &Path) -> PathBuf {
    let stem = source
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "footage".to_string());
    source.with_file_name(format!("{stem}_proxy.mov"))
}

/// The proxy's width for a source `width` pixels wide: half, rounded to an even
/// number and never below two, because every codec here encodes in 2×2 chroma
/// blocks and an odd raster is not expressible.
#[must_use]
pub fn proxy_width(width: u32) -> u32 {
    (width / PROXY_DIVISOR).max(2) & !1
}

/// Start a MAKE-PROXY job on its own thread: transcode `source` to `dest` at
/// half width. Progress streams back through the handle; cancelling removes the
/// half-written file rather than leaving a trap that looks like a finished
/// proxy.
pub fn start(source: impl Into<MediaSource>, dest: PathBuf) -> ProxyHandle {
    let source = source.into().raw();
    let (tx, events) = channel();
    let cancel = Arc::new(AtomicBool::new(false));
    let flag = cancel.clone();
    std::thread::spawn(move || {
        let dest = match untaken(&dest) {
            Ok(dest) => dest,
            Err(e) => {
                let _ = tx.send(ProxyEvent::Failed(e));
                return;
            }
        };
        let result = run(&source, &dest, &tx, &flag);
        let _ = match result {
            Ok(()) if flag.load(Ordering::Relaxed) => {
                let _ = std::fs::remove_file(&dest);
                tx.send(ProxyEvent::Failed("cancelled".into()))
            }
            Ok(()) => tx.send(ProxyEvent::Done(dest)),
            Err(e) => {
                let _ = std::fs::remove_file(&dest);
                tx.send(ProxyEvent::Failed(e))
            }
        };
    });
    ProxyHandle { events, cancel }
}

/// The transcode itself, so the same work can be run to completion in a test
/// without a thread or a channel. `progress` is called after each frame is
/// written; `cancel` is checked before each.
///
/// **Every frame, in order, and exactly as many as the original has.** The
/// resolution point refuses a proxy whose frame count disagrees with the
/// original's ([`crate::source::effective_media`]), so a transcode that dropped
/// or added one would produce a file that is simply never used — which is the
/// safe failure, but a wasted wait. Reading sequentially is also what the
/// decoder is fastest at: no seeks at all.
pub fn transcode(
    source: impl Into<MediaSource>,
    dest: &Path,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(usize, usize),
) -> Result<(), String> {
    let source = source.into();
    let probe = crate::media_index::probe(&source).map_err(|e| e.to_string())?;
    let video = probe
        .video
        .as_ref()
        .ok_or_else(|| "a proxy needs a video stream to stand in for".to_string())?;
    let fps = video.fps();
    let index = crate::media_index::load_or_build_index(&source).map_err(|e| e.to_string())?;
    let total = index.frame_count();
    if total == 0 {
        return Err("the source decodes no frames".into());
    }
    let mut decoder = (!lumit_media::reads_own(&source))
        .then(|| lumit_media::decode::VideoDecoder::open(&source, index))
        .transpose()
        .map_err(|e| e.to_string())?;

    let target_w = proxy_width(video.width);
    // The first frame decides the file's size rather than arithmetic doing it:
    // the scaler picks the height that keeps the aspect (and keeps it even), so
    // asking it is the only way to be sure the encoder is opened at the size the
    // frames actually arrive in.
    let mut frame = |n: usize| {
        let read = match &mut decoder {
            Some(decoder) => decoder.frame_rgba(n, Some(target_w)),
            None => lumit_media::read_own(&source, n, Some(target_w))
                .unwrap_or(Err(lumit_media::MediaError::NoStreams)),
        };
        read.map(DecodedFrame::narrowed).map_err(|e| e.to_string())
    };
    let first = frame(0)?;
    let (fps_num, fps_den) = crate::export::fps_rational(fps);
    let settings = VideoSettings {
        codec: if crate::standin::is_see_through(&source) {
            VideoCodec::ProRes4444
        } else {
            VideoCodec::H264
        },
        width: first.width,
        height: first.height,
        fps_num,
        fps_den,
        // No bitrate: the encoder's own quality choice is right for a stand-in,
        // and a number here would be a guess applied to every clip alike.
        bit_rate: None,
        max_rate: None,
        cbr: false,
        colour: ColourTags::default(),
        depth: lumit_media::encode::BitDepth::Eight,
    };
    let mut encoder =
        Encoder::open(dest, Some(&settings), None, &Metadata::new()).map_err(|e| e.to_string())?;
    encoder.write_rgba(&first.rgba).map_err(|e| e.to_string())?;
    progress(1, total);
    let read = |before: usize| {
        let n = before + 1;
        frame(n)
            .map(|frame| frame.rgba)
            .map_err(|e| format!("proxy frame {n}: {e}"))
    };
    crate::made_ahead::made_ahead(total - 1, read, |frames| {
        for (before, rgba) in frames.iter().enumerate() {
            if cancel.load(Ordering::Relaxed) {
                return Ok(());
            }
            encoder.write_rgba(&rgba?).map_err(|e| e.to_string())?;
            progress(before + 2, total);
        }
        encoder.finish().map_err(|e| e.to_string())
    })
}

fn untaken(wanted: &Path) -> Result<PathBuf, String> {
    let stem = wanted.file_stem().unwrap_or_default().to_string_lossy();
    for n in 1..10_000 {
        let path = match n {
            1 => wanted.to_path_buf(),
            _ => wanted.with_file_name(format!("{stem}_{n}.mov")),
        };
        match std::fs::File::create_new(&path) {
            Ok(_) => return Ok(path),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e.to_string()),
        }
    }
    Err("every name for the proxy is taken".into())
}

fn run(
    source: &MediaSource,
    dest: &Path,
    tx: &Sender<ProxyEvent>,
    cancel: &AtomicBool,
) -> Result<(), String> {
    let mut progress = |frame: usize, total: usize| {
        let _ = tx.send(ProxyEvent::Progress { frame, total });
    };
    transcode(source, dest, cancel, &mut progress)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    /// End to end on a real file: encode a small clip, make its proxy, and read
    /// the proxy back with our own probe. Half the width, the same frame count
    /// — which is the agreement `effective_media` insists on before it will use
    /// a proxy at all, so a transcode that failed it would produce a file the
    /// renderer silently ignored.
    #[test]
    fn making_a_proxy_halves_the_picture_and_keeps_every_frame() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("shot.mp4");
        let settings = VideoSettings {
            codec: VideoCodec::H264,
            width: 320,
            height: 240,
            fps_num: 30,
            fps_den: 1,
            bit_rate: None,
            max_rate: None,
            cbr: false,
            colour: ColourTags::default(),
            depth: lumit_media::encode::BitDepth::Eight,
        };
        let mut enc = Encoder::open(&source, Some(&settings), None, &Metadata::new()).unwrap();
        for n in 0..12u8 {
            // A changing picture, so a transcode that wrote one frame twelve
            // times would not be indistinguishable from a correct one.
            let mut rgba = vec![0u8; 320 * 240 * 4];
            for px in rgba.chunks_exact_mut(4) {
                px[0] = n * 20;
                px[1] = 40;
                px[2] = 200u8.saturating_sub(n * 10);
                px[3] = 255;
            }
            enc.write_rgba(&rgba).unwrap();
        }
        enc.finish().unwrap();

        let dest = proxy_path_for(&source);
        assert_eq!(dest, dir.path().join("shot_proxy.mov"));
        let mut seen = Vec::new();
        transcode(
            &source,
            &dest,
            &AtomicBool::new(false),
            &mut |frame, total| seen.push((frame, total)),
        )
        .unwrap();

        let probe = lumit_media::probe::probe(&dest).unwrap();
        let video = probe.video.unwrap();
        assert_eq!(video.width, 160, "the proxy is half the original's width");
        assert_eq!(video.height, 120);
        let src_frames = crate::media_index::load_or_build_index(&source)
            .unwrap()
            .frame_count();
        let proxy_frames = crate::media_index::load_or_build_index(&dest)
            .unwrap()
            .frame_count();
        assert_eq!(
            proxy_frames, src_frames,
            "a proxy that lost a frame is one the renderer would refuse"
        );
        assert_eq!(
            seen.len(),
            src_frames,
            "progress is reported once per frame written"
        );
        assert_eq!(seen.last().copied(), Some((src_frames, src_frames)));

        // The rate has to agree as well, or the proxy is refused the same
        // way, and the last frame has to come back from it. A file that ends
        // where its last frame starts fails both: it reads a little fast, and
        // that frame is marked as past the end.
        let src_fps = lumit_media::probe::probe(&source)
            .unwrap()
            .video
            .unwrap()
            .fps();
        assert!(
            (video.fps() - src_fps).abs() < 1e-3,
            "the proxy runs at {} and its original at {src_fps}",
            video.fps()
        );
        let last_red = |path: &Path| {
            let index = crate::media_index::load_or_build_index(path).unwrap();
            let mut decoder = lumit_media::decode::VideoDecoder::open(path, index).unwrap();
            decoder.frame_rgba(src_frames - 1, None).unwrap().rgba[0]
        };
        assert!(
            last_red(&dest).abs_diff(last_red(&source)) < 16,
            "the proxy's last frame is the original's last frame"
        );
    }

    #[test]
    fn an_image_sequences_proxy_has_every_picture() {
        let dir = tempfile::tempdir().unwrap();
        for n in 0..6u8 {
            let file = std::fs::File::create(dir.path().join(format!("shot_{n:04}.png"))).unwrap();
            let mut png = png::Encoder::new(file, 64, 32);
            png.set_color(png::ColorType::Rgb);
            let picture = [n * 40, 60, 60].repeat(64 * 32);
            let mut png = png.write_header().unwrap();
            png.write_image_data(&picture).unwrap();
        }
        let source = MediaSource {
            sequence_fps: Some((24, 1)),
            ..MediaSource::file(dir.path().join("shot_0000.png"))
        };
        let dest = dir.path().join("shot_proxy.mov");
        transcode(&source, &dest, &AtomicBool::new(false), &mut |_, _| {}).unwrap();

        let video = lumit_media::probe::probe(&dest).unwrap().video.unwrap();
        assert_eq!((video.width, video.height), (32, 16));
        assert!((video.fps() - 24.0).abs() < 1e-3, "{}", video.fps());
        let index = crate::media_index::load_or_build_index(&dest).unwrap();
        assert_eq!(index.frame_count(), 6);
        let mut decoder = lumit_media::decode::VideoDecoder::open(&dest, index).unwrap();
        for n in 0..6u8 {
            let red = decoder.frame_rgba(n.into(), None).unwrap().narrowed().rgba[0];
            assert!(red.abs_diff(n * 40) < 12, "picture {n} reads {red}");
        }
    }

    #[test]
    fn a_proxy_leaves_a_file_of_its_name_alone() {
        let dir = tempfile::tempdir().unwrap();
        let theirs = dir.path().join("shot_proxy.mov");
        std::fs::write(&theirs, b"the camera's own").unwrap();
        let made = |source: &Path| {
            let handle = start(source.to_path_buf(), proxy_path_for(source));
            handle.events.iter().find_map(|event| match event {
                ProxyEvent::Done(path) => Some(Ok(path)),
                ProxyEvent::Failed(error) => Some(Err(error)),
                ProxyEvent::Progress { .. } => None,
            })
        };
        let broken = dir.path().join("shot.avi");
        std::fs::write(&broken, b"no picture").unwrap();
        assert!(made(&broken).unwrap().is_err());

        let source = dir.path().join("shot.mp4");
        plain_clip(&source);
        assert_eq!(
            made(&source).unwrap(),
            Ok(dir.path().join("shot_proxy_2.mov"))
        );
        assert_eq!(std::fs::read(&theirs).unwrap(), b"the camera's own");
    }

    fn plain_clip(source: &Path) {
        let settings = VideoSettings {
            codec: VideoCodec::H264,
            width: 320,
            height: 240,
            fps_num: 30,
            fps_den: 1,
            bit_rate: None,
            max_rate: None,
            cbr: false,
            colour: ColourTags::default(),
            depth: lumit_media::encode::BitDepth::Eight,
        };
        let mut enc = Encoder::open(source, Some(&settings), None, &Metadata::new()).unwrap();
        for _ in 0..12 {
            enc.write_rgba(&vec![90u8; 320 * 240 * 4]).unwrap();
        }
        enc.finish().unwrap();
    }

    #[test]
    fn a_cancelled_transcode_stops_and_is_not_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("shot.mp4");
        plain_clip(&source);

        let cancel = AtomicBool::new(true);
        let dest = dir.path().join("cancelled_proxy.mov");
        let mut frames = 0usize;
        let out = transcode(&source, &dest, &cancel, &mut |_, _| frames += 1);
        assert!(out.is_ok(), "cancelling is not a failure: {out:?}");
        assert_eq!(frames, 1, "the first frame opens the file, then it stops");
    }
}
