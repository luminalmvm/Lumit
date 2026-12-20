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
        let requested = transcript.model.split_whitespace().nth(2);
        let alignment = requested != Some("native")
            && !lumit_ml::speech::routes::aligners(&transcript.language).is_empty();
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
                    m.task == lumit_ml::manifest::Task::Speech
                        && (alignment
                            || matches!(
                                m.arch,
                                lumit_ml::manifest::Arch::Cohere { .. }
                                    | lumit_ml::manifest::Arch::GigaAm
                            ))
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
        let end = start + length;
        let mut low = start;
        let mut high = end;
        let mut passage = Vec::new();
        let words = &transcript.words;
        let left = words.partition_point(|w| w.end.0 <= from);
        let right = words.partition_point(|w| w.start.0 < to);
        let context = if alignment {
            5.min((256 - text.len()) / 2)
        } else {
            0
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
        let (stereo, _) = reader.read(low, (high - low).try_into().ok()?, true).ok()?;
        let audio = lumit_audio::mix::downmix_to_mono(&stereo);
        let region = (start - low) as usize..audio.len().min((end - low) as usize);
        if !audio.get(region.clone())?.iter().any(|s| s.abs() > 0.0001) {
            return None;
        }
        let spans = self
            .active
            .model(
                &pack,
                lumit_ml::speech::routes::alignment(&transcript.language, requested, &pack)
                    .ok()?
                    .as_ref(),
            )
            .ok()?
            .align_in_context(&audio, &passage, focus, region)
            .ok()?;
        if spans.len() != text.len()
            || spans
                .iter()
                .any(|&(a, b, p)| a >= b || b > length as usize || !p.is_finite() || p < 0.08)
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
