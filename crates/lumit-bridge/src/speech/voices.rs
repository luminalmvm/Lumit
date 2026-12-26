//! Telling the voices of a whole job apart, so one person is one speaker
//! in every file the job hears.

use super::*;

pub(super) const KEPT: &str = "resume_voices";

#[derive(Default)]
pub(super) struct Voices {
    profiles: Vec<(Uuid, Vec<f32>)>,
    names: Vec<(Uuid, String)>,
    one: Option<Uuid>,
}
impl Voices {
    /// The speakers of one file's voices, the first of which are `known` from
    /// an earlier passage of it.
    pub(super) fn speakers_for(
        &mut self,
        voices: Vec<lumit_ml::speech::Voice>,
        template: &str,
        known: &mut Vec<Uuid>,
    ) {
        let voices = voices.into_iter().skip(known.len()).collect::<Vec<_>>();
        let mut scores = Vec::new();
        for (i, v) in voices.iter().enumerate() {
            for (id, profile) in self.profiles.iter().filter(|(id, _)| !known.contains(id)) {
                let similarity: f32 = v.embedding.iter().zip(profile).map(|(x, y)| x * y).sum();
                if similarity >= 0.28 {
                    scores.push((similarity, i, *id));
                }
            }
        }
        scores.sort_by(|a, b| b.0.total_cmp(&a.0));
        let mut ids = vec![None; voices.len()];
        for (_, i, id) in scores {
            if ids[i].is_none() && !ids.contains(&Some(id)) {
                ids[i] = Some(id);
            }
        }
        known.extend(voices.into_iter().zip(ids).map(|(voice, id)| {
            id.unwrap_or_else(|| {
                let id = self.make(template);
                self.profiles.push((id, voice.embedding));
                id
            })
        }));
    }

    /// What a transcript cut short keeps of its speakers' voices, so the rest
    /// of the recording puts the same people to the same names.
    pub(super) fn kept(&self, speakers: &[Speaker]) -> serde_json::Map<String, serde_json::Value> {
        let whole = |v: &f32| (v * 1000.0).round() as i32;
        self.profiles
            .iter()
            .filter(|(id, _)| speakers.iter().any(|s| s.id == *id))
            .map(|(id, voice)| (id.to_string(), voice.iter().map(whole).collect()))
            .collect()
    }

    pub(super) fn remember(&mut self, transcript: &Transcript) {
        for speaker in &transcript.speakers {
            let kept = transcript.extra.get(KEPT);
            let voice = kept.and_then(|v| v.get(speaker.id.to_string())?.as_array());
            let Some(voice) = voice else { continue };
            if self.names.iter().all(|(id, _)| *id != speaker.id) {
                self.names.push((speaker.id, speaker.name.clone()));
                let voice = voice.iter().filter_map(serde_json::Value::as_f64);
                let voice = voice.map(|v| v as f32 / 1000.0).collect();
                self.profiles.push((speaker.id, voice));
            }
        }
    }
    pub(super) fn only(&mut self, template: &str, prior: Option<&Speaker>) -> Uuid {
        if let Some(speaker) = prior {
            if !self.names.iter().any(|(id, _)| *id == speaker.id) {
                self.names.push((speaker.id, speaker.name.clone()));
            }
            return speaker.id;
        }

        if let Some(one) = self.one {
            return one;
        }
        let one = self.make(template);
        self.one = Some(one);
        one
    }

    fn make(&mut self, template: &str) -> Uuid {
        let id = Uuid::now_v7();
        let number = self.names.len() + 1;
        let name = if template.contains("{n}") {
            template.replace("{n}", &number.to_string())
        } else {
            format!("{template} {number}")
        };
        self.names.push((id, name.trim().to_owned()));
        id
    }

    pub(super) fn named(&self, used: &[Uuid]) -> Vec<Speaker> {
        self.names
            .iter()
            .filter(|(id, _)| used.contains(id))
            .map(|(id, name)| Speaker {
                id: *id,
                name: name.clone(),
            })
            .collect()
    }
}
