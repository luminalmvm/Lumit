mod align;
mod boundaries;
mod config;
mod decode;
mod fbank;
mod features;
mod giga;
mod languages;
mod mel;
pub(crate) mod nemotron;
mod omni;
mod parakeet;
mod qwen;
mod recogniser;
pub mod resident;
pub mod routes;
mod run;
pub mod stages;
mod timing;
mod tokens;
mod vad;
mod voices;
mod whisper;

use resident::{Resident, Source};
use serde::{Deserialize, Serialize};

use crate::{
    error::MlError,
    manifest::{Arch, Task},
    runtime, store,
};

#[derive(Debug, Clone, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct Options {
    /// The language spoken, by code, or `None` to let the model tell from
    /// the first window of speech.
    pub language: Option<String>,
    pub translate: bool,
    pub speakers: Speakers,
    /// Words and names the speakers use, as the user typed them, separated
    /// by commas or new lines. Empty for none. Shown to the model ahead of
    /// every window, which is how Whisper learns a spelling.
    pub vocabulary: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum Speakers {
    #[default]
    Off,
    Detect,
    Count(u32),
}

#[derive(Debug)]
enum Engine {
    Whisper(Box<whisper::Whisper>),
    Qwen(Box<qwen::Model>),
    Parakeet(Box<parakeet::Parakeet>),
    Aligned(Box<recogniser::Recogniser>),
}

#[derive(Debug, Default)]
enum Active {
    #[default]
    Empty,
    Primary(Resident<Engine>),
    Russian(Resident<Box<recogniser::Recogniser>>),
    Timing(Box<timing::Timing>),
}

#[derive(Debug)]
pub struct Speech {
    primary: Source,
    timing: Option<Source>,
    russian: Option<Source>,
    active: Active,
    provider: Option<&'static str>,
    cacheable: bool,
    names: crate::manifest::Whisper,
    ear: vad::Ear,
    voices: Option<voices::Voices>,
    identity: [u8; 32],
    model: String,
    translates: bool,
}

#[derive(Debug)]
pub struct Run<'s> {
    speech: &'s mut Speech,
    cancel: Option<&'s std::sync::atomic::AtomicBool>,
    state: run::State,
    step: Option<stages::Step>,
}

impl Drop for Run<'_> {
    fn drop(&mut self) {
        if self.step.is_none() {
            self.speech.release();
        }
        self.speech.ear = vad::Ear::Loudness;
        self.speech.voices = None;
    }
}

pub struct Checkpoint {
    pub sample: u64,
    pub heard: Heard,
}

pub type Report<'a> = dyn FnMut(f64, Option<Checkpoint>) -> Result<(), MlError> + 'a;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Heard {
    /// The language spoken, by code, or empty when nothing was heard.
    pub language: String,
    /// Every word, in order, never overlapping.
    pub words: Vec<HeardWord>,
    /// Each stretch of one voice. Empty when speakers were not asked for.
    pub voices: Vec<Voice>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HeardWord {
    /// The word as written, punctuation included, without spaces round it.
    pub text: String,
    /// Seconds into the audio fed.
    pub start: f64,
    /// Seconds into the audio fed.
    pub end: f64,
    pub confidence: f32,
    /// Which of [`Heard::voices`] said it.
    pub voice: Option<usize>,
    pub paragraph: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Voice {
    /// Seconds into the audio fed.
    pub start: f64,
    /// Seconds into the audio fed.
    pub end: f64,
    /// Its fingerprint, of length one.
    pub embedding: Vec<f32>,
}

#[must_use]
pub fn pick(translate: bool) -> Option<store::Installed> {
    select(translate, "", "")
}

#[must_use]
pub fn select(translate: bool, language: &str, choice: &str) -> Option<store::Installed> {
    let packs = store::snapshot();
    packs
        .iter()
        .filter(|p| !p.broken)
        .filter_map(|p| {
            Some((
                preference(
                    &p.manifest.model.as_ref()?.arch,
                    translate,
                    language,
                    choice,
                )?,
                p,
            ))
        })
        .max_by_key(|(score, _)| *score)
        .map(|(_, p)| p.clone())
}

pub fn preference(arch: &Arch, translate: bool, language: &str, choice: &str) -> Option<u8> {
    if translate {
        return matches!(arch, Arch::Whisper(w) if w.translates).then_some(3);
    }
    if matches!(arch, Arch::Whisper(_))
        && matches!(choice, "" | "auto")
        && (language.is_empty() || routes::models(language).is_empty())
    {
        return Some(1);
    }
    routes::rank(arch, language, choice)
}

#[must_use]
pub fn supports_speakers(p: &store::Installed) -> bool {
    match p.manifest.model.as_ref().map(|m| &m.arch) {
        Some(Arch::Whisper(w)) => w.voices.is_some(),
        Some(
            Arch::Cohere { .. } | Arch::GigaAm | Arch::Parakeet | Arch::QwenLarge | Arch::QwenSmall,
        ) => true,
        _ => false,
    }
}

fn cyrillic(text: &str) -> bool {
    text.chars()
        .any(|c| ('А'..='я').contains(&c) || matches!(c, 'Ё' | 'ё'))
}

pub fn supports_alignment(language: &str) -> bool {
    recogniser::LANGUAGES.contains(&language)
        || parakeet::LANGUAGES.contains(&language)
        || matches!(
            language,
            "bn" | "he" | "hi" | "id" | "mr" | "tl" | "ta" | "te" | "th" | "tr"
        )
}

pub fn identity(pack: &store::Installed) -> [u8; 32] {
    identity_for(
        pack,
        routes::alignment("", None, pack).ok().flatten().as_ref(),
    )
}

pub fn identity_for(pack: &store::Installed, timing: Option<&store::Installed>) -> [u8; 32] {
    let mut key = store::identity(&pack.manifest);
    if let Some(alignment) = timing {
        for (byte, other) in key.iter_mut().zip(store::identity(&alignment.manifest)) {
            *byte ^= other;
        }
    }
    key
}

impl Speech {
    pub fn open(translate: bool) -> Result<Self, MlError> {
        Self::from_pack(&pick(translate).ok_or(MlError::PackMissing(Task::Speech))?)
    }

    pub fn from_pack(installed: &store::Installed) -> Result<Self, MlError> {
        let alignment = routes::alignment("", None, installed)?;
        Self::with_alignment(installed, alignment.as_ref())
    }

    pub fn with_alignment(
        installed: &store::Installed,
        alignment: Option<&store::Installed>,
    ) -> Result<Self, MlError> {
        let primary = Source::from_pack(installed)?;
        let arch = &primary.arch;
        if !matches!(
            arch,
            Arch::Whisper(_)
                | Arch::Cohere { .. }
                | Arch::GigaAm
                | Arch::Parakeet
                | Arch::QwenSmall
                | Arch::QwenLarge
        ) {
            return Err(MlError::PackUnreadable);
        }
        let names = match arch {
            Arch::Whisper(w) => w.as_ref().clone(),
            _ => crate::manifest::Whisper {
                vad: matches!(arch, Arch::Parakeet | Arch::QwenLarge | Arch::QwenSmall)
                    .then(|| "silero_vad.onnx".into()),
                voices: Some("3dspeaker_speech_eres2net_sv_en_voxceleb_16k.onnx".into()),
                translates: false,
                ..Default::default()
            },
        };
        Ok(Self {
            primary,
            timing: alignment.map(Source::from_pack).transpose()?,
            russian: None,
            active: Active::Empty,
            provider: None,
            cacheable: true,
            ear: vad::Ear::Loudness,
            voices: None,
            names: names.clone(),
            identity: identity_for(installed, alignment),
            model: format!("{} {}", installed.manifest.id, installed.manifest.version),
            translates: names.translates,
        })
    }

    fn release(&mut self) {
        if let Active::Timing(model) = &self.active {
            self.cacheable &= model.matches();
        }
        self.active = Active::Empty;
    }

    fn engine(&mut self) -> Result<&mut Engine, MlError> {
        if !matches!(self.active, Active::Primary(_)) {
            self.release();
            let arch = &self.primary.arch;
            let path = &self.primary.path;
            let engine = runtime::select(Some(arch), |device| {
                self.primary.load(device, || match arch {
                    Arch::Whisper(w) => Ok(Engine::Whisper(Box::new(whisper::Whisper::open(
                        path, w, device,
                    )?))),
                    Arch::QwenSmall | Arch::QwenLarge => Ok(Engine::Qwen(Box::new(
                        qwen::Model::open(path, device, arch)?,
                    ))),
                    Arch::Parakeet => Ok(Engine::Parakeet(Box::new(parakeet::Parakeet::open(
                        path, device,
                    )?))),
                    Arch::Cohere { weights, .. } => Ok(Engine::Aligned(Box::new(
                        recogniser::Recogniser::open(path, Some(*weights), device)?,
                    ))),
                    Arch::GigaAm => Ok(Engine::Aligned(Box::new(recogniser::Recogniser::open(
                        path, None, device,
                    )?))),
                    _ => Err(MlError::PackUnreadable),
                })
            })?;
            let provider = match &engine.model {
                Engine::Whisper(w) => w.provider(),
                Engine::Aligned(m) => m.provider(),
                Engine::Qwen(m) => m.device.name(),
                Engine::Parakeet(m) => m.provider(),
            };
            self.provider = Some(provider);
            self.cacheable &= provider == runtime::speech_provider(arch);
            self.active = Active::Primary(engine);
        }
        match &mut self.active {
            Active::Primary(m) => Ok(&mut m.model),
            _ => Err(MlError::PackUnreadable),
        }
    }

    fn prepare_russian(&mut self) -> Result<(), MlError> {
        if self.russian.is_none() && matches!(self.primary.arch, Arch::Cohere { .. }) {
            self.russian = store::pack("gigaam-v4")
                .filter(|p| !p.broken)
                .as_ref()
                .map(Source::from_pack)
                .transpose()?;
            if let Some(source) = self.russian.as_mut() {
                source.detecting = true;
            }
        }
        Ok(())
    }

    fn russian(&mut self) -> Result<&mut recogniser::Recogniser, MlError> {
        if !matches!(self.active, Active::Russian(_)) {
            self.release();
            let source = self.russian.as_ref().ok_or(MlError::PackUnreadable)?;
            let m = runtime::select(Some(&source.arch), |d| {
                source.load(d, || {
                    recogniser::Recogniser::open(&source.path, None, d).map(Box::new)
                })
            })?;
            self.cacheable &= m.model.provider() == runtime::speech_provider(&source.arch);
            self.active = Active::Russian(m);
        }
        match &mut self.active {
            Active::Russian(m) => Ok(&mut m.model),
            _ => Err(MlError::PackUnreadable),
        }
    }

    fn aligner(&mut self) -> Result<&mut timing::Timing, MlError> {
        if !matches!(self.active, Active::Timing(_)) {
            self.release();
            let source = self
                .timing
                .clone()
                .ok_or(MlError::PackMissing(Task::Alignment))?;
            self.active = Active::Timing(Box::new(timing::Timing::new(source)));
        }
        match &mut self.active {
            Active::Timing(m) => Ok(m),
            _ => Err(MlError::PackUnreadable),
        }
    }

    pub fn align_text(
        &mut self,
        audio: &[f32],
        words: &[String],
    ) -> Result<Vec<(usize, usize, f32)>, MlError> {
        self.align_in_context(audio, words, 0..words.len(), 0..audio.len())
    }

    pub fn align_in_context(
        &mut self,
        audio: &[f32],
        words: &[String],
        focus: std::ops::Range<usize>,
        region: std::ops::Range<usize>,
    ) -> Result<Vec<(usize, usize, f32)>, MlError> {
        let selected = words.get(focus.clone()).ok_or(MlError::ShapeMismatch)?;
        let samples = audio.get(region.clone()).ok_or(MlError::ShapeMismatch)?;
        if selected.is_empty() || samples.len() < 800 || samples.len() > 480000 || words.len() > 256
        {
            return Err(MlError::ShapeMismatch);
        }
        match self
            .aligner()
            .and_then(|a| a.corrected(audio, words, focus, region))
        {
            Ok(result) => return Ok(result),
            Err(error) if !matches!(self.primary.arch, Arch::Cohere { .. } | Arch::GigaAm) => {
                return Err(error)
            }
            Err(_) => {}
        }
        let words = selected;
        let audio = samples;
        let cyrillic = words.iter().any(|w| cyrillic(w));
        if cyrillic {
            self.prepare_russian()?
        }
        let model = if cyrillic && self.russian.is_some() {
            self.russian()?
        } else if let Engine::Aligned(m) = self.engine()? {
            m.as_mut()
        } else {
            return Err(MlError::PackUnreadable);
        };
        let timed = model.recognise(audio, None, Some(words))?;
        Ok(timed
            .into_iter()
            .map(|t| {
                (
                    (t.start * 16000.).round() as usize,
                    (t.end * 16000.).round() as usize,
                    t.probability,
                )
            })
            .collect())
    }

    /// What this pack is, for the key a transcription is filed under (§7).
    #[must_use]
    pub fn identity(&self) -> [u8; 32] {
        self.identity
    }

    #[must_use]
    pub fn provider(&self) -> &'static str {
        self.provider
            .unwrap_or_else(|| runtime::speech_provider(&self.primary.arch))
    }

    #[must_use]
    pub fn matches_provider(&self, arch: &Arch) -> bool {
        self.cacheable
            && self.provider() == runtime::speech_provider(arch)
            && !matches!(&self.active, Active::Timing(m) if !m.matches())
    }

    #[must_use]
    pub fn model(&self) -> String {
        self.model.clone()
    }

    #[must_use]
    pub fn tells_speakers(&self) -> bool {
        self.names.voices.is_some()
    }

    /// Whether the pack writes other languages in English well, so that
    /// [`Options::translate`] is worth offering.
    #[must_use]
    pub fn translates(&self) -> bool {
        self.translates
    }

    /// Start writing down one recording.
    ///
    /// # Errors
    ///
    /// [`MlError::Invalid`] for a language this model does not know.
    pub fn start(&mut self, options: &Options) -> Result<Run<'_>, MlError> {
        self.start_with_cancel(options, None)
    }

    pub fn start_with_cancel<'a>(
        &'a mut self,
        options: &Options,
        cancel: Option<&'a std::sync::atomic::AtomicBool>,
    ) -> Result<Run<'a>, MlError> {
        self.release();
        self.cacheable = true;
        self.provider = None;
        self.begin(options, cancel, None)
    }

    fn begin<'a>(
        &'a mut self,
        options: &Options,
        cancel: Option<&'a std::sync::atomic::AtomicBool>,
        step: Option<stages::Step>,
    ) -> Result<Run<'a>, MlError> {
        if step.is_none_or(|s| s.first) {
            self.ear = vad::Ear::open(&self.primary.path, &self.names)?;
        }
        self.voices = if options.speakers == Speakers::Off || step.is_some_and(|s| !s.last) {
            None
        } else {
            voices::Voices::open(&self.primary.path, &self.names)?
        };
        if !matches!(self.primary.arch, Arch::Whisper(_)) {
            if options.language.is_none() {
                self.prepare_russian()?
            }
            return Ok(Run {
                state: run::State::new(options.clone(), Vec::new(), 0),
                speech: self,
                step,
                cancel,
            });
        }
        let Engine::Whisper(model) = self.engine()? else {
            return Err(MlError::PackUnreadable);
        };
        if let Some(code) = &options.language {
            if model.settings.language(code).is_none() {
                return Err(MlError::Invalid(format!(
                    "this model does not know the language \"{code}\""
                )));
            }
        }
        let terms: Vec<&str> = options
            .vocabulary
            .split([',', '\n'])
            .map(str::trim)
            .filter(|term| !term.is_empty())
            .collect();
        let vocabulary = if terms.is_empty() {
            Vec::new()
        } else {
            model.tokens.encode(&format!(" {}.", terms.join(", ")))
        };
        Ok(Run {
            state: run::State::new(options.clone(), vocabulary, run::PAD),
            speech: self,
            step,
            cancel,
        })
    }
}

/// Group the voices of several recordings into speakers, so the same person
/// gets the same number in each: per recording, per voice, a speaker number
/// shared across all of them.
///
/// With a `count`, exactly that many speakers (fewer only when there are
/// fewer voices); without one, as many as the voices sound like.
#[must_use]
pub fn cluster(items: &[&[Voice]], count: Option<u32>) -> Vec<Vec<u32>> {
    let prints: Vec<&[f32]> = items
        .iter()
        .flat_map(|item| item.iter().map(|voice| voice.embedding.as_slice()))
        .collect();
    let numbers = voices::group(&prints, count.map(|c| c as usize), run::BETWEEN_STRETCHES);
    let mut at = 0;
    items
        .iter()
        .map(|item| {
            let out = numbers.get(at..at + item.len()).unwrap_or(&[]).to_vec();
            at += item.len();
            out
        })
        .collect()
}

/// Every language Whisper knows: code and the language's own name for
/// itself, in Whisper's order.
#[must_use]
pub fn languages() -> &'static [(&'static str, &'static str)] {
    &languages::LANGUAGES
}

#[must_use]
pub fn installed() -> bool {
    matches!(
        runtime::status(),
        runtime::RuntimeStatus::Present | runtime::RuntimeStatus::Loaded { .. }
    ) && store::find(Task::Speech).is_some()
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use std::path::Path;

    /// 16-bit PCM samples from a WAV file, as -1..1.
    fn wav(path: &Path) -> Vec<f32> {
        let bytes = std::fs::read(path).unwrap();
        let mut at = 12;
        while at + 8 <= bytes.len() {
            let len = u32::from_le_bytes(bytes[at + 4..at + 8].try_into().unwrap()) as usize;
            if &bytes[at..at + 4] == b"data" {
                return bytes[at + 8..(at + 8 + len).min(bytes.len())]
                    .chunks_exact(2)
                    .map(|pair| f32::from(i16::from_le_bytes([pair[0], pair[1]])) / 32768.0)
                    .collect();
            }
            at += 8 + len + (len & 1);
        }
        panic!("{} has no samples", path.display());
    }

    fn plain(word: &str) -> String {
        word.to_lowercase()
            .chars()
            .filter(|c| c.is_alphanumeric() || *c == '\'')
            .collect()
    }

    /// **On the reference machine, a real pack writes down a dialogue between
    /// three voices: nearly every word, in order, never overlapping, and told
    /// apart into more than one speaker.**
    ///
    /// Reads `whisper-small/`, an installed pack folder, and `dialogue.wav`
    /// with `dialogue.txt` beside it, from `LUMIT_ML_PACKS_DIR`. What the
    /// model writes is its own business, so only a word error rate under one
    /// in five is held to, and the contract the bridge relies on: sorted,
    /// non-overlapping words inside the recording, a real word's confidence
    /// never exactly zero, and every voice index pointing somewhere. Skipped
    /// politely wherever the runtime and the pack are not installed, which is
    /// every CI runner.
    #[test]
    fn the_real_model_writes_down_a_dialogue() {
        let (Some(runtime_dir), Some(packs)) = (
            crate::test_support::runtime_dir(),
            crate::test_support::packs_dir(),
        ) else {
            runtime::no_runtime();
            return;
        };
        let pack = packs.join("whisper-small");
        let (audio, expected) = (packs.join("dialogue.wav"), packs.join("dialogue.txt"));
        if !pack.join(store::MANIFEST_FILE).is_file() || !audio.is_file() {
            runtime::no_runtime();
            return;
        }
        runtime::load(&runtime_dir).expect("the runtime would not load");

        let _serial = crate::test_support::serially();
        // A pack of its own, so nothing here reads or writes the user's.
        let root = tempfile::tempdir().unwrap();
        let home = root.path().join("whisper-small");
        std::fs::create_dir_all(&home).unwrap();
        for entry in std::fs::read_dir(&pack).unwrap() {
            let from = entry.unwrap().path();
            let to = home.join(from.file_name().unwrap());
            if std::fs::hard_link(&from, &to).is_err() {
                std::fs::copy(&from, &to).unwrap();
            }
        }
        store::with_dir(Some(root.path().to_path_buf()));

        let mut speech = Speech::open(false).expect("the pack would not open");
        assert!(speech.tells_speakers(), "the pack carries a speaker model");
        let samples = wav(&audio);
        let length = samples.len() as f64 / 16_000.0;
        let mut run = speech
            .start(&Options {
                speakers: Speakers::Detect,
                ..Options::default()
            })
            .unwrap();
        for block in samples.chunks(16_000) {
            run.feed(block).unwrap();
        }
        let heard = run.finish().unwrap();
        store::with_dir(None);

        assert_eq!(heard.language, "en");
        let mut last_end = 0.0;
        for word in &heard.words {
            assert!(
                word.start >= last_end - 1e-9,
                "{word:?} overlaps the word before"
            );
            assert!(
                word.end >= word.start && word.end <= length + 0.5,
                "{word:?}"
            );
            assert!(
                word.confidence == 0.0 || word.confidence >= 0.01,
                "{word:?}"
            );
            if let Some(voice) = word.voice {
                assert!(voice < heard.voices.len(), "{word:?} names no voice");
            }
            last_end = word.end;
        }

        let wanted: Vec<String> = std::fs::read_to_string(expected)
            .unwrap()
            .split_whitespace()
            .map(plain)
            .collect();
        let got: Vec<String> = heard
            .words
            .iter()
            .filter(|word| word.confidence > 0.0)
            .map(|word| plain(&word.text))
            .filter(|word| !word.is_empty())
            .collect();
        let mut row: Vec<usize> = (0..=got.len()).collect();
        for (i, want) in wanted.iter().enumerate() {
            let mut next = vec![i + 1; got.len() + 1];
            for (j, have) in got.iter().enumerate() {
                next[j + 1] = (row[j] + usize::from(want != have))
                    .min(row[j + 1] + 1)
                    .min(next[j] + 1);
            }
            row = next;
        }
        let rate = row[got.len()] as f64 / wanted.len() as f64;
        assert!(rate < 0.2, "word error rate {rate:.2}: {got:?}");

        let numbers = cluster(&[&heard.voices], None);
        let speakers = numbers[0].iter().copied().max().map_or(0, |top| top + 1);
        assert!(
            speakers >= 2,
            "three voices came back as {speakers} speaker"
        );
    }
}
