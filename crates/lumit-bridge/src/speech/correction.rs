use super::*;

use crate::api::transcript::BridgeCorrection;

pub(crate) struct Aligner<'a> {
    #[cfg(feature = "media")]
    session: &'a mut session::Session,
    #[cfg(feature = "media")]
    project: Uuid,
    cancel: &'a AtomicBool,
    #[cfg(feature = "media")]
    total: usize,
    index: usize,
    outcome: BridgeCorrection,
    progress: Option<BridgeTranscribeEvent>,
    #[cfg(all(feature = "media", not(target_arch = "wasm32")))]
    source: Option<super::audio::Source>,
}

pub(crate) fn run(
    project: Uuid,
    total: usize,
    edit: impl FnOnce(&mut Aligner<'_>) -> Result<(), BridgeError> + Send + 'static,
) -> Result<BridgeCorrection, BridgeError> {
    session::run(project, move |session, cancel| {
        #[cfg(not(feature = "media"))]
        let _ = (session, total);
        let mut aligner = Aligner {
            #[cfg(feature = "media")]
            session,
            #[cfg(feature = "media")]
            project,
            cancel,
            #[cfg(feature = "media")]
            total,
            index: 0,
            outcome: BridgeCorrection::Applied,
            progress: None,
            #[cfg(all(feature = "media", not(target_arch = "wasm32")))]
            source: None,
        };
        let result = edit(&mut aligner);
        if let Some(mut event) = aligner.progress {
            event.stage = match aligner.outcome {
                BridgeCorrection::Cancelled => BridgeTranscribeStage::Cancelled,
                _ if result.is_err() => BridgeTranscribeStage::Failed,
                _ => BridgeTranscribeStage::Done,
            };
            event.fraction = 1.;
            tell(project, None, event);
        }
        result.map(|_| aligner.outcome)
    })
}

impl Aligner<'_> {
    pub(crate) fn cancelled(&mut self) -> bool {
        if self.cancel.load(Ordering::Relaxed) {
            self.outcome = BridgeCorrection::Cancelled;
            return true;
        }
        false
    }

    pub(crate) fn advance(&mut self) {
        self.index += 1;
    }

    pub(crate) fn estimated(&mut self) {
        if self.outcome == BridgeCorrection::Applied {
            self.outcome = BridgeCorrection::Estimated;
        }
    }

    #[cfg(feature = "media")]
    fn report(&mut self, item: Uuid) {
        let event = BridgeTranscribeEvent {
            item: item.to_string(),
            fraction: self.index as f64 / self.total.max(1) as f64,
            stage: BridgeTranscribeStage::Correcting,
            speed: 0.,
            remaining: 0.,
        };
        tell(self.project, None, event.clone());
        self.progress = Some(event);
    }

    #[cfg(feature = "media")]
    pub(crate) fn measure(
        &mut self,
        item: &FootageReference,
        transcript: &Transcript,
        from: Rational,
        to: Rational,
        text: &[String],
    ) -> Option<Vec<(SourceTime, SourceTime, f32)>> {
        let sample = |v: Rational| {
            u64::try_from(i128::from(v.num()) * i128::from(RATE) / i128::from(v.den())).ok()
        };
        let start = sample(from)?;
        let length = sample(to)?.checked_sub(start)?;
        if !(800..=480000).contains(&length) || text.len() > 256 {
            return None;
        }
        let requested = transcript.model.split_whitespace().nth(2);
        let Some(pack) = lumit_ml::speech::routes::correction(&transcript.language, requested)
        else {
            self.outcome = BridgeCorrection::Unavailable;
            return None;
        };
        self.report(item.id());
        let path = || {
            let state = item.project().ok()?;
            let state = state.read().ok()?;
            let doc = state.store.snapshot();
            let ProjectItem::Footage(f) = doc.item(item.id())? else {
                return None;
            };
            FootageReference::resolve_path(&state, f)
        };
        let end = start + length;
        let mut low = start;
        let mut high = end;
        let mut passage = Vec::new();
        let words = &transcript.words;
        let mut left = words.partition_point(|w| w.start.0 < from);
        while left > 0 && words[left - 1].end.0 > from {
            left -= 1;
        }
        let right = words.partition_point(|w| w.start.0 < to);
        let context = if transcript.speakers.len() > 1 {
            0
        } else {
            5.min((256 - text.len()) / 2)
        };
        let reach = 64000.min((480000 - length) / 2);
        for w in words[..left].iter().rev().take(context) {
            let pos = sample(w.start.0)?;
            if start.saturating_sub(pos) > reach {
                break;
            }
            low = pos;
            passage.push(w.text.clone());
        }
        passage.reverse();
        let focus = passage.len()..passage.len() + text.len();
        passage.extend_from_slice(text);
        for w in words[right..].iter().take(context) {
            let pos = sample(w.end.0)?;
            if pos.saturating_sub(end) > reach {
                break;
            }
            high = pos;
            passage.push(w.text.clone());
        }
        #[cfg(not(target_arch = "wasm32"))]
        let audio = {
            if self.source.as_ref().is_none_or(|s| s.item != item.id()) {
                self.source = Some(super::audio::Source::new(
                    item.id(),
                    path()?,
                    transcript.stream,
                ));
            }
            self.source.as_mut()?.read(low, high, self.cancel)?
        };
        #[cfg(target_arch = "wasm32")]
        let audio = {
            let sound = lumit_media::audio::SoundSource::streams_of(path()?, &[transcript.stream]);
            let mut reader = lumit_media::audio::SoundReader::open(&sound, RATE).ok()?;
            let (stereo, _) = reader.read(low, (high - low).try_into().ok()?, true).ok()?;
            lumit_audio::mix::downmix_to_mono(&stereo)
        };
        let region = (start - low) as usize..audio.len().min((end - low) as usize);
        if !audio.get(region.clone())?.iter().any(|s| s.abs() > 0.0001) {
            return None;
        }
        if self.cancelled() {
            return None;
        }
        let aligner = self.session.aligner(&pack)?;
        let spans = match aligner.corrected(&audio, &passage, focus, region) {
            Ok(spans) => spans,
            Err(lumit_ml::error::MlError::ShapeMismatch) => return None,
            Err(_) => {
                self.outcome = BridgeCorrection::Unavailable;
                return None;
            }
        };
        let edge = |i: usize| {
            Rational::from_i128(i128::from(start) + i as i128, i128::from(RATE))
                .ok()
                .map(|t| SourceTime(t.clamp(from, to)))
        };
        spans
            .into_iter()
            .map(|(a, b, p)| Some((edge(a)?, edge(b)?, p)))
            .collect()
    }
    #[cfg(not(feature = "media"))]
    pub(crate) fn measure(
        &mut self,
        _: &FootageReference,
        _: &Transcript,
        _: Rational,
        _: Rational,
        _: &[String],
    ) -> Option<Vec<(SourceTime, SourceTime, f32)>> {
        None
    }
}
