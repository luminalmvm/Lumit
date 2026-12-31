use super::{run::native::Passage, Heard, MlError, Options, Report, Run, Speech};
use std::collections::VecDeque;
use std::sync::atomic::AtomicBool;

#[derive(Debug, Default)]
pub struct Draft {
    pub(super) spans: VecDeque<Passage>,
    pub(super) dialogue: Option<Box<super::dialogue::Plan>>,
    pub(super) samples: usize,
    voiced: Vec<(usize, usize)>,
    language: Option<String>,
}

#[derive(Debug, Clone, Copy)]
pub struct Step {
    pub phase: Phase,
    pub first: bool,
    pub last: bool,
    pub(super) detect: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Activity,
    Separation,
    Identity,
    Speech,
    Alignment,
}

pub enum Stream<'a> {
    Single(Box<Run<'a>>),
    Dialogue(Box<super::dialogue::Stream<'a>>),
}

impl Stream<'_> {
    pub fn enable_checkpoints(&mut self) {
        match self {
            Self::Single(run) => run.enable_checkpoints(),
            Self::Dialogue(run) => run.enable_checkpoints(),
        }
    }
    pub fn feed_with_progress(
        &mut self,
        audio: &[f32],
        report: &mut Report<'_>,
    ) -> Result<(), MlError> {
        match self {
            Self::Single(run) => run.feed_with_progress(audio, report),
            Self::Dialogue(run) => run.feed(audio, false, report),
        }
    }
    pub fn finish_step(
        self,
        draft: &mut Draft,
        report: &mut Report<'_>,
    ) -> Result<Option<Heard>, MlError> {
        match self {
            Self::Single(run) => run.finish_step(draft, report),
            Self::Dialogue(mut run) => {
                run.feed(&[], true, report)?;
                run.finish(draft)
            }
        }
    }
}

impl Speech {
    pub fn steps(&mut self, options: &Options) -> Result<Vec<Step>, MlError> {
        self.release();
        self.provider = None;
        self.cacheable = self.failed.is_empty();
        if options.language.is_none() {
            self.prepare_russian()?;
        }
        let detect = options.language.is_none() && self.russian.is_some();
        let align = self.timing.is_some() && !options.translate;
        let n = 1 + usize::from(detect) + usize::from(align);
        let mut phases = Vec::new();
        if options.speakers != super::Speakers::Off {
            if super::store::find(super::Task::Diarization).is_none() {
                return Err(MlError::PackMissing(super::Task::Diarization));
            }
            phases.push(Phase::Activity);
            if !matches!(options.speakers, super::Speakers::Turns(_)) {
                phases.push(Phase::Separation);
            }
            phases.push(Phase::Identity);
        }
        let offset = phases.len();
        phases.extend((0..n).map(|i| {
            if align && i + 1 == n {
                Phase::Alignment
            } else {
                Phase::Speech
            }
        }));
        Ok(phases
            .into_iter()
            .enumerate()
            .map(|(i, phase)| Step {
                first: i == 0,
                last: i + 1 == offset + n,
                detect: i == offset && detect,
                phase,
            })
            .collect())
    }

    pub fn start_step<'a>(
        &'a mut self,
        options: &Options,
        cancel: &'a AtomicBool,
        step: Step,
        draft: &mut Draft,
    ) -> Result<Stream<'a>, MlError> {
        if options.speakers != super::Speakers::Off {
            return Ok(Stream::Dialogue(Box::new(super::dialogue::Stream::new(
                self, options, cancel, step, draft,
            ))));
        }
        let mut run = self.begin(options, Some(cancel), Some(step))?;
        run.carry_on(draft);
        Ok(Stream::Single(Box::new(run)))
    }

    pub fn end_step(&mut self) {
        self.release();
    }
}

impl Run<'_> {
    pub(super) fn carry_on(&mut self, draft: &mut Draft) {
        let state = &mut self.state;
        state.batch.input = std::mem::take(draft);
        state.voiced = std::mem::take(&mut state.batch.input.voiced);
        state.language = state.language.take().or(state.batch.input.language.take());
    }

    pub fn finish_step(
        mut self,
        draft: &mut Draft,
        report: &mut Report<'_>,
    ) -> Result<Option<Heard>, MlError> {
        let step = self.step.ok_or(MlError::ShapeMismatch)?;
        if !step.first && self.state.batch.input.samples != self.state.received {
            return Err(MlError::ShapeMismatch);
        }
        if step.last {
            return self.finish_with_progress(report).map(Some);
        }
        if self.hears_windows() {
            self.write_rest()?;
            self.state.batch.output.spans = self.written();
        } else {
            self.native(true, report)?;
        }
        self.check_cancel()?;
        *draft = Draft {
            samples: self.state.received,
            voiced: std::mem::take(&mut self.state.voiced),
            language: self.state.language.take(),
            ..std::mem::take(&mut self.state.batch.output)
        };
        Ok(None)
    }
}
