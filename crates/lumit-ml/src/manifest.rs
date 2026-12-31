//! `addon.json`: what an addon says it is, what files it carries, and which
//! tensors the engine feeds its model (docs/impl/addons.md §4).
//!
//! The same object is the catalogue entry and the installed manifest, so an
//! install copies the text into the folder unchanged and the parser here is
//! the only thing that ever judges it.
//!
//! # Thread role and contract
//!
//! Pure parsing. No IO, no threads, no interior mutability: the text arrives
//! borrowed and a [`Manifest`] goes back (14-ENGINEERING-RULES §1.1). Nothing
//! in a manifest is executed, and nothing in it is trusted until [`parse`] has
//! said so: it arrives over the network, so every file name it carries is
//! checked to be a plain name before anything opens it.

use std::{collections::BTreeMap, fmt};

use serde::{Deserialize, Serialize};

use crate::error::MlError;

pub mod deep_filter;

/// The manifest format this build reads. A higher one is refused rather than
/// guessed at.
pub const FORMAT: u32 = 2;

/// The longest an addon id may be. It is also a folder name, so it stays
/// short enough to sit inside a path with room to spare.
pub const ID_MAX: usize = 64;

/// The platform key this build looks for, checked before `any`.
pub const CURRENT_PLATFORM: &str = if cfg!(windows) {
    "windows-x86_64"
} else if cfg!(target_os = "macos") {
    if cfg!(target_arch = "aarch64") {
        "macos-aarch64"
    } else {
        "macos-x86_64"
    }
} else {
    "linux-x86_64"
};

/// Every platform key a manifest may name. Anything else is a typo or a
/// platform this build knows nothing about, and either way it is refused.
const PLATFORM_KEYS: [&str; 5] = [
    "windows-x86_64",
    "macos-aarch64",
    "macos-x86_64",
    "linux-x86_64",
    "any",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// ONNX Runtime and its provider libraries. Exactly one may be installed.
    Runtime,
    Model,
    Program,
}

/// What a pack does. This is what Lumit's code binds to; the architecture is
/// only how the tensors are named.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Task {
    Synthesis,
    Depth,
    Matte,
    Segmentation,
    Speech,
    Alignment,
    Diarization,
    Voice,
}

impl fmt::Display for Task {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Task::Synthesis => "synthesis",
            Task::Depth => "depth",
            Task::Matte => "matte",
            Task::Segmentation => "segmentation",
            Task::Speech => "speech",
            Task::Diarization => "diarization",
            Task::Alignment => "alignment",
            Task::Voice => "voice",
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Unpack {
    File,
    /// The download is a zip, and only the named entries are taken out of it.
    Zip,
    /// The download is a gzipped tar, and only the named entries are taken
    /// out of it.
    #[serde(rename = "tar.gz")]
    TarGz,
    Folder,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Download {
    /// Where the catalogue says the bytes are. Read by the download side,
    /// never by the engine.
    pub url: String,
    /// The digest the file is verified against before the engine sees it, and
    /// the model's identity in every key a result is filed under (§7).
    pub sha256: String,
    /// The size in bytes, checked with the digest and again on every scan.
    pub size: u64,
    pub unpack: Unpack,
    /// The file name inside the addon folder, for `unpack: file`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub dest: String,
    /// Path inside the archive to file name inside the addon folder, for
    /// `unpack: zip` and `unpack: tar.gz`. Only these entries are taken.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub entries: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Platform {
    /// Unpacked in the order written, so a later entry may overwrite an
    /// earlier one deliberately.
    pub downloads: Vec<Download>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cuda: Option<Acceleration>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub installed_bytes: Option<u64>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub runs: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Acceleration {
    pub downloads: Vec<Download>,
    pub installed_bytes: u64,
    pub licence_url: String,
    #[serde(default)]
    pub enabled: bool,
}

impl Platform {
    pub(crate) fn active(&self) -> impl Iterator<Item = &Download> {
        self.downloads.iter().chain(
            self.cuda
                .iter()
                .filter(|c| c.enabled)
                .flat_map(|c| &c.downloads),
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DepthKind {
    /// Larger is nearer, with no unit and no zero. What Depth Anything emits.
    #[default]
    InverseRelative,
    /// Larger is further, in whatever unit the model was trained on.
    Metric,
    /// Larger is further, and the plane is read as one over it, so a near
    /// thing is spread out the way Depth Anything V2 spreads it. What Depth
    /// Anything 3 emits.
    Distance,
}

/// The mean and standard deviation a model's input is normalised by, after
/// the picture has been scaled to 0..1.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Normalise {
    /// Subtracted, per channel, red first.
    pub mean: [f32; 3],
    /// Divided by, per channel, red first.
    pub std: [f32; 3],
}

/// What almost every vision model trained on ImageNet expects.
pub const IMAGENET: Normalise = Normalise {
    mean: [0.485, 0.456, 0.406],
    std: [0.229, 0.224, 0.225],
};

impl Default for Normalise {
    fn default() -> Self {
        IMAGENET
    }
}

/// RIFE: two frames and a phase in, one frame out (§4).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Rife {
    pub file: String,
    /// The earlier frame, `[1, 3, H, W]` RGB 0..1.
    pub img0: String,
    /// The later frame, the same shape.
    pub img1: String,
    /// Where between them to land, `[1]`.
    pub timestep: String,
    /// The synthesised frame, `[1, 3, H, W]`.
    pub output: String,
    /// Height and width are padded up to a multiple of this before the run.
    pub multiple: u32,
}

impl Default for Rife {
    fn default() -> Self {
        Rife {
            file: String::new(),
            img0: "img0".into(),
            img1: "img1".into(),
            timestep: "timestep".into(),
            output: "output".into(),
            multiple: 32,
        }
    }
}

/// Depth Anything: one frame in, one plane of depth out (§4). Depth Anything
/// 3 uses the same names, but takes the frame as `[1, 1, 3, h, w]`, a batch of
/// one view.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DepthAnything {
    pub file: String,
    /// The frame, `[1, 3, h, w]`, normalised.
    pub input: String,
    /// The plane, `[1, h, w]`.
    pub output: String,
    /// The long side is resized to this before the run.
    pub size: u32,
    /// Both sides are then rounded to a multiple of this.
    pub multiple: u32,
    #[serde(flatten)]
    pub normalise: Normalise,
    pub output_kind: DepthKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fixed: Option<[u32; 2]>,
}

impl Default for DepthAnything {
    fn default() -> Self {
        DepthAnything {
            file: String::new(),
            input: "pixel_values".into(),
            output: "predicted_depth".into(),
            size: 518,
            multiple: 14,
            normalise: IMAGENET,
            output_kind: DepthKind::InverseRelative,
            fixed: None,
        }
    }
}

/// Robust Video Matting: a sequence, with its own state carried frame to
/// frame (§4, and §13's warning that this one is not a set of frames).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Rvm {
    pub file: String,
    /// The frame, `[1, 3, H, W]` 0..1.
    pub src: String,
    /// The four recurrent state inputs, zeros on the first frame.
    pub state_in: [String; 4],
    /// The four recurrent state outputs, fed back on the next frame.
    pub state_out: [String; 4],
    /// How far the model downsamples internally, `[1]`.
    pub downsample: String,
    /// The subject with its background removed, `[1, 3, H, W]`.
    pub foreground: String,
    /// Coverage, `[1, 1, H, W]`.
    pub matte: String,
}

impl Default for Rvm {
    fn default() -> Self {
        Rvm {
            file: String::new(),
            src: "src".into(),
            state_in: ["r1i".into(), "r2i".into(), "r3i".into(), "r4i".into()],
            state_out: ["r1o".into(), "r2o".into(), "r3o".into(), "r4o".into()],
            downsample: "downsample_ratio".into(),
            foreground: "fgr".into(),
            matte: "pha".into(),
        }
    }
}

/// BiRefNet: one square frame in, one plane of logits out (§4).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Birefnet {
    pub file: String,
    /// The frame, `[1, 3, size, size]`, normalised.
    pub input: String,
    /// Logits, `[1, 1, size, size]`; a sigmoid turns them into coverage.
    pub output: String,
    /// The square the frame is resized to.
    pub size: u32,
    #[serde(flatten)]
    pub normalise: Normalise,
}

impl Default for Birefnet {
    fn default() -> Self {
        Birefnet {
            file: String::new(),
            input: "input_image".into(),
            output: "output_image".into(),
            size: 1024,
            normalise: IMAGENET,
        }
    }
}

/// SAM 2: an encoder run once on the frame, then a decoder run per prompt
/// (§4, and §13's warning that the decoder wants all three encoder outputs).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Sam2 {
    pub encoder: String,
    pub decoder: String,
    /// The frame the encoder takes, `[1, 3, size, size]`, normalised.
    pub image: String,
    /// The embedding it makes, `[1, 256, 64, 64]`.
    pub embed: String,
    /// The two finer feature maps the decoder also wants.
    pub high_res: [String; 2],
    /// The prompt's points, `[1, N, 2]`, in the resized frame's pixels.
    pub point_coords: String,
    /// One label per point: 1 for the subject, 0 against it.
    pub point_labels: String,
    /// A matte fed back in, `[1, 1, 256, 256]`.
    pub mask_input: String,
    /// Whether that matte means anything, `[1]`.
    pub has_mask_input: String,
    /// Three candidate mattes as logits, `[1, 3, 256, 256]`.
    pub masks: String,
    /// How good the model thinks each of the three is, `[1, 3]`.
    pub iou: String,
    pub size: u32,
    #[serde(flatten)]
    pub normalise: Normalise,
}

impl Default for Sam2 {
    fn default() -> Self {
        Sam2 {
            encoder: String::new(),
            decoder: String::new(),
            image: "image".into(),
            embed: "image_embed".into(),
            high_res: ["high_res_feats_0".into(), "high_res_feats_1".into()],
            point_coords: "point_coords".into(),
            point_labels: "point_labels".into(),
            mask_input: "mask_input".into(),
            has_mask_input: "has_mask_input".into(),
            masks: "masks".into(),
            iou: "iou_predictions".into(),
            size: 1024,
            normalise: IMAGENET,
        }
    }
}

/// Whisper: an encoder run once per window of speech, then a decoder run once
/// per word piece, with its cache carried from one step to the next (§4).
///
/// The pack also carries the files that say how to read the model: the
/// tokenizer, the generation settings and the model's own shape. Two smaller
/// models may ride along, one that hears where speech is and one that tells
/// voices apart.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Whisper {
    pub encoder: String,
    /// The merged decoder `.onnx` file, the one with and without a cache.
    pub decoder: String,
    /// `tokenizer.json`: the word pieces and the special tokens.
    pub tokenizer: String,
    /// `generation_config.json`: the languages, the tasks, the tokens never
    /// to write, and the heads that line words up with time.
    pub generation: String,
    /// `config.json`: how many layers and heads, and how many mel bands.
    pub config: String,
    /// Whether the model writes other languages in English well. A model
    /// trained only to transcribe says false, and Lumit then does not offer
    /// it.
    pub translates: bool,
    /// Silero VAD, which says where speech is. Without it every stretch of
    /// sound counts as speech.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vad: Option<String>,
    /// The log-mel spectrogram, `[1, mels, 3000]`.
    pub features: String,
    /// What the encoder hands the decoder, `[1, 1500, width]`.
    pub hidden: String,
    /// The word pieces so far, `[1, n]` int64.
    pub input_ids: String,
    /// The encoder's output, as the decoder names it.
    pub encoder_states: String,
    /// Whether the cache is being read, `[1]` bool.
    pub use_cache: String,
    /// The cache going in, `<past>.<layer>.decoder.key` and so on.
    pub past: String,
    /// The cache coming out, `<present>.<layer>.decoder.key` and so on.
    pub present: String,
    /// The next word piece's scores, `[1, n, vocabulary]`.
    pub logits: String,
    /// Where each piece looked in the sound, `<name>.<layer>`,
    /// `[1, heads, n, 1500]`.
    pub cross_attentions: String,
    /// Silero's 576 samples in.
    pub vad_input: String,
    /// Silero's state in, `[2, 1, 128]`.
    pub vad_state: String,
    /// Silero's sample rate, an int64 scalar.
    pub vad_rate: String,
    /// Silero's speech probability out, `[1, 1]`.
    pub vad_output: String,
    /// Silero's state out, fed back on the next chunk.
    pub vad_state_out: String,
}

impl Default for Whisper {
    fn default() -> Self {
        Whisper {
            encoder: String::new(),
            decoder: String::new(),
            tokenizer: "tokenizer.json".into(),
            generation: "generation_config.json".into(),
            config: "config.json".into(),
            translates: true,
            vad: None,
            features: "input_features".into(),
            hidden: "last_hidden_state".into(),
            input_ids: "input_ids".into(),
            encoder_states: "encoder_hidden_states".into(),
            use_cache: "use_cache_branch".into(),
            past: "past_key_values".into(),
            present: "present".into(),
            logits: "logits".into(),
            cross_attentions: "cross_attentions".into(),
            vad_input: "input".into(),
            vad_state: "state".into(),
            vad_rate: "sr".into(),
            vad_output: "output".into(),
            vad_state_out: "stateN".into(),
        }
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CohereWeights {
    #[default]
    Q4,
    Int8,
}

impl CohereWeights {
    pub(crate) fn graphs(self) -> [&'static str; 2] {
        match self {
            Self::Q4 => ["encoder_model_q4.onnx", "decoder_model_merged_q4.onnx"],
            Self::Int8 => ["encoder_model_int8.onnx", "decoder_model_merged_int8.onnx"],
        }
    }
}

/// The family whose tensor contract the engine speaks, and the names it
/// speaks it with. A re-export of the same architecture under different
/// tensor names is a catalogue edit, not a Lumit release.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "arch", rename_all = "kebab-case")]
pub enum Arch {
    Rife(Rife),
    DepthAnything(DepthAnything),
    /// Depth, Depth Anything 3.
    #[serde(rename = "depth-anything-3")]
    DepthAnything3(DepthAnything),
    DepthPro(DepthAnything),
    Rvm(Rvm),
    Birefnet(Birefnet),
    Sam2(Sam2),
    /// Speech, Whisper. Boxed, because it names far more than the others.
    Whisper(Box<Whisper>),
    Cohere {
        nano: bool,
        #[serde(default)]
        weights: CohereWeights,
    },
    GigaAm,
    Parakeet,
    Nemotron,
    Diarization,
    QwenLarge,
    QwenSmall,
    QwenAlign,
    OmniAlign,
    DeepFilter(deep_filter::DeepFilter),
}

impl Arch {
    /// The one task this family does. A manifest whose `task` says otherwise
    /// is refused, so `task` can never point the engine at the wrong code.
    #[must_use]
    pub fn task(&self) -> Task {
        match self {
            Arch::Rife(_) => Task::Synthesis,
            Arch::DepthAnything(_) | Arch::DepthAnything3(_) | Arch::DepthPro(_) => Task::Depth,
            Arch::Rvm(_) | Arch::Birefnet(_) => Task::Matte,
            Arch::Sam2(_) => Task::Segmentation,
            Arch::Whisper(_)
            | Arch::Cohere { .. }
            | Arch::GigaAm
            | Arch::Parakeet
            | Arch::QwenLarge
            | Arch::QwenSmall => Task::Speech,
            Arch::Diarization => Task::Diarization,
            Arch::DeepFilter(_) => Task::Voice,
            Arch::Nemotron | Arch::QwenAlign | Arch::OmniAlign => Task::Alignment,
        }
    }

    #[must_use]
    pub fn files(&self) -> Vec<&str> {
        match self {
            Arch::Rife(m) => vec![m.file.as_str()],
            Arch::DepthAnything(m) | Arch::DepthAnything3(m) | Arch::DepthPro(m) => {
                vec![m.file.as_str()]
            }
            Arch::Rvm(m) => vec![m.file.as_str()],
            Arch::Birefnet(m) => vec![m.file.as_str()],
            Arch::Sam2(m) => vec![m.encoder.as_str(), m.decoder.as_str()],
            Arch::Diarization => vec![
                "diarization.onnx",
                "eres2net.onnx",
                "sr-corrnet.onnx",
                "features.bin",
            ],
            Arch::Nemotron => crate::speech::nemotron::FILES.to_vec(),
            Arch::Cohere { nano, weights } => {
                let mut files = weights.graphs().to_vec();
                files.extend(match weights {
                    CohereWeights::Q4 => [
                        "encoder_model_q4.onnx_data",
                        "decoder_model_merged_q4.onnx_data",
                    ],
                    CohereWeights::Int8 => [
                        "encoder_model_int8.onnx_data",
                        "decoder_model_merged_int8.onnx_data",
                    ],
                });
                files.extend(["tokenizer.json", "alignment_tokenizer.json"]);
                if !nano {
                    files.push("encoder_model_q4.onnx_data_1");
                }
                files
            }
            Arch::GigaAm => vec![
                "v4_ctc.fp16.onnx",
                "v4_ctc_vocab.txt",
                "v4_ctc_e2e_vocab.txt",
                "vad.onnx",
            ],
            Arch::OmniAlign => vec!["alignment.onnx", "vocab.json"],
            Arch::QwenAlign => vec![
                "encoder.onnx",
                "decoder.onnx",
                "pieces.json",
                "boundary.onnx",
            ],
            Arch::QwenLarge | Arch::QwenSmall => vec![
                "encoder.onnx",
                "decoder.onnx",
                "pieces.json",
                "silero_vad.onnx",
            ],
            Arch::Parakeet => vec![
                "encoder-model.int8.onnx",
                "decoder_joint-model.int8.onnx",
                "nemo128.onnx",
                "vocab.txt",
                "silero_vad.onnx",
            ],
            Arch::Whisper(m) => [
                Some(&m.encoder),
                Some(&m.decoder),
                Some(&m.tokenizer),
                Some(&m.generation),
                Some(&m.config),
                m.vad.as_ref(),
            ]
            .into_iter()
            .flatten()
            .map(String::as_str)
            .collect(),
            Arch::DeepFilter(m) => vec![m.enc.as_str(), m.erb_dec.as_str(), m.df_dec.as_str()],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Model {
    /// What the pack does, and what a control binds to.
    pub task: Task,
    #[serde(flatten)]
    pub arch: Arch,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Manifest {
    pub format: u32,
    /// `[a-z0-9-]+`, and the folder name.
    pub id: String,
    pub kind: Kind,
    pub name: String,
    pub version: String,
    #[serde(default)]
    pub summary: String,
    /// An SPDX expression, or a short name with [`Manifest::licence_url`]
    /// beside it. Both are shown.
    #[serde(default)]
    pub licence: String,
    #[serde(default)]
    pub licence_url: String,
    #[serde(default)]
    pub homepage: String,
    /// The download size the page shows, in bytes.
    #[serde(default)]
    pub size: u64,
    /// Addon ids this one needs; today always the runtime.
    #[serde(default)]
    pub requires: Vec<String>,
    pub platforms: BTreeMap<String, Platform>,
    /// The model block. Present for a pack, absent for the runtime.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<Model>,
}

impl Manifest {
    /// The downloads for this machine: the exact platform key if the manifest
    /// has one, then `any`.
    #[must_use]
    pub fn platform(&self) -> Option<&Platform> {
        self.platforms
            .get(CURRENT_PLATFORM)
            .or_else(|| self.platforms.get("any"))
    }

    #[must_use]
    pub fn download_size(&self) -> u64 {
        self.platform()
            .map_or(0, |platform| platform.active().map(|d| d.size).sum())
    }

    /// What the addon folder should hold once installed, with the size of
    /// each file that is a whole download. An archive entry's unpacked size is
    /// not in the manifest, so only its presence can be checked.
    #[must_use]
    pub fn expected(&self) -> Vec<(String, Option<u64>)> {
        let Some(platform) = self.platform() else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for download in platform.active() {
            match download.unpack {
                Unpack::File => out.push((download.dest.clone(), Some(download.size))),
                Unpack::Zip | Unpack::TarGz => out.extend(
                    download
                        .entries
                        .values()
                        .map(|dest| (dest.clone(), None::<u64>)),
                ),
                Unpack::Folder => out.push((platform.runs.clone(), None)),
            }
        }
        out
    }

    #[must_use]
    pub fn task(&self) -> Option<Task> {
        self.model.as_ref().map(|model| model.task)
    }
}

/// Read an `addon.json` and judge it whole (§4). Every rule the format has is
/// here, and nothing downstream re-checks any of them.
///
/// # Errors
///
/// [`MlError::Invalid`] with a sentence naming what was wrong, for every way
/// a manifest can be one Lumit will not install.
pub fn parse(text: &str) -> Result<Manifest, MlError> {
    let manifest: Manifest =
        serde_json::from_str(text).map_err(|e| MlError::Invalid(e.to_string()))?;

    if manifest.format > FORMAT {
        return Err(MlError::Invalid(format!(
            "this addon needs a newer build of Lumit: it is format {}, and this build reads {FORMAT}",
            manifest.format
        )));
    }
    if manifest.format == 0 {
        return Err(MlError::Invalid("the manifest has no format".into()));
    }
    if !is_id(&manifest.id) {
        return Err(MlError::Invalid(format!(
            "\"{}\" is not an addon id: lower-case letters, digits and hyphens, at most {ID_MAX} of them",
            manifest.id
        )));
    }
    if manifest.name.trim().is_empty() {
        return Err(MlError::Invalid("the addon has no name".into()));
    }
    for id in &manifest.requires {
        if !is_id(id) {
            return Err(MlError::Invalid(format!("\"{id}\" is not an addon id")));
        }
    }

    if manifest.platforms.is_empty() {
        return Err(MlError::Invalid(
            "the manifest lists nothing to download".into(),
        ));
    }
    for (key, platform) in &manifest.platforms {
        if !PLATFORM_KEYS.contains(&key.as_str()) {
            return Err(MlError::Invalid(format!("\"{key}\" is not a platform")));
        }
        if platform.downloads.is_empty() {
            return Err(MlError::Invalid(format!(
                "the {key} block lists nothing to download"
            )));
        }
        for download in &platform.downloads {
            check_download(download)?;
        }
        let whole = matches!(&platform.downloads[..], [one] if one.unpack == Unpack::Folder);
        let folders = platform
            .downloads
            .iter()
            .any(|d| d.unpack == Unpack::Folder);
        let runs = platform.runs.split('/').all(is_plain_name);
        if match manifest.kind {
            Kind::Program => !(whole && runs),
            _ => folders || !platform.runs.is_empty(),
        } {
            return Err(MlError::Invalid(format!(
                "the {key} block does not say what the addon runs"
            )));
        }
        if let Some(cuda) = &platform.cuda {
            if manifest.kind != Kind::Runtime
                || manifest.id != crate::runtime::RUNTIME_ID
                || !matches!(key.as_str(), "windows-x86_64" | "linux-x86_64")
                || cuda.downloads.is_empty()
                || cuda.installed_bytes == 0
                || !cuda.licence_url.starts_with("https://")
            {
                return Err(MlError::Invalid("cuda".into()));
            }
            let mut names = std::collections::BTreeSet::new();
            for download in platform.downloads.iter().chain(&cuda.downloads) {
                check_download(download)?;
                for name in download
                    .entries
                    .values()
                    .chain(std::iter::once(&download.dest).filter(|s| !s.is_empty()))
                {
                    if !names.insert(name.to_ascii_lowercase()) {
                        return Err(MlError::Invalid(name.clone()));
                    }
                }
            }
        }
    }
    if manifest.platform().is_none() {
        return Err(MlError::Invalid(
            "this addon has nothing for this machine".into(),
        ));
    }

    match (manifest.kind, &manifest.model) {
        (Kind::Runtime | Kind::Program, Some(_)) => {
            return Err(MlError::Invalid("only a model pack carries a model".into()))
        }
        (Kind::Model, None) => {
            return Err(MlError::Invalid("a model pack needs a model block".into()))
        }
        (Kind::Model, Some(model)) => {
            if model.task != model.arch.task() {
                return Err(MlError::Invalid(format!(
                    "this pack says it does {}, and its architecture does {}",
                    model.task,
                    model.arch.task()
                )));
            }
            if matches!(
                model.arch,
                Arch::Cohere {
                    nano: false,
                    weights: CohereWeights::Int8
                }
            ) {
                return Err(MlError::Invalid("INT8 requires Cohere Nano".into()));
            }
            for file in model.arch.files() {
                if !is_plain_name(file) {
                    return Err(MlError::Invalid(format!(
                        "\"{file}\" is not a file name inside the addon"
                    )));
                }
            }
        }
        (Kind::Runtime | Kind::Program, None) => {}
    }

    Ok(manifest)
}

/// One download's own rules: it is verifiable, and everything it places is a
/// plain file name inside the addon folder.
fn check_download(download: &Download) -> Result<(), MlError> {
    if download.sha256.len() != 64 || !download.sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(MlError::Invalid(
            "a download without a SHA-256 cannot be verified".into(),
        ));
    }
    if download.size == 0 {
        return Err(MlError::Invalid("a download with no size".into()));
    }
    match download.unpack {
        Unpack::Folder => {}
        Unpack::File => {
            if !is_plain_name(&download.dest) {
                return Err(MlError::Invalid(format!(
                    "\"{}\" is not a file name inside the addon",
                    download.dest
                )));
            }
        }
        Unpack::Zip | Unpack::TarGz => {
            if download.entries.is_empty() {
                return Err(MlError::Invalid(
                    "an archive download that takes nothing out of the archive".into(),
                ));
            }
            for (inside, dest) in &download.entries {
                if inside.is_empty() {
                    return Err(MlError::Invalid("an archive entry with no path".into()));
                }
                if !is_plain_name(dest) {
                    return Err(MlError::Invalid(format!(
                        "\"{dest}\" is not a file name inside the addon"
                    )));
                }
            }
        }
    }
    Ok(())
}

/// Whether `id` is one: lower-case letters, digits and hyphens, and short
/// enough to be a folder name.
#[must_use]
pub fn is_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= ID_MAX
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// Whether `name` is a plain file name and not a path. A manifest arrives
/// over the network, and this is what stops one writing outside the addon's
/// own folder.
#[must_use]
pub(crate) fn is_plain_name(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && !name.contains(['/', '\\', ':'])
        && !name.starts_with(' ')
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests;
