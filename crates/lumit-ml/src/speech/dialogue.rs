mod overlap;
use super::{
    identify,
    nemotron::features::Filters,
    stages::{Draft, Phase, Step},
    voices::{unit, Voices},
    Active, Checkpoint, Heard, Options, Report, Source, Speakers, Speech, Voice,
};
use crate::{
    error::MlError,
    manifest::{Arch, Task},
    runtime,
    session::Session,
    store,
};
use std::{
    fs::File,
    sync::atomic::{AtomicBool, Ordering},
};

const HOP: usize = 160;
const SIZE: usize = 2720;
const EDGE: usize = 100;
const STRIDE: usize = SIZE - EDGE * 2;
type Scores = [f32; 8];

#[derive(Debug)]
pub(super) enum Model {
    Turns(Session, Filters),
    Separator(Session),
    Identity(Voices),
}
impl Speech {
    fn speaker_model(&mut self, phase: Phase) -> Result<&mut Model, MlError> {
        if !matches!(self.active, Active::Speakers(_)) {
            self.release();
            let pack =
                store::find(Task::Diarization).ok_or(MlError::PackMissing(Task::Diarization))?;
            let mut source = Source::from_pack(&pack)?;
            let path = &source.path;
            let loaded = if phase == Phase::Identity {
                source.name = "ERes2Net".into();
                source.load(runtime::Device::Cpu, || {
                    Voices::open(path).map(Model::Identity)
                })?
            } else {
                source.name = if phase == Phase::Activity {
                    "Nemotron 3 Diarization"
                } else {
                    "SR-CorrNet"
                }
                .into();
                source.open(&self.failed, |device| match phase {
                    Phase::Activity => Ok(Model::Turns(
                        Session::on_device(path, "diarization.onnx", device)?,
                        Filters::load(path)?,
                    )),
                    Phase::Separation => Ok(Model::Separator(Session::on_device(
                        path,
                        "sr-corrnet.onnx",
                        device,
                    )?)),
                    _ => Err(MlError::ShapeMismatch),
                })?
            };
            self.active = Active::Speakers(Box::new(loaded));
        }
        match &mut self.active {
            Active::Speakers(m) => Ok(&mut m.model),
            _ => Err(MlError::ShapeMismatch),
        }
    }
}

#[derive(Default, Debug)]
pub(super) struct Plan {
    blocks: Vec<Block>,
    voices: Vec<Voice>,
    scratch: Option<File>,
    pass: usize,
}
#[derive(Debug)]
struct Block {
    scores: Vec<Scores>,
    parts: Vec<overlap::Part>,
    ids: [Option<usize>; 8],
    streams: Vec<Channel>,
}
#[derive(Debug)]
struct Channel {
    local: Option<usize>,
    draft: Draft,
}

pub struct Stream<'a> {
    speech: &'a mut Speech,
    options: Options,
    step: Step,
    cancel: &'a AtomicBool,
    plan: Box<Plan>,
    buf: Vec<f32>,
    index: usize,
    heard: Heard,
    /// Where each of the plan's voices is in `heard`, once it has spoken.
    ids: Vec<Option<usize>>,
    incremental: bool,
}
impl<'a> Stream<'a> {
    pub(super) fn new(
        speech: &'a mut Speech,
        options: &Options,
        cancel: &'a AtomicBool,
        step: Step,
        draft: &mut Draft,
    ) -> Self {
        Self {
            speech,
            options: options.clone(),
            step,
            cancel,
            plan: draft.dialogue.take().unwrap_or_default(),
            buf: vec![],
            index: 0,
            heard: Heard {
                words: vec![],
                voices: vec![],
                language: String::new(),
            },
            ids: vec![],
            incremental: false,
        }
    }

    pub(super) fn enable_checkpoints(&mut self) {
        self.incremental = true;
    }
    pub(super) fn feed(
        &mut self,
        input: &[f32],
        finish: bool,
        report: &mut Report<'_>,
    ) -> Result<(), MlError> {
        self.buf.extend_from_slice(input);
        loop {
            let left = if self.index == 0 { 0 } else { EDGE * HOP };
            let need = left + (STRIDE + EDGE) * HOP;
            if self.buf.len() <= left || (!finish && self.buf.len() < need) {
                break;
            }
            if self.cancel.load(Ordering::Relaxed) {
                return Err(MlError::Cancelled);
            }
            let n = need.min(self.buf.len());
            let offset = self.index * STRIDE * HOP - left;
            let end = (left + STRIDE * HOP).min(n);
            let audio = &self.buf[..n];
            let ends = n == end && finish && self.buf.len() == n;
            let mut passage = None;
            if self.step.phase == Phase::Activity {
                let scores = self.speech.attempt(|speech| {
                    let Model::Turns(session, filters) = speech.speaker_model(Phase::Activity)?
                    else {
                        return Err(MlError::ShapeMismatch);
                    };
                    activity(session, filters, audio)
                })?;
                self.plan.blocks.push(Block {
                    scores,
                    parts: vec![],
                    ids: [None; 8],
                    streams: vec![],
                });
            } else {
                let block = self
                    .plan
                    .blocks
                    .get_mut(self.index)
                    .ok_or(MlError::ShapeMismatch)?;
                if block.scores.len() != n.div_ceil(HOP) {
                    return Err(MlError::ShapeMismatch);
                }
                match self.step.phase {
                    Phase::Separation => {
                        for (a, b, count) in overlap::ranges(&block.scores) {
                            if self.cancel.load(Ordering::Relaxed) {
                                return Err(MlError::Cancelled);
                            }
                            let scratch = &mut self.plan.scratch;
                            block.parts.push(self.speech.attempt(|speech| {
                                let Model::Separator(model) =
                                    speech.speaker_model(Phase::Separation)?
                                else {
                                    return Err(MlError::ShapeMismatch);
                                };
                                overlap::separate(model, audio, a, b, count, scratch)
                            })?);
                        }
                    }
                    Phase::Identity => {
                        let Model::Identity(model) = self.speech.speaker_model(Phase::Identity)?
                        else {
                            return Err(MlError::ShapeMismatch);
                        };
                        let count = match self.options.speakers {
                            Speakers::Count(k) | Speakers::Turns(k) => k as usize,
                            _ => 0,
                        };
                        identify(
                            block,
                            model,
                            audio,
                            &mut self.plan.scratch,
                            &mut self.plan.voices,
                            count,
                            offset,
                        )?;
                    }
                    _ => {
                        let channels = if block.parts.is_empty() {
                            Default::default()
                        } else {
                            overlap::mix(
                                audio,
                                &block.scores,
                                &block.parts,
                                &mut self.plan.scratch,
                            )?
                        };
                        let mut options = self.options.clone();
                        options.speakers = Speakers::Off;
                        let step = Step {
                            first: self.plan.pass == 0,
                            ..self.step
                        };
                        let mut said = Vec::new();
                        let mut cut = end;
                        for channel in &mut block.streams {
                            let data = match channel.local {
                                Some(i) => {
                                    channels.get(i).ok_or(MlError::ShapeMismatch)?.as_slice()
                                }
                                None => audio,
                            };
                            let mut run =
                                self.speech.begin(&options, Some(self.cancel), Some(step))?;
                            run.carry_on(&mut channel.draft);
                            run.feed_with_progress(data, &mut |_, _| Ok(()))?;
                            if let Some(result) =
                                run.finish_step(&mut channel.draft, &mut |_, _| Ok(()))?
                            {
                                if self.heard.language.is_empty() {
                                    self.heard.language = result.language;
                                }
                                for mut word in result.words {
                                    let mid = ((word.start + word.end) * 8000.) as usize;
                                    if !(left..end).contains(&mid) {
                                        if mid >= end {
                                            cut = cut.min((word.start * 16000.) as usize);
                                        }
                                        continue;
                                    }
                                    let from = (word.start.max(0.) * 100.) as usize;
                                    let until =
                                        ((word.end * 100.).ceil() as usize).min(block.scores.len());
                                    let window = block.scores.get(from..until).unwrap_or_default();
                                    let mut scores = [0.; 8];
                                    for frame in window {
                                        for (i, score) in scores.iter_mut().enumerate() {
                                            *score += frame[i];
                                        }
                                    }
                                    let local = channel
                                        .local
                                        .or_else(|| {
                                            (0..8)
                                                .filter(|&i| block.ids[i].is_some())
                                                .max_by(|&a, &b| scores[a].total_cmp(&scores[b]))
                                        })
                                        .ok_or(MlError::ShapeMismatch)?;
                                    if window.is_empty()
                                        || scores[local] < 0.24 * window.len() as f32
                                    {
                                        word.confidence = word.confidence.min(0.06);
                                    }
                                    word.voice = block.ids[local];
                                    word.start += offset as f64 / 16000.;
                                    word.end += offset as f64 / 16000.;
                                    said.push(word);
                                }
                            }
                        }
                        if self.step.last {
                            said.sort_by(|a, b| a.start.total_cmp(&b.start));
                            self.ids.resize(self.plan.voices.len(), None);
                            for word in &mut said {
                                let Some(index) = word.voice else { continue };
                                let id = self.ids[index].get_or_insert_with(|| {
                                    self.heard.voices.push(self.plan.voices[index].clone());
                                    self.heard.voices.len() - 1
                                });
                                word.voice = Some(*id);
                            }
                            passage = (self.incremental && !ends && !said.is_empty()).then(|| {
                                Checkpoint {
                                    sample: (offset + cut) as u64,
                                    heard: Heard {
                                        language: self.heard.language.clone(),
                                        words: said.clone(),
                                        voices: self.heard.voices.clone(),
                                    },
                                }
                            });
                            self.heard.words.append(&mut said);
                        }
                    }
                }
            }
            report((offset + end) as f64 / 16000., passage)?;
            self.index += 1;
            if ends {
                self.buf.clear();
                break;
            }
            self.buf.drain(..end - EDGE * HOP);
        }
        Ok(())
    }
    pub(super) fn finish(mut self, draft: &mut Draft) -> Result<Option<Heard>, MlError> {
        if self.index != self.plan.blocks.len() {
            return Err(MlError::ShapeMismatch);
        }
        if self.step.last {
            self.heard.words.sort_by(|a, b| a.start.total_cmp(&b.start));
            let whisper = matches!(self.speech.primary.arch, Arch::Whisper(_));
            if self.options.language.is_none() && !whisper {
                let words = self.heard.words.iter().map(|w| w.text.as_str());
                if let Some(language) = identify::language(words) {
                    self.heard.language = language.to_owned();
                }
            }
            Ok(Some(self.heard))
        } else {
            if matches!(self.step.phase, Phase::Speech | Phase::Alignment) {
                self.plan.pass += 1;
            }
            draft.dialogue = Some(self.plan);
            Ok(None)
        }
    }
}

fn activity(model: &mut Session, filters: &Filters, audio: &[f32]) -> Result<Vec<Scores>, MlError> {
    let n = audio.len().div_ceil(HOP);
    if n < 8 {
        return Ok(vec![[0.; 8]; n]);
    }
    let f = filters.analyse(audio)?;
    let mut mel = vec![0.; 128 * SIZE];
    for (src, dst) in f.mel.chunks_exact(f.frames).zip(mel.chunks_exact_mut(SIZE)) {
        dst[..src.len()].copy_from_slice(src);
    }
    let output = model.run(&[
        ("mel", &[1, 128, SIZE], &mel),
        ("length", &[1], &[(audio.len() / HOP) as f32]),
    ])?;
    let (_, _, p) = output
        .first()
        .filter(|v| v.2.len() == SIZE * 8)
        .ok_or(MlError::ShapeMismatch)?;
    let mut sums = [0.; 8];
    let mut result = vec![[0.; 8]; n];
    for t in 0..n + 6 {
        for i in 0..8 {
            if t < n {
                sums[i] += p[t * 8 + i];
            }
            if t >= 13 {
                sums[i] -= p[(t - 13) * 8 + i];
            }
            if t >= 6 {
                result[t - 6][i] = sums[i] / ((t + 1).min(n) - (t + 1).saturating_sub(13)) as f32;
            }
        }
    }
    Ok(result)
}
fn top(p: &Scores) -> usize {
    (0..8).max_by(|&a, &b| p[a].total_cmp(&p[b])).unwrap_or(0)
}
fn dot(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}
fn identify(
    block: &mut Block,
    model: &mut Voices,
    audio: &[f32],
    scratch: &mut Option<File>,
    voices: &mut Vec<Voice>,
    count: usize,
    offset: usize,
) -> Result<(), MlError> {
    let mut refs: [Vec<f32>; 8] = Default::default();
    let mut active = vec![];
    for (i, reference) in refs.iter_mut().enumerate() {
        let Some(start) = block
            .scores
            .iter()
            .position(|p| p[i] > 0.20 && (top(p) == i || !block.parts.is_empty()))
        else {
            continue;
        };
        let width = 120.min(audio.len() / HOP);
        if width < 8 {
            continue;
        }
        let mut quality = 0.;
        let mut best = (0., 0);
        let score = |p: &Scores| {
            p[i] - 1.5
                * p.iter()
                    .enumerate()
                    .filter(|(j, _)| *j != i)
                    .map(|(_, x)| *x)
                    .fold(0., f32::max)
        };
        for (t, p) in block.scores.iter().take(audio.len() / HOP).enumerate() {
            quality += score(p);
            if t >= width {
                quality -= score(&block.scores[t - width]);
            }
            if t + 1 >= width && quality > best.0 {
                best = (quality, t + 1 - width);
            }
        }
        if best.0 > width as f32 * 0.35 {
            *reference = model
                .fingerprints(&[&audio[best.1 * HOP..(best.1 + width) * HOP]])?
                .pop()
                .unwrap_or_default();
        }
        active.push((start, i));
    }
    for part in &mut block.parts {
        part.assign(model, &mut refs, &block.scores, scratch)?;
    }
    active.sort_unstable();
    let mut taken = vec![false; voices.len()];
    let mut matches = vec![];
    for &(_, i) in &active {
        for (j, voice) in voices.iter().enumerate() {
            matches.push((dot(&refs[i], &voice.embedding), i, j));
        }
    }
    matches.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut ids = [None; 8];
    for (similarity, i, j) in matches {
        if !taken[j]
            && ids[i].is_none()
            && (similarity >= 0.28 || (count > 0 && voices.len() >= count))
        {
            ids[i] = Some(j);
            taken[j] = true;
        }
    }
    for (at, i) in active {
        let start = (offset + at * HOP) as f64 / 16000.;
        let end = (offset + audio.len()) as f64 / 16000.;
        let id = if let Some(id) = ids[i] {
            id
        } else if count > 0 && voices.len() >= count {
            (0..voices.len())
                .max_by(|&a, &b| {
                    dot(&refs[i], &voices[a].embedding)
                        .total_cmp(&dot(&refs[i], &voices[b].embedding))
                })
                .unwrap_or(0)
        } else {
            voices.push(Voice {
                start,
                end,
                embedding: vec![],
            });
            voices.len() - 1
        };
        let v = &mut voices[id];
        v.end = end;
        if v.embedding.is_empty() {
            v.embedding = refs[i].clone();
        } else if !refs[i].is_empty() {
            v.embedding = unit(
                v.embedding
                    .iter()
                    .zip(&refs[i])
                    .map(|(a, b)| a * 2. + b)
                    .collect(),
            );
        }
        block.ids[i] = Some(id);
        if !block.parts.is_empty() {
            block.streams.push(Channel {
                local: Some(i),
                draft: Draft::default(),
            });
        }
    }
    if block.parts.is_empty() && block.ids.iter().any(Option::is_some) {
        block.streams.push(Channel {
            local: None,
            draft: Draft::default(),
        });
    }
    Ok(())
}
