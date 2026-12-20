use super::{run::native::Passage, Arch, Heard, MlError, Options, Report, Run, Speech};
use std::collections::VecDeque;
use std::sync::atomic::AtomicBool;

#[derive(Debug, Default)]
pub struct Draft {
    pub(super) spans: VecDeque<Passage>,
    pub(super) samples: usize,
}

#[derive(Debug, Clone, Copy)]
pub struct Step {
    pub first: bool,
    pub last: bool,
    pub(super) detect: bool,
}

impl Speech {
    pub fn steps(&mut self, options: &Options) -> Result<Vec<Step>, MlError> {
        self.release();
        self.provider = None;
        self.cacheable = true;
        if options.language.is_none() {
            self.prepare_russian()?;
        }
        let detect = options.language.is_none() && self.russian.is_some();
        let align = self.timing.is_some() && !matches!(self.primary.arch, Arch::Whisper(_));
        let n = 1 + usize::from(detect) + usize::from(align);
        Ok((0..n)
            .map(|i| Step {
                first: i == 0,
                last: i + 1 == n,
                detect: i == 0 && detect,
            })
            .collect())
    }

    pub fn start_step<'a>(
        &'a mut self,
        options: &Options,
        cancel: &'a AtomicBool,
        step: Step,
        draft: &mut Draft,
    ) -> Result<Run<'a>, MlError> {
        let mut run = self.begin(options, Some(cancel), Some(step))?;
        run.state.batch.input = std::mem::take(draft);
        Ok(run)
    }

    pub fn end_step(&mut self) {
        self.release();
    }
}

impl Run<'_> {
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
        self.native(true, report)?;
        self.check_cancel()?;
        *draft = std::mem::take(&mut self.state.batch.output);
        draft.samples = self.state.received;
        Ok(None)
    }
}
