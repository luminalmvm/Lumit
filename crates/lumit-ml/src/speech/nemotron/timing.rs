use super::{super::align::Timed, runtime, Arch, Boundary, MlError, Model};
use crate::{manifest::Task, store};

const RATE: f64 = 16000.;

#[derive(Debug)]
pub(in crate::speech) enum Timing {
    Absent,
    Ready(std::path::PathBuf),
    Loaded(Box<Model>),
    Failed(MlError),
}

impl Timing {
    pub(in crate::speech) fn new() -> Self {
        store::find(Task::Alignment).map_or(Self::Absent, |p| Self::Ready(p.path))
    }
    pub(in crate::speech) fn matches(&self) -> bool {
        match self {
            Self::Failed(_) => false,
            Self::Loaded(m) => m.device.name() == runtime::speech_provider(&Arch::Nemotron),
            _ => true,
        }
    }

    fn align(&mut self, audio: &[f32], words: &[&str]) -> Result<Vec<Boundary>, MlError> {
        if let Self::Ready(path) = self {
            *self = match Model::open(path, false) {
                Ok(model) => Self::Loaded(Box::new(model)),
                Err(err) => Self::Failed(err),
            }
        }
        let model = match self {
            Self::Loaded(m) => m,
            Self::Failed(err) => return Err(err.clone()),
            _ => return Err(MlError::PackMissing(Task::Alignment)),
        };
        match model.align(audio, words) {
            Err(MlError::ModelFailed(_))
                if model.device != runtime::Device::Cpu
                    && runtime::Device::requested()?.is_none() =>
            {
                **model = Model::open(&model.path, true)?;
                model.align(audio, words)
            }
            other => other,
        }
    }

    pub(in crate::speech) fn corrected(
        &mut self,
        audio: &[f32],
        words: &[String],
        focus: std::ops::Range<usize>,
        region: std::ops::Range<usize>,
    ) -> Result<Vec<(usize, usize, f32)>, MlError> {
        let text: Vec<_> = words.iter().map(String::as_str).collect();
        let bounds = self.align(audio, &text)?;
        let bounds = bounds.get(focus).ok_or(MlError::ShapeMismatch)?;
        if bounds
            .iter()
            .any(|b| b.confidence < 0.08 || b.end <= region.start || b.start >= region.end)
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
        if matches!(self, Self::Absent | Self::Failed(_)) {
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
                        *self = Self::Failed(MlError::ModelFailed(detail));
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
