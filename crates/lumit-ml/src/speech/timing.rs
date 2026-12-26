use super::{
    align::Timed,
    nemotron, omni, qwen,
    resident::{Resident, Source},
    runtime, Arch, MlError,
};
use std::path::Path;

const RATE: f64 = 16000.;

pub(super) struct Boundary {
    pub start: usize,
    pub end: usize,
    pub confidence: f32,
    pub wildcard: bool,
}

#[derive(Debug)]
enum Backend {
    Nemotron(Box<nemotron::Model>),
    Ultra(Box<qwen::Model>),
    Omni(Box<omni::Model>),
}

impl Backend {
    fn open(path: &Path, arch: &Arch, device: runtime::Device) -> Result<Self, MlError> {
        match arch {
            Arch::Nemotron => Ok(Self::Nemotron(Box::new(nemotron::Model::open(
                path, device,
            )?))),
            Arch::QwenAlign => Ok(Self::Ultra(Box::new(qwen::Model::open(
                path, device, arch,
            )?))),
            Arch::OmniAlign => Ok(Self::Omni(Box::new(omni::Model::open(path, device)?))),
            _ => Err(MlError::PackUnreadable),
        }
    }
    fn device(&self) -> runtime::Device {
        match self {
            Self::Nemotron(m) => m.device,
            Self::Ultra(m) => m.device,
            Self::Omni(m) => m.device,
        }
    }
    fn align(&mut self, audio: &[f32], words: &[&str]) -> Result<Vec<Boundary>, MlError> {
        match self {
            Self::Nemotron(m) => m.align(audio, words),
            Self::Ultra(m) => m.align(audio, words),
            Self::Omni(m) => m.align(audio, words),
        }
    }
}

#[derive(Debug)]
pub struct Timing {
    source: Source,
    generation: u64,
    preference: Option<runtime::Device>,
    loaded: Option<Result<Resident<Backend>, MlError>>,
}
impl Timing {
    pub(super) fn new(source: Source) -> Self {
        Self {
            source,
            generation: crate::store::generation(),
            preference: runtime::preference(),
            loaded: None,
        }
    }

    pub fn from_pack(pack: &crate::store::Installed) -> Result<Self, MlError> {
        let source = Source::from_pack(pack)?;
        if source.arch.task() != super::Task::Alignment {
            return Err(MlError::PackUnreadable);
        }
        Ok(Self::new(source))
    }

    pub fn uses(&self, pack: &crate::store::Installed) -> bool {
        self.source.path == pack.path
    }

    pub fn ready(&self) -> bool {
        matches!(self.loaded, Some(Ok(_)))
            && self.generation == crate::store::generation()
            && self.preference == runtime::preference()
    }

    pub(super) fn matches(&self) -> bool {
        match &self.loaded {
            Some(Err(_)) => false,
            Some(Ok(m)) => m.model.device().name() == runtime::speech_provider(&self.source.arch),
            None => true,
        }
    }

    fn align(&mut self, audio: &[f32], words: &[&str]) -> Result<Vec<Boundary>, MlError> {
        if !(480..=480000).contains(&audio.len())
            || words.is_empty()
            || words.len() > 512
            || !audio.iter().all(|v| v.is_finite())
        {
            return Err(MlError::ShapeMismatch);
        }
        let source = &self.source;
        let open =
            |device| source.load(device, || Backend::open(&source.path, &source.arch, device));
        let backend = self
            .loaded
            .get_or_insert_with(|| runtime::select(Some(&source.arch), open));
        let model = &mut backend.as_mut().map_err(|e| e.clone())?.model;
        let result = match model.align(audio, words) {
            Err(MlError::ModelFailed(_))
                if model.device() != runtime::Device::Cpu
                    && runtime::Device::requested()?.is_none() =>
            {
                self.loaded = None;
                self.loaded
                    .insert(open(runtime::Device::Cpu))
                    .as_mut()
                    .map_err(|e| e.clone())?
                    .model
                    .align(audio, words)
            }
            other => other,
        }?;
        if result.len() != words.len() {
            return Err(MlError::ShapeMismatch);
        }
        Ok(result)
    }

    pub(super) fn transcribed(
        &mut self,
        audio: &[f32],
        text: Vec<String>,
    ) -> Result<Vec<Timed>, MlError> {
        if text.is_empty() {
            return Ok(vec![]);
        }
        let words = text.iter().map(String::as_str).collect::<Vec<_>>();
        let times = match self.align(audio, &words) {
            Err(MlError::ShapeMismatch) => {
                let at = |i: usize| audio.len() * i / words.len();
                let spread = (0..words.len()).map(|i| Boundary {
                    start: at(i),
                    end: at(i + 1),
                    confidence: 0.01,
                    wildcard: false,
                });
                spread.collect()
            }
            times => times?,
        };
        Ok(text
            .into_iter()
            .zip(times)
            .map(|(text, b)| Timed {
                text,
                start: b.start as f64 / RATE,
                end: b.end as f64 / RATE,
                probability: b.confidence,
            })
            .collect())
    }

    pub fn corrected(
        &mut self,
        audio: &[f32],
        words: &[String],
        focus: std::ops::Range<usize>,
        region: std::ops::Range<usize>,
    ) -> Result<Vec<(usize, usize, f32)>, MlError> {
        if focus.is_empty()
            || focus.end > words.len()
            || region.is_empty()
            || region.end > audio.len()
        {
            return Err(MlError::ShapeMismatch);
        }
        let text: Vec<_> = words.iter().map(String::as_str).collect();
        let bounds = self.align(audio, &text)?;
        let bounds = bounds.get(focus).ok_or(MlError::ShapeMismatch)?;
        if bounds.windows(2).any(|p| p[0].end > p[1].start)
            || bounds.iter().any(|b| {
                !(0.08..=1.).contains(&b.confidence)
                    || b.end.min(region.end) <= b.start.max(region.start)
            })
        {
            return Err(MlError::ShapeMismatch);
        }
        Ok(bounds
            .iter()
            .map(|b| {
                (
                    b.start.saturating_sub(region.start),
                    b.end.min(region.end) - region.start,
                    b.confidence,
                )
            })
            .collect())
    }

    pub(in crate::speech) fn refine(&mut self, audio: &[f32], words: &mut [Timed]) -> Vec<bool> {
        let mut used = vec![false; words.len()];
        if matches!(self.loaded, Some(Err(_))) {
            return used;
        }
        let mut i = 0;
        while i < words.len() {
            let mut j = i + 1;
            while j < words.len()
                && j - i < 256
                && words[j].start - words[j - 1].end < 1.5
                && words[j].end - words[i].start < 25.
            {
                j += 1;
            }
            let left = if i == 0 { 0. } else { words[i - 1].end };
            let right = words.get(j).map_or(audio.len() as f64 / RATE, |w| w.start);
            let from = ((words[i].start - 0.25).max(left) * RATE).round() as usize;
            let to =
                (((words[j - 1].end + 0.25).min(right) * RATE).round() as usize).min(audio.len());
            if let Some(window) = audio.get(from..to) {
                let text: Vec<_> = words[i..j].iter().map(|w| w.text.as_str()).collect();
                match self.align(window, &text) {
                    Ok(bounds) => apply(&mut words[i..j], &mut used[i..j], from, bounds),
                    Err(MlError::ModelFailed(detail)) => {
                        self.loaded = Some(Err(MlError::ModelFailed(detail)));
                        break;
                    }
                    Err(_) => {}
                }
            }
            i = j;
        }
        used
    }
}

fn apply(words: &mut [Timed], used: &mut [bool], from: usize, bounds: Vec<Boundary>) {
    let mut edges = Vec::with_capacity(words.len());
    for (i, (b, w)) in bounds.iter().zip(words.iter()).enumerate() {
        let start = (from + b.start) as f64 / RATE;
        let end = (from + b.end) as f64 / RATE;
        used[i] = (start - w.start).abs() <= 1.25 && (end - w.end).abs() <= 1.25;
        edges.push((start, end));
        if i > 0 && end - edges[i - 1].0 < 0.04 && w.end - words[i - 1].start >= 0.08 {
            used[i - 1] = false;
            used[i] = false;
        }
    }
    for i in 1..words.len().saturating_sub(1) {
        if !bounds[i].wildcard {
            continue;
        }
        let (start, end) = edges[i];
        let old = &words[i];
        if start < old.end && end > old.start {
            continue;
        }
        let adjacent = if start >= old.end { i + 1 } else { i - 1 };
        let neighbor = &words[adjacent];
        let middle = (start + end) / 2.;
        let displaced =
            edges[i - 1].1.max(old.start) - old.start + old.end - edges[i + 1].0.min(old.end);
        let collapsed =
            edges[adjacent].1 - edges[adjacent].0 < 0.04 && neighbor.end - neighbor.start >= 0.08;
        let anchored = (edges[i - 1].0 - words[i - 1].start).abs() < 0.04
            && (edges[i + 1].1 - words[i + 1].end).abs() < 0.04;
        if neighbor.start <= middle
            && middle <= neighbor.end
            && displaced > (old.end - old.start) * 0.5
            && (collapsed || anchored)
        {
            used[i - 1..=i + 1].fill(false);
        }
    }
    for i in 1..words.len() {
        if !used[i - 1] && edges[i].0 < words[i - 1].end {
            used[i] = false;
        }
    }
    for i in (1..words.len()).rev() {
        if !used[i] && edges[i - 1].1 > words[i].start {
            used[i - 1] = false;
        }
    }
    for ((w, &ok), (a, b)) in words.iter_mut().zip(used.iter()).zip(edges) {
        if ok {
            w.start = a;
            w.end = b;
        }
    }
}
