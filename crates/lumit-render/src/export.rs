use crate::mix::jobs::AudioJob;
use format::ExportFormat;
use lumit_core::model::{Document, ProjectItem};
use lumit_media::encode::BitDepth;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use uuid::Uuid;

pub mod captions;
mod colour;
mod deliver;
pub mod format;
mod frame;
mod held;
mod options;
pub mod outputs;
pub mod preview;
#[cfg(not(target_arch = "wasm32"))]
pub mod resume;
mod sound_only;
#[cfg(target_arch = "wasm32")]
pub mod web;
mod write;

pub enum ExportEvent {
    /// Which encoder the ladder settled on ("NVENC", "software x264", …),
    /// sent once the file is open.
    Encoder(&'static str),
    Progress {
        frame: usize,
        total: usize,
    },
    Done(PathBuf),
    Failed(String),
}

pub struct ExportHandle {
    pub events: Receiver<ExportEvent>,
    cancel: Arc<AtomicBool>,
    #[cfg(not(target_arch = "wasm32"))]
    control: Arc<resume::Control>,
}

impl ExportHandle {
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    /// Hold the export between two frames, or let it go on. The encoder and
    /// the file stay open while it waits.
    pub fn hold(&self, on: bool) {
        held::set(on);
    }
}

#[derive(Clone)]
pub struct ItemInfo {
    /// Where the pixels come from: one file, or the numbered run of stills the
    /// item names one file of.
    pub source: lumit_media::sequence::MediaSource,
    pub fps: f64,
    pub frames: usize,
    /// The file could not be found (docs/07 §3.3): render the test-bar slate
    /// at this size rather than decoding. `Some((w, h))` carries the comp's
    /// dimensions — the preview sizes a missing layer the same way, since a
    /// file we cannot open has no size of its own, and the two must agree or
    /// the layer's geometry would differ between them. Export must match the
    /// preview: an export that quietly dropped a missing layer to
    /// black while the Viewer showed bars would hide the mistake in the
    /// delivered file, which is precisely what the slate prevents.
    pub missing: Option<(u32, u32)>,
}

/// Delivery presets (docs/06-RENDER-PIPELINE.md §7.5): frame, codec, and
/// bitrates as data, not code. Custom keeps the comp's own size and the
/// dialogue's choices; it is also the default (Settings → Export),
/// matching the implicit behaviour every "Export…" action had before that
/// setting existed.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, serde::Serialize, serde::Deserialize)]
pub enum ExportPreset {
    #[default]
    Custom,
    Youtube1080p60,
    Youtube1440p60,
    Youtube4k60,
    Vertical1080p60,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct PresetParams {
    pub size: (u32, u32),
    pub codec: lumit_media::encode::VideoCodec,
    /// VBR average target, bits/second.
    pub target_bps: i64,
    /// VBR peak, bits/second.
    pub peak_bps: i64,
}

pub const PRESET_AUDIO_BPS: i64 = 320_000;
pub const EXPORT_AUDIO_RATE: u32 = 48_000;

/// The sample rates an export can write. Three, and only three: the CD rate,
/// the delivery rate every preset uses, and the high-resolution master rate.
/// A rate outside this list is refused rather than nudged to the nearest one
/// — an export that quietly wrote 48 kHz when 44.1 was asked for would be a
/// file that is not what it says it is.
pub const EXPORT_AUDIO_RATES: &[u32] = &[44_100, EXPORT_AUDIO_RATE, 96_000];

/// How many bits one written sample carries.
///
/// In plain terms: this is the *file's* resolution, not the mix's. Lumit mixes
/// in 32-bit floats whatever is chosen here; the depth decides how finely that
/// mix is written down. It means something only for the uncompressed forms —
/// a lossy codec stores coefficients, not samples, and has no sample width at
/// all (see [`format::FormatCaps::audio_depths`]).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, serde::Serialize, serde::Deserialize)]
pub enum AudioDepth {
    #[default]
    Sixteen,
    TwentyFour,
}

impl AudioDepth {
    pub const ALL: [AudioDepth; 2] = [AudioDepth::Sixteen, AudioDepth::TwentyFour];

    pub fn bits(self) -> u32 {
        match self {
            AudioDepth::Sixteen => 16,
            AudioDepth::TwentyFour => 24,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, serde::Serialize, serde::Deserialize)]
pub enum AudioLayout {
    /// One channel: the comp's stereo mix folded down (see
    /// [`lumit_audio::mix::downmix_to_mono`], which states the law).
    Mono,
    #[default]
    Stereo,
}

impl AudioLayout {
    pub const ALL: [AudioLayout; 2] = [AudioLayout::Mono, AudioLayout::Stereo];

    /// The interleave width every buffer downstream of the fold-down uses.
    pub fn channels(self) -> u16 {
        match self {
            AudioLayout::Mono => 1,
            AudioLayout::Stereo => 2,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, serde::Serialize, serde::Deserialize)]
pub enum Channels {
    /// Colour only — the alpha channel is written opaque, so what a viewer
    /// sees is the comp over its own background.
    #[default]
    Rgb,
    RgbAlpha,
}

/// How the colour channels relate to the alpha channel in the written file
/// (docs/06 §3.4). The compositor works premultiplied throughout, so
/// premultiplied is a pass-through and straight is a division.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, serde::Serialize, serde::Deserialize)]
pub enum AlphaMode {
    #[default]
    Premultiplied,
    Straight,
}

/// The colour space the file is written in — the export's final transform
/// (docs/06 §7.4).
///
/// In plain terms: the compositor works in scene-linear light and hands the
/// export a frame already encoded for a normal screen (sRGB primaries, sRGB
/// curve — what the Viewer shows). Something has to say what a *delivered*
/// file contains, and this is it: which three primary colours the numbers are
/// mixtures of, and what curve maps a number to an amount of light. The
/// transform runs at the pack stage, and the container is stamped so the file
/// says what it is rather than leaving the player to guess.
///
/// Every built-in space is D65-white, so converting between them is one 3×3
/// matrix and one curve — no white-point adaptation is involved.
#[derive(Clone, PartialEq, Eq, Debug, Default, serde::Serialize, serde::Deserialize)]
pub enum ColourSpace {
    /// sRGB — Rec.709 primaries with the sRGB transfer curve (IEC 61966-2-1).
    /// The Viewer's own encode, so this is a pass-through: the frame
    /// arrives in it and is written untouched. The default. A video is tagged
    /// Rec. 709, as other editors tag it, so players and upload sites show it
    /// as the Viewer does.
    #[default]
    SrgbRec709,
    /// Rec.709 primaries, **no** transfer curve: the code values are linear
    /// light. For a file going straight back into a compositor, where a
    /// display curve is something to undo.
    Linear,
    /// Rec.709 proper — ITU-R BT.709-6 primaries and its opto-electronic
    /// transfer function. BT.1886 is the display half of the same pair (a
    /// 2.4-gamma EOTF); a *file* carries the OETF, which is what is applied.
    Rec709,
    /// Rec.2020 — ITU-R BT.2020-2 wide primaries and its transfer function,
    /// for a wide-gamut delivery.
    Rec2020,
    /// Display P3 — the DCI-P3 primaries on a D65 white with the sRGB curve
    /// (SMPTE EG 432-1 primaries, IEC 61966-2-1 curve): what Apple's displays
    /// and the wide-gamut web want.
    DisplayP3,
    Ocio(String),
}

/// Every built-in space, in the order the export drawing lists them. A format
/// whose container can state its colour carries this whole set.
pub const BUILT_IN_COLOUR_SPACES: &[ColourSpace] = &[
    ColourSpace::SrgbRec709,
    ColourSpace::Linear,
    ColourSpace::Rec709,
    ColourSpace::Rec2020,
    ColourSpace::DisplayP3,
];

/// The one space that needs no container tag, because it is what an untagged
/// file is universally taken to be. A format that cannot state its colour can
/// still write this one honestly, and is refused any other.
pub const UNTAGGED_COLOUR_SPACE: &[ColourSpace] = &[ColourSpace::SrgbRec709];

/// One export's colour transform, worked out once and applied per pixel.
///
/// In plain terms: the frame arrives sRGB-encoded. Undo that curve to get
/// linear light, optionally move to different primaries, then apply the
/// destination's curve. Deterministic — plain `f64` arithmetic in a fixed
/// order, no threading and no graphics card.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct ColourTransform {
    /// Linear-light primaries change, or `None` when the destination shares
    /// Rec.709's primaries and only the curve differs.
    matrix: Option<[[f64; 3]; 3]>,
    transfer: colour::Transfer,
}

/// A crop applied on the way out, as pixel insets from each edge of the
/// composition (distances are pixels at composition size, never a
/// percentage). `Crop::NONE` is no crop.
///
/// In plain terms: the four numbers are how much to take off the top, the
/// left, the bottom and the right — the reading the export drawing shows as
/// `T · L · B · R`.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct Crop {
    pub top: u32,
    pub left: u32,
    pub bottom: u32,
    pub right: u32,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, serde::Serialize, serde::Deserialize)]
pub enum Bitrate {
    #[default]
    Auto,
    /// Set no bitrate at all and let the encoder pick its own quality. What a
    /// blank bitrate field has always meant, kept as its own answer
    /// rather than folded into `Auto`, because the two produce different
    /// files and a preset saved under one must not silently become the other.
    EncoderDefault,
    /// The number the user typed, in bits per second, with an optional VBR
    /// peak (None takes the 1.5× fallback the resolver has always used).
    Manual {
        target_bps: i64,
        peak_bps: Option<i64>,
    },
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, serde::Serialize, serde::Deserialize)]
pub enum RateControl {
    #[default]
    Vbr,
    Cbr,
}

/// Bits per pixel per second a codec needs for a delivery-quality picture —
/// the constants behind [`Bitrate::Auto`]. Taken from the preset table
/// (docs/06 §7.5): 1920×1080 at 60 wants 16 Mbps of H.264, which is 0.13 bits
/// per pixel, and HEVC buys roughly a quarter off that.
const H264_BITS_PER_PIXEL: f64 = 0.13;
const HEVC_BITS_PER_PIXEL: f64 = 0.10;

/// The VBR peak as a multiple of the target, when no peak was given — the
/// same 1.5× the spec resolver has always fallen back to.
pub const PEAK_MULTIPLE: f64 = 1.5;

/// A high-quality bitrate for `w`×`h` at `fps`, as `(target, peak)` in bits
/// per second, rounded to a whole megabit and clamped to something a file can
/// actually hold.
///
/// In plain terms: more pixels and more frames need more bits, in proportion.
/// This is deliberately a straight line rather than a curve fitted to the
/// preset table — a preset stamps its own exact numbers, and *Auto* only has
/// to be a good default for a size no preset covers.
pub fn auto_bitrate(
    w: u32,
    h: u32,
    fps: f64,
    codec: lumit_media::encode::VideoCodec,
) -> (i64, i64) {
    let bits_per_px = match codec {
        lumit_media::encode::VideoCodec::H264 => H264_BITS_PER_PIXEL,
        lumit_media::encode::VideoCodec::Hevc => HEVC_BITS_PER_PIXEL,
        lumit_media::encode::VideoCodec::Vp9 => HEVC_BITS_PER_PIXEL,
        // ProRes has no bitrate to choose, so this is never asked.
        _ => H264_BITS_PER_PIXEL,
    };
    let pixels_per_second = f64::from(w) * f64::from(h) * fps.clamp(1.0, 1000.0);
    let mbps = (pixels_per_second * bits_per_px / 1e6)
        .round()
        .clamp(1.0, 400.0);
    let target = (mbps as i64) * 1_000_000;
    let peak = ((target as f64) * PEAK_MULTIPLE).round() as i64;
    (target, peak)
}

/// Whether the export reads and writes the disk frame cache while it runs.
///
/// In plain terms: the cache of already-rendered frames on disk speeds up
/// scrubbing, but an export is a single pass through the timeline — it would
/// fill the cache with frames nobody is going to ask for again, evicting the
/// ones the user *is* working with. Off is the honest default.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, serde::Serialize, serde::Deserialize)]
pub enum DiskCachePolicy {
    #[default]
    Off,
    ReadOnly,
}

/// The export's answer for motion blur (docs/15 §12A.4, the Time section's
/// first row). Blur passes two gates — the composition's master switch and
/// each layer's own switch (docs/06 §4) — so the three answers are the
/// three useful things to say about the master while the checks stand.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, serde::Serialize, serde::Deserialize)]
pub enum MotionBlurOverride {
    /// *Current settings*: every composition's master and every layer's switch
    /// stand exactly as saved. The default, so a spec written before this
    /// existed exports the frames it always did.
    #[default]
    CompSetting,
    /// *On for checked layers*: the master goes on in every composition in the
    /// walk, nested ones included; the per-layer switches are left alone,
    /// because they are the checks the phrase names.
    OnForChecked,
    /// *Off for all layers*: the master goes off **and** every layer's own
    /// switch is cleared. Either alone would stop the blur — the master is the
    /// one gate everything passes — but the row says *for all layers*, and a
    /// snapshot in which a layer is still checked would only be true by
    /// accident of which gate was shut.
    OffForAll,
}

/// The export's answer for Retime blend (docs/15 §12A.4, the Time section's
/// second row) — how a fractional source moment becomes pixels
/// ([`lumit_core::retime::Interpolation`], docs/04 §10).
///
/// **Two answers, not the three the motion-blur row has**, and the difference
/// is the model rather than the drawing: Lumit has no composition-wide frame
/// blending master to switch on. A layer's Nearest/Blend/Flow choice *is* its
/// check, so "on for checked layers" and "current settings" would be the same
/// export, and offering both would be a picker where one option does nothing.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, serde::Serialize, serde::Deserialize)]
pub enum RetimeBlendOverride {
    #[default]
    CompSetting,
    /// *Off for all layers*: every layer and every clip falls back to
    /// [`Interpolation::Nearest`] — the crisp, whole-source-frame export, and
    /// the cheapest one, since neither the blend pair nor the flow field is
    /// asked for.
    OffForAll,
}

#[derive(Clone, Copy, PartialEq, Debug, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct RenderOptions {
    /// The resolution/quality tier, the same one the preview uses
    /// (docs/01-GLOSSARY.md §5: Full, Half, Third, Quarter). Full is what an
    /// export wants and what it gets unless something else is asked for.
    pub quality: crate::plan::Quality,
    pub disk_cache: DiskCachePolicy,
    pub effects: bool,
    /// Honour solo switches. Off exports every visible layer even
    /// when one is soloed for working on — an export of a soloed comp is
    /// almost never what was wanted, but it must be *askable*, not assumed.
    pub honour_solo: bool,
    /// Deliver the guide layers too. Off — the default — is what a
    /// guide layer *is*: reference-only, drawn in the Viewer and absent from
    /// the file, at every depth. On overrides that for the one export that
    /// wants the reference in the picture.
    pub render_guides: bool,
    pub motion_blur: MotionBlurOverride,
    pub retime_blend: RetimeBlendOverride,
    /// Read the proxies instead of the originals. **Off by default,
    /// whatever the project is set to**: a proxy is a working convenience, and
    /// delivery is the one moment it must not apply, so an export takes the
    /// full-resolution files unless it is explicitly asked not to — a draft for
    /// review being the only export a proxy is right for.
    ///
    /// The override lives here rather than being read off the Viewer's state
    /// precisely so the preview-equals-export promise keeps holding in the
    /// direction that matters: what is delivered is decided by the export, and
    /// turning proxies on to work cannot quietly ship the small picture.
    pub use_proxies: bool,
}

impl Default for RenderOptions {
    fn default() -> Self {
        Self {
            quality: crate::plan::Quality::default(),
            disk_cache: DiskCachePolicy::default(),
            effects: true,
            honour_solo: true,
            render_guides: false,
            motion_blur: MotionBlurOverride::default(),
            retime_blend: RetimeBlendOverride::default(),
            use_proxies: false,
        }
    }
}

impl RenderOptions {
    /// Whether these options change anything about the document *by
    /// themselves*. Guide layers are not here: skipping them is the default,
    /// so whether it changes this document depends on the document — see
    /// [`apply_render_overrides`].
    pub fn changes_document(&self) -> bool {
        !self.effects
            || !self.honour_solo
            || self.motion_blur != MotionBlurOverride::CompSetting
            || self.retime_blend != RetimeBlendOverride::CompSetting
    }
}

/// Apply the document-shaped render options to the export's own snapshot —
/// effects off clears every layer's fx switch, solo ignored clears every solo
/// switch, and both apply through nested comps, because "no effects" means no
/// effects anywhere in this export.
///
/// Returns `None` when nothing would change, so the common export keeps the
/// snapshot it was given rather than cloning a whole document to alter
/// nothing. The copy is thrown away when the export finishes and never
/// reaches the project (docs/06 §7.2: baking is invisible).
pub fn apply_render_overrides(doc: &Arc<Document>, opts: &RenderOptions) -> Option<Arc<Document>> {
    options::apply_overrides(doc, opts)
}

/// The composition frames an export of `comp` by `spec` writes, first and
/// one past the last: the dialogue's own range when it set one, else the
/// work area, else the whole comp (docs/01-GLOSSARY.md).
#[must_use]
pub fn frame_span(comp: &lumit_core::model::Composition, spec: &ExportSpec) -> (usize, usize) {
    let fps = comp.frame_rate.fps().max(1.0);
    let comp_frames = (comp.duration.0.to_f64() * fps).round().max(1.0) as usize;
    match spec.range {
        Some((a, b)) => {
            let limit = if b > comp_frames {
                comp_frames.max(comp.content_frames() as usize)
            } else {
                comp_frames
            };
            let s = a.min(limit.saturating_sub(1));
            let e = b.clamp(s + 1, limit);
            (s, e)
        }
        None => match comp.work_area {
            Some((a, b)) => {
                let s = ((a.0.to_f64() * fps).round() as usize).min(comp_frames.saturating_sub(1));
                let e = ((b.0.to_f64() * fps).round() as usize).clamp(s + 1, comp_frames);
                (s, e)
            }
            None => (0, comp_frames),
        },
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, serde::Serialize, serde::Deserialize)]
pub enum WhenDone {
    #[default]
    Nothing,
    MakeANoise,
    OpenFolder,
}

/// Where the completion sound lives, if it is there at all: beside the
/// executable first (a shipped build's own copy), then the application's data
/// directory (a user's own). `None` when neither exists — the hook is silent
/// rather than faulty when no sound has been supplied.
pub fn done_sound_path() -> Option<PathBuf> {
    let beside_exe = std::env::current_exe().ok().and_then(|exe| {
        exe.parent()
            .map(|dir| dir.join("sounds").join(lumit_project::EXPORT_DONE_SOUND))
    });
    [beside_exe, lumit_project::export_done_sound_path()]
        .into_iter()
        .flatten()
        .find(|p| p.is_file())
}

/// Play the completion sound, if there is one. Answers whether there was a
/// sound to play, and is silent — never an error — when the file is absent,
/// cannot be decoded, or there is no audio device to play it on: a missing
/// ding must never make a finished export look failed.
///
/// Returns at once. Everything happens on a thread of its own, engine
/// included: the audio device's stream handle cannot cross threads, so it is
/// born and dies on the one that keeps it alive for the sound's length.
pub fn play_done_sound() -> bool {
    let Some(path) = done_sound_path() else {
        return false;
    };
    std::thread::spawn(move || {
        let Ok(engine) = lumit_audio::AudioEngine::new() else {
            return;
        };
        let Ok(buffer) = lumit_media::audio::decode_all(&path, engine.device_rate()) else {
            return;
        };
        // A ding, not a track: ten seconds is generous and stops a wrongly
        // supplied file from holding a thread open all afternoon.
        let seconds = buffer.duration_seconds().clamp(0.0, 10.0);
        engine.load(Arc::new(buffer));
        engine.play();
        std::thread::sleep(std::time::Duration::from_secs_f64(seconds + 0.25));
    });
    true
}

/// The pack stage: the finished display frame turned into the exact bytes the
/// encoder is fed (docs/06 §7.4).
///
/// In plain terms: the compositor's answer is one premultiplied,
/// display-encoded RGBA pixel per pixel, at whichever width the export asked
/// the renderer for — eight bits a channel or sixteen. What a file wants may be
/// narrower (no alpha) or differently related (straight alpha). This is where
/// that conversion happens, on the processor, once per frame, and it is pure —
/// which is why it is the one part of colour handling that can be tested
/// without a graphics card.
///
/// The depth is the *input type*, not a setting: `&[u8]` packs an eight-bit
/// file and `&[u16]` a sixteen-bit one, each channel little-endian (the byte
/// order the encoder seam expects). There is nowhere left to widen a signal
/// that was never deep, which is the point of it being typed.
/// [`pack_frame`] for the scene-linear float depths (docs/06 §7.4a): the same
/// channel and alpha decisions, on numbers that are already what the file will
/// hold.
///
/// **No colour transform.** The integer path converts because it is writing a
/// picture into a space a screen will read it in; this is writing the scene,
/// which has no destination space to be converted to. An OpenEXR that had a
/// transfer curve applied would be the one thing the format exists to avoid.
///
/// **No clamp either**, except on alpha, which is coverage and genuinely runs
/// nought to one. The un-multiply divides colour back up and a premultiplied
/// pixel brighter than its own coverage is exactly what an additive blend
/// makes — at eight bits that has to be clipped, here it does not.
#[must_use]
pub fn pack_frame_f32(px: &[f32], channels: Channels, alpha: AlphaMode) -> Vec<u8> {
    let straight = channels == Channels::RgbAlpha && alpha == AlphaMode::Straight;
    let opaque = channels == Channels::Rgb;
    let mut out = Vec::with_capacity(px.len() * 4);
    for chunk in px.chunks_exact(4) {
        let a = chunk[3];
        let mut rgba = [chunk[0], chunk[1], chunk[2], chunk[3]];
        if opaque {
            rgba[3] = 1.0;
        } else if straight && a > 0.0 {
            for c in &mut rgba[..3] {
                *c /= a;
            }
        } else if straight {
            // No coverage: no colour to recover. Zero rather than a division
            // that has no answer.
            rgba[..3].fill(0.0);
        }
        for c in rgba {
            out.extend_from_slice(&c.to_le_bytes());
        }
    }
    out
}

/// [`lumit_core::pixels::letterbox_resize`] for scene-linear floats.
///
/// The integer resize is generic over a `Channel`, which is normalised-integer
/// shaped — it counts to a maximum and rounds — so a float frame cannot ride
/// it. Bilinear, the same filter the `Fast` resample uses, and nothing is
/// clamped on the way through.
#[must_use]
pub fn letterbox_resize_f32(
    px: &[f32],
    src_w: u32,
    src_h: u32,
    dst_w: u32,
    dst_h: u32,
) -> Vec<f32> {
    let (fit_w, fit_h, off_x, off_y) = lumit_core::pixels::fit_contain(src_w, src_h, dst_w, dst_h);
    let (sw, sh) = (src_w.max(1) as usize, src_h.max(1) as usize);
    let mut out = vec![0.0f32; (dst_w as usize) * (dst_h as usize) * 4];
    for y in 0..fit_h as usize {
        // The source row this output row sits on, in continuous coordinates.
        let sy = ((y as f64 + 0.5) * f64::from(src_h) / f64::from(fit_h.max(1)) - 0.5)
            .clamp(0.0, (sh - 1) as f64);
        let (y0, fy) = (sy.floor() as usize, sy - sy.floor());
        let y1 = (y0 + 1).min(sh - 1);
        for x in 0..fit_w as usize {
            let sx = ((x as f64 + 0.5) * f64::from(src_w) / f64::from(fit_w.max(1)) - 0.5)
                .clamp(0.0, (sw - 1) as f64);
            let (x0, fx) = (sx.floor() as usize, sx - sx.floor());
            let x1 = (x0 + 1).min(sw - 1);
            let at = |px_i: usize, py: usize, c: usize| -> f64 {
                f64::from(px.get((py * sw + px_i) * 4 + c).copied().unwrap_or(0.0))
            };
            let to = ((y + off_y as usize) * dst_w as usize + x + off_x as usize) * 4;
            for c in 0..4 {
                let top = at(x0, y0, c) * (1.0 - fx) + at(x1, y0, c) * fx;
                let bot = at(x0, y1, c) * (1.0 - fx) + at(x1, y1, c) * fx;
                if let Some(slot) = out.get_mut(to + c) {
                    *slot = (top * (1.0 - fy) + bot * fy) as f32;
                }
            }
        }
    }
    out
}

pub fn pack_frame<C: lumit_core::pixels::Channel>(
    px: &[C],
    channels: Channels,
    alpha: AlphaMode,
    colour: Option<&ColourTransform>,
) -> Vec<u8> {
    let straight = channels == Channels::RgbAlpha && alpha == AlphaMode::Straight;
    let opaque = channels == Channels::Rgb;
    let mut out = Vec::with_capacity(px.len() * C::BYTES);
    // No transform and no division, which is nearly every export: nothing
    // to work out a pixel at a time. The frame goes out in one copy and an
    // opaque file has its alpha written over afterwards. The loop below
    // took most of a 4K frame's time to give the same bytes.
    if colour.is_none() && !straight {
        let whole = px.len() - px.len() % 4;
        C::write_all_le(&px[..whole], &mut out);
        if opaque {
            let mut full = Vec::with_capacity(C::BYTES);
            C::FULL.write_le(&mut full);
            for pixel in out.chunks_exact_mut(4 * C::BYTES) {
                if let Some(a) = pixel.get_mut(3 * C::BYTES..) {
                    a.copy_from_slice(&full);
                }
            }
        }
        return out;
    }
    for chunk in px.chunks_exact(4) {
        let a = chunk[3].to_f64();
        let mut rgba = [chunk[0], chunk[1], chunk[2], chunk[3]];
        // The colour transform, where one is asked for. A transfer curve is
        // per-channel and non-linear, so it must see *straight* colour: divide
        // the coverage out, convert, put it back. With no transform this loop
        // is untouched, so an export that names today's space is byte-for-byte
        // the export it always was.
        if let (Some(t), true) = (colour, a > 0.0) {
            let inv = 1.0 / a;
            let done = t.apply([
                rgba[0].to_f64() * inv,
                rgba[1].to_f64() * inv,
                rgba[2].to_f64() * inv,
            ]);
            for (c, v) in rgba[..3].iter_mut().zip(done) {
                *c = C::from_f64(v * a);
            }
        }
        if opaque {
            rgba[3] = C::FULL;
        } else if straight && a > 0.0 && a < C::SCALE {
            // Un-multiply: colour back to full strength wherever there is any
            // coverage. Rounded, and clamped because a premultiplied pixel
            // whose colour exceeds its own coverage (an additive blend can
            // make one) would divide past full scale.
            for c in &mut rgba[..3] {
                *c = C::from_f64(c.to_f64() * C::SCALE / a);
            }
        } else if straight && a == 0.0 {
            // No coverage: no colour to recover. Zero rather than a division
            // that has no answer.
            rgba[..3].fill(C::from_f64(0.0));
        }
        for c in rgba {
            c.write_le(&mut out);
        }
    }
    out
}

/// The crop an export actually applies, from the dialog's two faces: the
/// explicit `T · L · B · R`, or the Viewer's region of interest when *use
/// region of interest* is ticked and a region is set.
///
/// The region wins when it is asked for and exists; otherwise the typed crop
/// stands. A region that is not four finite, increasing fractions is no
/// region, and answers the typed crop rather than nothing.
pub fn crop_for(
    explicit: Crop,
    use_region: bool,
    region: Option<[f64; 4]>,
    w: u32,
    h: u32,
) -> Crop {
    match (use_region, region) {
        (true, Some(r)) => {
            let from_region = Crop::from_region(r, w, h);
            if from_region.is_none() {
                explicit
            } else {
                from_region
            }
        }
        _ => explicit,
    }
}

/// Everything one queued export needs beyond the document snapshot: the
/// format, resolved output size, rates, range, what the picture carries and
/// what happens when it finishes.
///
/// Every field carries `serde`'s default when a stored preset does not name it
/// (`#[serde(default)]`), so a preset saved by an older Lumit still loads and
/// simply takes today's default for whatever it had never heard of.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct ExportSpec {
    pub format: ExportFormat,
    /// The delivery frame; None = the composition's own size, exactly as
    /// `fps: None` means the composition's own rate.
    pub target: Option<(u32, u32)>,
    /// The video bitrate: worked out from the size and rate, or the number
    /// that was typed. Meaningless — and unread — for the lossless formats.
    pub bitrate: Bitrate,
    pub rate_control: RateControl,
    /// Output frame rate; None = the composition's own. A different
    /// rate resamples by nearest comp frame — the honest thing without optical
    /// flow in the export path — and the file is stamped with the chosen rate.
    pub fps: Option<f64>,
    /// The export range in comp frames, end exclusive; None = the work area
    /// when one is set, else the whole comp (the standing behaviour).
    pub range: Option<(usize, usize)>,
    pub include_audio: bool,
    pub audio_bit_rate: i64,
    /// The rate the mix is resampled to and the file is written at, in Hz.
    /// Every source is decoded straight to this rate through the same
    /// resampler the preview mix uses, so no second sampling step exists to
    /// disagree with the first.
    pub audio_rate: u32,
    /// Bits per written sample. Meaningful only where the format has samples
    /// to give a width to ([`format::FormatCaps::audio_depths`]).
    pub audio_depth: AudioDepth,
    /// One channel or two. Mono folds the comp's stereo mix down; the law is
    /// stated on [`lumit_audio::mix::downmix_to_mono`].
    pub audio_layout: AudioLayout,
    pub depth: BitDepth,
    pub channels: Channels,
    pub alpha: AlphaMode,
    pub colour_space: ColourSpace,
    /// Which filter the resize samples with when the delivered frame is not
    /// the cropped comp's own size. Unread when no resize happens.
    pub resample: lumit_core::pixels::Resample,
    /// Pixels taken off each edge on the way out, already resolved from the
    /// region of interest where that was asked for ([`crop_for`]).
    pub crop: Crop,
    pub metadata: lumit_media::encode::Metadata,
    pub render: RenderOptions,
    pub when_done: WhenDone,
    /// Dither, palette and plays. Unread by every format but GIF.
    pub gif: lumit_media::encode::gif::GifOptions,
    pub captions: captions::CaptionsOut,
    /// The loudness the sound is made to, or None for the mix as it stands.
    pub loudness: Option<format::ExportLoudness>,
    pub stems: bool,
    pub also: Vec<outputs::AlsoWrite>,
}

/// A chosen output rate as the exact rational the encoder is stamped with:
/// thousandths, reduced — 29.97 → 2997/100, 60 → 60/1. Millihertz is finer
/// than any delivery rate needs and keeps the arithmetic in integers.
pub fn fps_rational(fps: f64) -> (i32, i32) {
    let clamped = fps.clamp(1.0, 1000.0);
    let mut num = (clamped * 1000.0).round() as i64;
    let mut den = 1000i64;
    let gcd = {
        let (mut a, mut b) = (num, den);
        while b != 0 {
            (a, b) = (b, a % b);
        }
        a.max(1)
    };
    num /= gcd;
    den /= gcd;
    (num as i32, den as i32)
}

pub struct QueuedExport {
    pub doc: Arc<Document>,
    pub comp_id: Uuid,
    pub items: HashMap<Uuid, ItemInfo>,
    pub audio: Vec<AudioJob>,
    pub out_path: PathBuf,
    pub spec: ExportSpec,
}

pub fn start(
    doc: Arc<Document>,
    comp_id: Uuid,
    audio: Vec<AudioJob>,
    out_path: PathBuf,
    spec: ExportSpec,
) -> ExportHandle {
    let (tx, events) = channel();
    let cancel = Arc::new(AtomicBool::new(false));
    let flag = cancel.clone();
    #[cfg(not(target_arch = "wasm32"))]
    let control = Arc::new(resume::Control::default());
    #[cfg(not(target_arch = "wasm32"))]
    let edits = control.clone();
    held::set(false);
    std::thread::spawn(move || {
        crate::model::stop_reads_with(Arc::clone(&flag));
        let stopped = Arc::clone(&flag);
        let _stop = crate::cancel::Scope::when(Box::new(move || stopped.load(Ordering::Relaxed)));
        if let Some(dir) = out_path.parent() {
            let _ = lumit_ingress::files::create_dir_all(dir);
        }
        #[cfg(not(target_arch = "wasm32"))]
        if spec.format.resumable() {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                resume::run(doc, comp_id, audio, &out_path, &spec, &tx, &flag, &edits)
            }))
            .unwrap_or_else(|_| Err("the export stopped unexpectedly".into()));
            let _ = tx.send(match result {
                Ok(()) => ExportEvent::Done(out_path),
                Err(message) => ExportEvent::Failed(message),
            });
            return;
        }
        let opened = AtomicBool::new(false);
        let mut sidecars = Vec::new();
        let mut beside = Vec::new();
        let stop = || flag.load(Ordering::Relaxed);
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            captions::write_files(&doc, comp_id, &out_path, &spec, &stop)
                .map(|written| sidecars = written)
                .and_then(|()| {
                    sound_only::write_stems(&doc, comp_id, &audio, &out_path, &spec, &flag)
                })
                .map(|stems| sidecars.extend(stems))
                .and_then(|()| {
                    deliver::run(
                        &doc,
                        comp_id,
                        &audio,
                        &out_path,
                        &spec,
                        &tx,
                        &flag,
                        &opened,
                        &mut beside,
                        #[cfg(not(target_arch = "wasm32"))]
                        None,
                    )
                })
        }))
        .unwrap_or_else(|_| Err("the export stopped unexpectedly".into()));
        // No half files, but only a file this export began. One that failed
        // before it opened anything has written nothing, and an image
        // sequence never writes to the name it was given, so whatever is
        // there under that name was there before and is somebody's.
        let unfinished = || {
            if opened.load(Ordering::Relaxed) {
                let _ = std::fs::remove_file(&out_path);
            }
            for file in sidecars.iter().chain(&beside) {
                let _ = std::fs::remove_file(file);
            }
        };
        let _ = match result {
            Ok(()) if flag.load(Ordering::Relaxed) => {
                unfinished();
                tx.send(ExportEvent::Failed("cancelled".into()))
            }
            Ok(()) => tx.send(ExportEvent::Done(out_path)),
            Err(e) => {
                unfinished();
                tx.send(ExportEvent::Failed(e))
            }
        };
    });
    ExportHandle {
        events,
        cancel,
        #[cfg(not(target_arch = "wasm32"))]
        control,
    }
}

mod sink;

/// Coverage bytes → white RGBA whose alpha is the coverage (the layer-mask
/// texture format the compositor samples).
pub fn mask_rgba(coverage: &[u8]) -> Vec<u8> {
    coverage.iter().flat_map(|c| [255, 255, 255, *c]).collect()
}

/// CameraPose (core model) -> GPU camera matrix: the single conversion both
/// the preview and the export path share, so they cannot disagree.
pub fn camera_mat(comp_w: u32, comp_h: u32, pose: lumit_core::model::CameraPose) -> glam::Mat4 {
    lumit_gpu::composite::camera_matrix(
        comp_w as f32,
        comp_h as f32,
        pose.zoom as f32,
        (
            pose.position.0 as f32,
            pose.position.1 as f32,
            pose.position.2 as f32,
        ),
        (
            pose.rotation_deg.0 as f32,
            pose.rotation_deg.1 as f32,
            pose.rotation_deg.2 as f32,
        ),
    )
}

/// Collect the ItemInfo map from probed media (cheap — it only reads the
/// frontend's probe cache, never touches disk). `slate_size` is the exported
/// comp's dimensions, used to size the missing-footage slate exactly as the
/// preview does.
pub fn item_infos(
    doc: &Document,
    probes: &dyn crate::source::SourceProbes,
    slate_size: (u32, u32),
) -> HashMap<Uuid, ItemInfo> {
    let mut map = HashMap::new();
    for item in &doc.items {
        let ProjectItem::Footage(f) = item else {
            continue;
        };
        let probe = probes.probe(f.id);
        if let Some((fps, _w, _h, frames)) = probe.video() {
            map.insert(
                f.id,
                ItemInfo {
                    source: lumit_media::sequence::MediaSource {
                        path: PathBuf::from(&f.media.absolute_path),
                        sequence_fps: f.sequence_fps(),
                        source_layer: f.file_layer(),
                        render_pass: f.interpretation.render_pass.clone(),
                        interpret: crate::source::interpretation(f),
                        stamp: None,
                    },
                    fps,
                    frames,
                    missing: None,
                },
            );
        } else if probe.slates() {
            // Missing/unreadable media is carried, not skipped, so export
            // renders the same slate the Viewer shows. Audio-only and
            // unprobed items are simply absent: no picture, and — crucially —
            // no slate over a perfectly healthy sound file.
            map.insert(
                f.id,
                ItemInfo {
                    source: lumit_media::sequence::MediaSource {
                        path: PathBuf::from(&f.media.absolute_path),
                        sequence_fps: f.sequence_fps(),
                        source_layer: f.file_layer(),
                        render_pass: f.interpretation.render_pass.clone(),
                        interpret: crate::source::interpretation(f),
                        stamp: None,
                    },
                    fps: 1.0,
                    frames: 1,
                    missing: Some(slate_size),
                },
            );
        }
    }
    map
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests;
