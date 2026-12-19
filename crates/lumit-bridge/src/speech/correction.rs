use super::*;

#[derive(Default)]
pub(crate) struct Aligner {
    active: super::session::Session,
}

impl Aligner {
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
        let pack = lumit_ml::store::pack(
            transcript
                .model
                .split_whitespace()
                .next()
                .unwrap_or_default(),
        )
        .filter(|p| {
            !p.broken
                && p.manifest.model.as_ref().is_some_and(|m| {
                    matches!(
                        m.arch,
                        lumit_ml::manifest::Arch::Cohere { .. } | lumit_ml::manifest::Arch::GigaAm
                    )
                })
        })?;
        let path = {
            let state = item.project().ok()?;
            let state = state.read().ok()?;
            let doc = state.store.snapshot();
            let ProjectItem::Footage(f) = doc.item(item.id())? else {
                return None;
            };
            FootageReference::resolve_path(&state, f)?
        };
        let mut reader =
            lumit_media::audio::AudioReader::open_stream(&path, transcript.stream, RATE).ok()?;
        let (stereo, _) = reader.read(start, length.try_into().ok()?, true).ok()?;
        let audio = lumit_audio::mix::downmix_to_mono(&stereo);
        if audio.len() < 800 || !audio.iter().any(|s| s.abs() > 0.0001) {
            return None;
        }
        let spans = self
            .active
            .model(&pack)
            .ok()?
            .align_text(&audio, text)
            .ok()?;
        if spans.len() != text.len()
            || spans
                .iter()
                .any(|&(a, b, p)| a >= b || b > audio.len() || !p.is_finite() || p < 0.08)
        {
            return None;
        }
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
