//! Image sequences: a folder of numbered stills read as one piece of footage
//! (docs/03-DATA-MODEL.md §3).
//!
//! In plain terms: a 3D application's output arrives as thousands of files —
//! `Depth000000_depth.exr`, `Depth000001_depth.exr`, and so on — which
//! together are one shot. Lumit imports the run as a single footage item: the
//! user picks any one file, this module works out which numbered run that file
//! belongs to, and from then on "frame 12 of that item" means "the twelfth file
//! of the run".
//!
//! **Nothing decodes the files itself.** FFmpeg has read numbered runs since
//! long before Lumit existed — its `image2` demuxer takes a printf pattern such
//! as `Depth%06d_depth.exr` and hands back a video stream — so the whole
//! feature is a naming question: turn one file name into a pattern, a start
//! number and a length, and every existing probe, index, decode and cache path
//! works unchanged.
//!
//! **A gap ends the run**. Given `0001…0100` with `0050` missing and
//! `0007` picked, the sequence is `0001…0049`: the unbroken block the picked
//! file sits in. Refusing outright would make one deleted frame reject a whole
//! shot, and silently bridging the hole would show the wrong picture at the
//! wrong time without saying so.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, SystemTime};

use web_time::Instant;

#[cfg(not(target_arch = "wasm32"))]
use crate::MediaError;

/// How many frames one sequence may hold (docs/14 §5, budgeted work). Well
/// past any real shot — a feature film at 24 fps is about 173 000 frames —
/// and it stops a directory of a million numbered files from being walked into
/// a single item.
pub const MAX_FRAMES: u32 = 1_000_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Run {
    /// The `image2` input: the containing directory joined with the file name,
    /// its number replaced by a printf field (`Depth%06d_depth.exr`).
    pub pattern: PathBuf,
    pub start: u32,
    /// How many files are in the run. Never zero — the picked file is one.
    pub count: u32,
    /// The run's first file, as it actually is on disk. This is the path that
    /// gets fingerprinted and stat-ed, because the pattern names no file.
    pub first: PathBuf,
    digits_at: usize,
}

impl Run {
    /// What the Project panel calls this run: the file name with its span in
    /// place of the number — `Depth[000000-002270]_depth.exr`.
    ///
    /// After Effects' own shape, and the reason it is worth copying is that it
    /// answers, from the panel alone, the two questions a folder of stills
    /// raises: is this one item or two thousand, and where does it stop. It is
    /// built out of file names rather than words, so there is nothing here to
    /// translate.
    #[must_use]
    pub fn display_name(&self) -> String {
        let last = self.start.saturating_add(self.count.saturating_sub(1));
        let name = self
            .first
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default();
        match split_at(name, self.digits_at) {
            Some(p) => {
                let width = p.digits.len();
                format!(
                    "{}[{:0width$}-{:0width$}]{}",
                    p.prefix,
                    self.start,
                    last,
                    p.suffix,
                    width = width
                )
            }
            None => name.to_owned(),
        }
    }

    /// The file frame `n` of this run actually is, counting from nought.
    ///
    /// Built from [`Self::first`]'s own name rather than from the printf
    /// pattern, so the number is padded to exactly the width the files on disk
    /// use — `Depth000007_depth.exr`, not `Depth7_depth.exr`. A frame past the
    /// end clamps to the last file, which is what every other reader of a run
    /// does with an over-long layer.
    #[must_use]
    pub fn file_at(&self, n: usize) -> PathBuf {
        let last = self.count.saturating_sub(1) as usize;
        let number = self.start as usize + n.min(last);
        let name = self
            .first
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or_default();
        match split_at(name, self.digits_at) {
            Some(p) => {
                let width = p.digits.len();
                self.first
                    .with_file_name(format!("{}{number:0width$}{}", p.prefix, p.suffix))
            }
            // A run whose first file has no number in it is a run of one.
            None => self.first.clone(),
        }
    }
}

struct Parts<'a> {
    prefix: &'a str,
    digits: &'a str,
    suffix: &'a str,
}

/// `name` split at each run of digits in the file *stem*, the likeliest frame
/// number first: the longest, the latest winning a tie, then the rest.
///
/// Longest rather than last because a rendered frame's name often carries both a
/// version and a frame number — `shot_v2_0043.exr` is frame 43 of version 2,
/// not frame 2 — and the frame number is the wider field of the two. The
/// extension is held back so `.mp4`'s digit never wins.
fn splits(name: &str) -> Vec<Parts<'_>> {
    let stem = &name[..name.rfind('.').unwrap_or(name.len())];
    let mut found: Vec<Parts<'_>> = Vec::new();
    let mut from = 0;
    while let Some(at) = stem[from..].find(|c: char| c.is_ascii_digit()) {
        let Some(parts) = split_at(name, from + at) else {
            break;
        };
        from += at + parts.digits.len();
        found.push(parts);
    }
    found.reverse();
    if let Some(longest) = found.iter().map(|p| p.digits.len()).max() {
        if let Some(at) = found.iter().position(|p| p.digits.len() == longest) {
            found[..=at].rotate_right(1);
        }
    }
    found
}

fn split_at(name: &str, at: usize) -> Option<Parts<'_>> {
    let (prefix, rest) = name.split_at_checked(at)?;
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    let (digits, suffix) = rest.split_at_checked(digits)?;
    (!digits.is_empty()).then_some(Parts {
        prefix,
        digits,
        suffix,
    })
}

#[must_use]
pub fn is_named_for(name: &str, first: &Path) -> bool {
    let file = first.file_name().and_then(|n| n.to_str());
    let number = |n: &str| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit());
    splits(file.unwrap_or_default()).iter().any(|p| {
        name.strip_prefix(p.prefix)
            .and_then(|n| n.strip_prefix('['))
            .and_then(|n| n.strip_suffix(p.suffix))
            .and_then(|n| n.strip_suffix(']'))
            .and_then(|n| n.split_once('-'))
            .is_some_and(|(from, to)| number(from) && number(to))
    })
}

/// The extensions Lumit will offer to read as a sequence.
///
/// Not a decoder list — FFmpeg reads far more than this — but the list of
/// still-image formats where a numbered run *means* a sequence. A folder of
/// `clip0001.mp4`…`clip0100.mp4` is a hundred clips, not one sequence, and the
/// import must not quietly glue them together. Every entry here is decoded by
/// the FFmpeg Lumit links (PNG, TIFF, JPEG, OpenEXR, Radiance HDR, Targa, DPX,
/// BMP, WebP and the Netpbm family all ship in a default build).
pub const STILL_EXTENSIONS: &[&str] = &[
    "png", "tif", "tiff", "jpg", "jpeg", "exr", "hdr", "tga", "targa", "dpx", "bmp", "webp", "ppm",
    "pgm", "pnm", "pbm",
];

#[must_use]
pub fn is_still(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .is_some_and(|e| STILL_EXTENSIONS.contains(&e.as_str()))
}

/// The numbered run `file` belongs to, or `None` when it is not part of one.
///
/// `None` covers every honest "this is just a file": a name with no digits in
/// it, a path with no directory, a directory that cannot be read, and a path
/// containing a `%` — which `image2` would read as a field of its own, so a run
/// under `C:\100%%\` is left alone rather than mis-addressed.
///
/// A file with digits that has no numbered neighbours still answers `Some`,
/// with `count` 1. That is the truthful answer — a one-frame run — and it keeps
/// "the user asked for a sequence" and "the files agree" separate questions.
#[must_use]
pub fn detect(file: &Path) -> Option<Run> {
    numbered(file, true)
}

#[derive(Default)]
pub struct Folder(Option<(PathBuf, Vec<String>)>);

impl Folder {
    #[must_use]
    pub fn detect(&mut self, file: &Path) -> Option<Run> {
        numbered_among(file, true, self)
    }

    fn names(&mut self, dir: &Path) -> Option<&[String]> {
        if self.0.as_ref().is_none_or(|(held, _)| held != dir) {
            let entries = std::fs::read_dir(dir).ok()?.flatten();
            let names = entries.filter_map(|entry| entry.file_name().into_string().ok());
            self.0 = Some((dir.to_path_buf(), names.collect()));
        }
        self.0.as_ref().map(|(_, names)| names.as_slice())
    }
}

fn numbered(file: &Path, fewer_digits: bool) -> Option<Run> {
    numbered_among(file, fewer_digits, &mut Folder::default())
}

fn numbered_among(file: &Path, fewer_digits: bool, folder: &mut Folder) -> Option<Run> {
    if !lumit_core::connections::permits(file) {
        return None;
    }
    let dir = file.parent()?;
    let name = file.file_name()?.to_str()?;

    // `image2` scans the whole path for its field, so any other `%` in it —
    // directory included — would be read as one.
    if splits(name).is_empty() || dir.as_os_str().to_str()?.contains('%') || name.contains('%') {
        return None;
    }

    let names = folder.names(dir)?;
    let name = lumit_ingress::names::find(names.iter().map(String::as_str), name).unwrap_or(name);
    let ways = splits(name);

    // Every neighbour that shares the prefix and the suffix, with its digits.
    // `%06d` does not name `frame7.png`, so a differently-padded name is a
    // different run, but `%01d` names `frame7.png` and `frame12.png` both.
    let mut numbers: Vec<HashSet<(u32, usize)>> = vec![HashSet::new(); ways.len()];
    for other in names {
        for (way, numbers) in ways.iter().zip(&mut numbers) {
            let Some(p) = split_at(other, way.prefix.len()) else {
                continue;
            };
            if p.prefix != way.prefix || p.suffix != way.suffix {
                continue;
            }
            if let Ok(n) = p.digits.parse::<u32>() {
                numbers.insert((n, p.digits.len()));
            }
        }
    }
    let mut runs = ways
        .into_iter()
        .zip(numbers)
        .map(|(way, numbers)| run_through(dir, &way, &numbers, fewer_digits));
    let likeliest = runs.next()?;
    if likeliest.as_ref().is_some_and(|run| run.count > 1) {
        return likeliest;
    }
    runs.flatten().find(|run| run.count > 1).or(likeliest)
}

fn run_through(
    dir: &Path,
    parts: &Parts<'_>,
    numbers: &HashSet<(u32, usize)>,
    fewer_digits: bool,
) -> Option<Run> {
    let mut width = parts.digits.len();
    let picked: u32 = parts.digits.parse().ok()?;
    if !numbers.contains(&(picked, width)) {
        // The picked file is gone between the pick and the scan, or is a
        // directory. Either way there is no run to speak for.
        return None;
    }

    let mut start = picked;
    let digits = |n: u32| n.checked_ilog10().map_or(1, |tens| tens as usize + 1);
    while start > 0 {
        let below = start - 1;
        if !numbers.contains(&(below, width)) {
            let shorter = digits(below);
            if !fewer_digits || shorter + 1 != width || !numbers.contains(&(below, shorter)) {
                break;
            }
            width = shorter;
        }
        start = below;
    }
    let mut end = picked;
    while end < u32::MAX
        && numbers.contains(&(end + 1, width.max(digits(end + 1))))
        && end - start < MAX_FRAMES - 1
    {
        end += 1;
    }

    Some(Run {
        pattern: dir.join(format!("{}%0{width}d{}", parts.prefix, parts.suffix)),
        start,
        count: end - start + 1,
        first: dir.join(format!(
            "{}{:0width$}{}",
            parts.prefix,
            start,
            parts.suffix,
            width = width
        )),
        digits_at: parts.prefix.len(),
    })
}

/// What a probe, an index or a decoder is being pointed at: one media file, or
/// the numbered run one file belongs to.
///
/// Everything in the engine that opens media takes this, and a bare `&Path`
/// converts into it, so the overwhelmingly common "just this file" caller reads
/// exactly as it did before sequences existed.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub struct MediaSource {
    /// The file the project points at. For a sequence this is *a* file of the
    /// run — usually the first — and it is what gets stat-ed, fingerprinted and
    /// relinked, because the pattern names no file on disk.
    pub path: PathBuf,
    /// `Some((num, den))` reads the numbered run `path` belongs to as one piece
    /// of footage at exactly that rate. The rate is the item's, not the files'
    /// — stills carry no frame rate of their own, so somebody has to say.
    pub sequence_fps: Option<(u32, u32)>,
    /// `The layer to read from a layered image file, or
    /// the picture the file opens as when absent (`crate::psd`, `crate::ai`).
    pub source_layer: Option<lumit_core::file_layer::FileLayer>,
    /// The render pass of an EXR to read (`crate::exr::passes`). `None` is
    /// Auto, the beauty pass.
    pub render_pass: Option<String>,
    /// How the file's frames are read (`crate::interpret`). The probe, the
    /// index and the decoder all answer in interpreted frames, so a source
    /// with fields separated has twice the frames at twice the rate.
    pub interpret: crate::interpret::Interpretation,
    /// [`Self::stamp_now`] when this was made, or `None` when nobody asked
    /// ([`Self::stamped`]). A file saved over in place is then a different
    /// source, so nothing opened on or read from the old one is taken for the
    /// new one.
    pub stamp: Option<(u64, SystemTime)>,
}

impl MediaSource {
    #[must_use]
    pub fn stamped(mut self) -> Self {
        self.stamp = self.stamp_now();
        self
    }

    /// The file's length and modification time. A run counts its files
    /// instead, with the later time of its first and last, because a run
    /// still being exported grows without its first file changing.
    #[must_use]
    pub fn stamp_now(&self) -> Option<(u64, SystemTime)> {
        self.measure_stamp(file_stamp)
    }

    pub fn refresh_stamp(&self) -> Option<(u64, SystemTime)> {
        self.measure_stamp(refresh_file_stamp)
    }

    fn measure_stamp(
        &self,
        read: impl Fn(&Path) -> Option<(u64, SystemTime)>,
    ) -> Option<(u64, SystemTime)> {
        let first = read(&self.path)?;
        let Some(run) = self.sequence_fps.and_then(|_| run_of(&self.path)) else {
            return Some(first);
        };
        let last = read(&run.file_at(usize::MAX)).map_or(first.1, |(_, at)| at);
        Some((u64::from(run.count), first.1.max(last)))
    }

    #[must_use]
    pub fn file(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            ..Self::default()
        }
    }

    /// The same file read exactly as it is. What a copy of the file is made
    /// from, so the copy can be interpreted the way its original is.
    #[must_use]
    pub fn raw(&self) -> Self {
        Self {
            interpret: crate::interpret::Interpretation::default(),
            ..self.clone()
        }
    }

    /// The run this source names, together with its rate — `None` when it is a
    /// plain file. An item marked as a sequence whose run cannot be worked out
    /// (the file vanished, the folder is unreadable) reads as a plain file,
    /// which is what the missing-media path is already built to handle.
    #[must_use]
    pub fn run(&self) -> Option<(Run, (u32, u32))> {
        let fps = self.sequence_fps?;
        Some((numbered(&self.path, false)?, fps))
    }

    /// The length and modification time of the numbered file `frame` of a run
    /// is read from, so saving over one frame of it is noticed. `None` for a
    /// single file, whose stamp is [`Self::stamp`].
    #[must_use]
    pub fn frame_stamp(&self, frame: usize) -> Option<(u64, SystemTime)> {
        self.sequence_fps?;
        file_stamp(&run_of(&self.path)?.file_at(frame))
    }

    /// The path to stat and fingerprint: always a real file, never a pattern.
    #[must_use]
    pub fn on_disk(&self) -> &Path {
        if lumit_core::connections::permits(&self.path) {
            &self.path
        } else {
            Path::new("")
        }
    }
}

/// What `read` says about `path`, worked out again at most twice a second.
///
/// A `stat` can cost a tenth of a millisecond here, and every footage layer
/// asks a few times a frame. Half a second late is soon enough to notice a
/// file saved over from another program.
fn briefly_held<T: Clone>(
    held: &Mutex<HashMap<PathBuf, (Instant, T)>>,
    path: &Path,
    read: impl FnOnce() -> T,
) -> T {
    let now = Instant::now();
    if let Ok(held) = held.lock() {
        if let Some((at, answer)) = held.get(path) {
            if now.duration_since(*at) < Duration::from_millis(500) {
                return answer.clone();
            }
        }
    }
    // Nothing held while the disk is asked.
    let answer = read();
    if let Ok(mut held) = held.lock() {
        if held.len() >= 4096 {
            held.clear();
        }
        if held.get(path).is_none_or(|(seen, _)| *seen < now) {
            held.insert(path.to_path_buf(), (now, answer.clone()));
        }
    }
    answer
}

type Stamp = Option<(u64, SystemTime)>;

thread_local! {
    static LENIENT: Cell<bool> = const { Cell::new(false) };
    static SERVED: RefCell<Vec<(PathBuf, Stamp)>> = const { RefCell::new(Vec::new()) };
}

pub fn stamps_held<R>(held: bool, f: impl FnOnce() -> R) -> R {
    LENIENT.with(|l| l.set(held));
    let out = f();
    LENIENT.with(|l| l.set(false));
    out
}

#[must_use]
pub fn stamps_moved() -> bool {
    let served = SERVED.with(|s| std::mem::take(&mut *s.borrow_mut()));
    served
        .into_iter()
        .any(|(path, was)| file_stamp(&path) != was)
}

type Stamps = Mutex<HashMap<PathBuf, (Instant, Option<(u64, SystemTime)>)>>;
static STAMPS: LazyLock<Stamps> = LazyLock::new(Stamps::default);

pub(crate) fn file_stamp(path: &Path) -> Option<(u64, SystemTime)> {
    if LENIENT.with(Cell::get) {
        if let Some((at, answer)) = STAMPS.lock().ok().and_then(|h| h.get(path).cloned()) {
            if at.elapsed() >= Duration::from_millis(500) {
                SERVED.with(|s| s.borrow_mut().push((path.to_path_buf(), answer)));
            }
            return answer;
        }
    }
    briefly_held(&STAMPS, path, || inspect_stamp(path))
}

fn refresh_file_stamp(path: &Path) -> Option<(u64, SystemTime)> {
    let at = Instant::now();
    let answer = inspect_stamp(path);
    if let Ok(mut held) = STAMPS.lock() {
        if held.len() >= 4096 {
            held.clear();
        }
        if held.get(path).is_none_or(|(seen, _)| *seen < at) {
            held.insert(path.to_path_buf(), (at, answer));
        }
    }
    answer
}

fn inspect_stamp(path: &Path) -> Option<(u64, SystemTime)> {
    if !lumit_core::connections::permits(path) {
        return None;
    }
    // A file the page holds has no length here, and never changes, but one
    // handed in after its project opened must not keep the answer from
    // before.
    #[cfg(target_arch = "wasm32")]
    if crate::web::holds(path) {
        return Some((0, SystemTime::UNIX_EPOCH));
    }
    std::fs::metadata(path).ok().map(|meta| {
        (
            meta.len(),
            meta.modified().unwrap_or(SystemTime::UNIX_EPOCH),
        )
    })
}

/// Files of numbered runs that would not read, filed under the path of the
/// source they belong to.
static UNREADABLE: LazyLock<Mutex<HashMap<PathBuf, HashSet<PathBuf>>>> =
    LazyLock::new(Default::default);

/// Note whether `file` of the run read as `source` read. A file that reads
/// again, saved over since, is forgotten.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn note_frame(source: &Path, file: impl FnOnce() -> PathBuf, unreadable: bool) {
    let Ok(mut held) = UNREADABLE.lock() else {
        return;
    };
    if unreadable {
        held.entry(source.to_path_buf()).or_default().insert(file());
    } else if let Some(files) = held.get_mut(source) {
        files.remove(&file());
        if files.is_empty() {
            held.remove(source);
        }
    }
}

static UNREADABLE_STILLS: LazyLock<Mutex<HashMap<PathBuf, Stamp>>> =
    LazyLock::new(Default::default);

pub fn note_still(path: &Path) {
    if let Ok(mut held) = UNREADABLE_STILLS.lock() {
        held.insert(path.to_path_buf(), file_stamp(path));
    }
}

/// Every file of a numbered run that would not read, with the path of the
/// source it belongs to, and every picture on its own that would not.
#[must_use]
pub fn unreadable_frames() -> Vec<(PathBuf, PathBuf)> {
    let Ok(held) = UNREADABLE.lock() else {
        return Vec::new();
    };
    let stills = UNREADABLE_STILLS.lock().map_or_else(
        |_| Vec::new(),
        |mut stills| {
            stills.retain(|path, stamp| file_stamp(path) == *stamp);
            stills.keys().map(|p| (p.clone(), p.clone())).collect()
        },
    );
    let mut all: Vec<_> = held
        .iter()
        .flat_map(|(source, files)| files.iter().map(|f| (source.clone(), f.clone())))
        .chain(stills)
        .collect();
    all.sort();
    all
}

/// The run `path` belongs to. Finding it reads the whole folder.
fn run_of(path: &Path) -> Option<Run> {
    type Held = Mutex<HashMap<PathBuf, (Instant, Option<Run>)>>;
    static HELD: LazyLock<Held> = LazyLock::new(Held::default);
    briefly_held(&HELD, path, || numbered(path, false))
}

impl From<&Path> for MediaSource {
    fn from(p: &Path) -> Self {
        Self::file(p)
    }
}

impl From<PathBuf> for MediaSource {
    fn from(p: PathBuf) -> Self {
        Self::file(p)
    }
}

impl From<&PathBuf> for MediaSource {
    fn from(p: &PathBuf) -> Self {
        Self::file(p.clone())
    }
}

impl From<&MediaSource> for MediaSource {
    fn from(s: &MediaSource) -> Self {
        s.clone()
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn input_pattern(run: &Run) -> Option<&str> {
    let pattern = run.pattern.to_str()?;
    let first = run.file_at(0);
    let last = run.file_at(usize::MAX);
    let dir = run.pattern.parent()?;
    if dir.to_str()?.contains('%')
        || !lumit_core::connections::permits(&run.pattern)
        || [&first, &last]
            .into_iter()
            .any(|p| p.parent() != Some(dir) || !lumit_core::connections::permits(p))
    {
        return None;
    }
    Some(pattern)
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn open_run(
    run: &Run,
    fps: (u32, u32),
    sized: bool,
) -> Result<rsmpeg::avformat::AVFormatContextInput, MediaError> {
    use rsmpeg::avformat::{AVFormatContextInput, AVInputFormat};
    use rsmpeg::avutil::AVDictionary;
    use std::ffi::CString;

    let url = CString::new(input_pattern(run).ok_or(MediaError::BadPath)?)
        .map_err(|_| MediaError::BadPath)?;
    let (num, den) = (fps.0.max(1), fps.1.max(1));

    // `start_number` pins the first file: left to itself `image2` searches
    // upwards from zero and gives up after five misses, so a run starting at
    // 1000 would not be found at all.
    let start = CString::new(run.start.to_string()).map_err(|_| MediaError::BadPath)?;
    let rate = CString::new(format!("{num}/{den}")).map_err(|_| MediaError::BadPath)?;
    let options = AVDictionary::new(c"start_number", &start, 0).set(c"framerate", &rate, 0);
    let mut options = Some(options.set(c"protocol_whitelist", c"file", 0));

    // Named rather than probed: the demuxer for a pattern is never in doubt,
    // and probing a path that names no file is a guess waiting to go wrong.
    let format = AVInputFormat::find(c"image2")
        .ok_or_else(|| MediaError::Ffmpeg("no image2 demuxer in this FFmpeg".into()))?;
    if let Some(size) = crate::probe::png_size(&run.first).filter(|_| sized) {
        return crate::probe::open_sized(&url, format.as_ptr(), options, size);
    }

    AVFormatContextInput::builder()
        .url(&url)
        .format(&format)
        .options(&mut options)
        .open()
        .map_err(MediaError::from)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    /// A 2×3 binary PPM of one colour. Netpbm is the one still format that can
    /// be written by hand in three lines — no checksum, no compression — which
    /// is what makes it the fixture for "does the decoder read file N as frame
    /// N" without an image encoder. Its odd height must survive a full read.
    pub(crate) fn ppm(rgb: [u8; 3]) -> Vec<u8> {
        let mut out = b"P6\n2 3\n255\n".to_vec();
        for _ in 0..6 {
            out.extend_from_slice(&rgb);
        }
        out
    }

    /// Write `count` frames named `<prefix><n padded to width><suffix>` into
    /// `dir`, the n-th one red = n, so a decoded frame names its own number.
    pub(crate) fn write_run(dir: &Path, prefix: &str, width: usize, suffix: &str, ns: &[u32]) {
        for &n in ns {
            let name = format!("{prefix}{n:0width$}{suffix}", width = width);
            std::fs::write(dir.join(name), ppm([n as u8, 0, 0])).unwrap();
        }
    }

    #[test]
    fn a_run_numbered_without_noughts_is_one_run() {
        let dir = tempfile::tempdir().unwrap();
        write_run(
            dir.path(),
            "name",
            1,
            ".ppm",
            &(1..=120).collect::<Vec<_>>(),
        );
        let first = dir.path().join("name1.ppm");
        for pick in [1, 10, 57, 120] {
            let run = detect(&dir.path().join(format!("name{pick}.ppm"))).unwrap();
            assert_eq!((run.start, run.count, &run.first), (1, 120, &first));
            assert_eq!(run.display_name(), "name[1-120].ppm");
        }
        let src = MediaSource {
            path: first,
            sequence_fps: Some((30, 1)),
            ..Default::default()
        };
        let index = crate::index::build_frame_index(&src).unwrap();
        let mut decoder = crate::decode::VideoDecoder::open(&src, index).unwrap();
        for frame in [8, 9, 99, 119] {
            assert_eq!(
                decoder.frame_rgba(frame, None).unwrap().rgba[0],
                frame as u8 + 1
            );
        }

        write_run(dir.path(), "pad", 2, ".ppm", &[8, 9, 10, 11]);
        write_run(dir.path(), "pad", 1, ".ppm", &[9]);
        let run = detect(&dir.path().join("pad11.ppm")).unwrap();
        assert_eq!((run.start, run.count), (8, 4));
    }

    #[test]
    fn a_run_the_disk_spells_another_way_is_still_a_run() {
        for (asked, disks) in [("\u{e9}", "e\u{301}"), ("e\u{301}", "\u{e9}")] {
            let dir = tempfile::tempdir().unwrap();
            for n in 1..=3 {
                std::fs::write(dir.path().join(format!("{disks}_{n:04}.png")), b"x").unwrap();
            }
            let run = detect(&dir.path().join(format!("{asked}_0002.png"))).unwrap();
            assert_eq!((run.start, run.count), (1, 3));
            assert!(run.file_at(2).is_file());
        }
    }

    #[test]
    fn a_longer_number_that_never_counts_up_is_not_the_frame() {
        let dir = tempfile::tempdir().unwrap();
        for (prefix, width, suffix, name) in [
            (
                "render_1920x1080_",
                3,
                ".ppm",
                "render_1920x1080_[001-012].ppm",
            ),
            (
                "shot 20261223.",
                5,
                ".ppm",
                "shot 20261223.[00001-00012].ppm",
            ),
            ("take", 2, "_2160p.ppm", "take[01-12]_2160p.ppm"),
        ] {
            write_run(
                dir.path(),
                prefix,
                width,
                suffix,
                &(1..=12).collect::<Vec<_>>(),
            );
            let file = |n: usize| dir.path().join(format!("{prefix}{n:0width$}{suffix}"));
            let run = detect(&file(7)).unwrap();
            assert_eq!((run.start, run.count, &run.first), (1, 12, &file(1)));
            assert_eq!(run.display_name(), name);
            assert_eq!(run.file_at(11), file(12));
            assert!(is_named_for(name, &file(1)) && !is_named_for("Mine", &file(1)));

            let src = MediaSource {
                path: file(1),
                sequence_fps: Some((30, 1)),
                ..Default::default()
            };
            let index = crate::index::build_frame_index(&src).unwrap();
            let mut decoder = crate::decode::VideoDecoder::open(&src, index).unwrap();
            assert_eq!(decoder.frame_rgba(11, None).unwrap().rgba[0], 12);
        }

        write_run(dir.path(), "shot_v2_", 4, ".ppm", &[1, 2, 3]);
        write_run(dir.path(), "shot_v3_", 4, ".ppm", &[1, 2, 3]);
        let run = detect(&dir.path().join("shot_v2_0002.ppm")).unwrap();
        assert_eq!(run.display_name(), "shot_v2_[0001-0003].ppm");
    }

    #[test]
    fn frame_n_of_a_sequence_is_file_n_of_the_run() {
        let dir = tempfile::tempdir().unwrap();
        write_run(dir.path(), "shot", 4, ".ppm", &(1..=6).collect::<Vec<_>>());

        let src = MediaSource {
            path: dir.path().join("shot0003.ppm"),
            sequence_fps: Some((30, 1)),
            source_layer: None,
            ..Default::default()
        };

        let probe = crate::probe::probe(&src).unwrap();
        let video = probe.video.expect("a run of stills is picture");
        assert_eq!((video.width, video.height), (2, 3));
        assert_eq!(
            (video.fps_num, video.fps_den),
            (30, 1),
            "stills carry no rate of their own, so the item's rate is the rate"
        );

        let index = crate::index::build_frame_index(&src).unwrap();
        assert_eq!(index.frame_count(), 6, "six files, six frames");

        let mut decoder = crate::decode::VideoDecoder::open(&src, index).unwrap();
        // Out of order on purpose: a sequence must seek as well as run forward.
        for (frame, file) in [(0usize, 1u8), (4, 5), (2, 3), (5, 6), (1, 2)] {
            let out = decoder.frame_rgba(frame, None).unwrap();
            assert_eq!((out.width, out.height), (2, 3));
            assert_eq!(
                out.rgba.first().copied(),
                Some(file),
                "frame {frame} should be the file numbered {file}"
            );
        }
    }

    #[test]
    fn a_run_of_pngs_lasts_as_long_as_its_frames() {
        let dir = tempfile::tempdir().unwrap();
        let mut head = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
        head.extend([0, 0, 0, 4, 0, 0, 0, 2]);
        for n in 1..=24 {
            std::fs::write(dir.path().join(format!("shot{n:04}.png")), &head).unwrap();
        }
        let src = MediaSource {
            path: dir.path().join("shot0001.png"),
            sequence_fps: Some((30, 1)),
            ..Default::default()
        };
        let probe = crate::probe::probe(&src).unwrap();
        assert!((probe.duration_seconds - 0.8).abs() < 1e-6 && probe.runs_as_video());
        assert!(!crate::probe::probe(&src.path).unwrap().runs_as_video());
    }

    /// The clamp is not merely a detection rule: the run that decodes is the
    /// run that was detected, so the frames past the hole are unreachable
    /// rather than silently shifted into place.
    #[test]
    fn a_clamped_run_decodes_only_its_own_side_of_the_hole() {
        let dir = tempfile::tempdir().unwrap();
        write_run(dir.path(), "g", 4, ".ppm", &[1, 2, 3, 7, 8, 9]);

        let src = MediaSource {
            path: dir.path().join("g0002.ppm"),
            sequence_fps: Some((25, 1)),
            source_layer: None,
            ..Default::default()
        };
        let index = crate::index::build_frame_index(&src).unwrap();
        assert_eq!(index.frame_count(), 3, "the run stops at the hole");

        let mut decoder = crate::decode::VideoDecoder::open(&src, index).unwrap();
        assert_eq!(decoder.frame_rgba(2, None).unwrap().rgba.first(), Some(&3));
        assert!(
            decoder.frame_rgba(3, None).is_err(),
            "frame 7 is past the hole and must not answer as frame 3"
        );
    }

    /// A file of a run that won't read, empty or cut short, draws the nearest
    /// earlier frame that does, or the next one at the start, and the frames
    /// after it carry on as themselves.
    #[test]
    fn a_frame_that_will_not_read_draws_its_neighbour() {
        let dir = tempfile::tempdir().unwrap();
        write_run(dir.path(), "cap", 4, ".ppm", &[2, 3, 6]);
        std::fs::write(dir.path().join("cap0001.ppm"), b"").unwrap();
        std::fs::write(dir.path().join("cap0004.ppm"), b"").unwrap();
        std::fs::write(dir.path().join("cap0005.ppm"), b"P6\n2 2\n255\n\x05").unwrap();

        let src = MediaSource {
            path: dir.path().join("cap0001.ppm"),
            sequence_fps: Some((30, 1)),
            ..Default::default()
        };
        let index = crate::index::build_frame_index(&src).unwrap();
        let mut decoder = crate::decode::VideoDecoder::open(&src, index).unwrap();
        let mut read = |frame: usize| decoder.frame_rgba(frame, None).unwrap().rgba[0];
        let played: Vec<u8> = (0..6).map(&mut read).collect();
        assert_eq!(played, [2, 2, 3, 3, 3, 6]);
        assert_eq!([read(4), read(0), read(3)], [3, 2, 3]);

        let noted: Vec<PathBuf> = unreadable_frames()
            .into_iter()
            .filter(|(source, _)| *source == src.path)
            .map(|(_, file)| file)
            .collect();
        let name = |n: u32| dir.path().join(format!("cap{n:04}.ppm"));
        assert_eq!(noted, [name(1), name(4), name(5)]);
    }

    /// What Lumit exports, Lumit re-imports. The image-sequence export writes
    /// `shot.%05d.png` (`crate::encode::sequence_pattern`); the detector has to
    /// read that name back as the run it is, or the one sequence a user is
    /// guaranteed to own is the one that will not import.
    #[test]
    fn lumits_own_exported_sequence_reads_back_as_a_run() {
        let dir = tempfile::tempdir().unwrap();
        let chosen = dir.path().join("shot.png");
        for n in 1..=3 {
            std::fs::write(
                crate::encode::sequence_frame_path(&chosen, n),
                ppm([n as u8, 0, 0]),
            )
            .unwrap();
        }
        let run = detect(&crate::encode::sequence_frame_path(&chosen, 2)).unwrap();
        assert_eq!((run.start, run.count), (1, 3));
        assert_eq!(run.pattern, crate::encode::sequence_pattern(&chosen));
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[test]
fn connections_recheck_the_numbered_files_before_opening_a_sequence() {
    let run = Run {
        pattern: "frames/%04d.png".into(),
        first: "//offline.invalid/media/0001.png".into(),
        start: 1,
        count: 2,
        digits_at: 0,
    };
    assert!(input_pattern(&run).is_none());
    let run = Run {
        first: "frames/0001.png".into(),
        ..run
    };
    assert_eq!(input_pattern(&run), Some("frames/%04d.png"));
}
