//! Telling the voices of a whole job apart, so one person is one speaker
//! in every file the job hears.

use super::*;

#[derive(Default)]
pub(super) struct Voices {
    profiles: Vec<(Uuid, Vec<f32>)>,
    names: Vec<(Uuid, String)>,
    one: Option<Uuid>,
}
impl Voices {
    pub(super) fn speakers_for(
        &mut self,
        voices: Vec<lumit_ml::speech::Voice>,
        template: &str,
    ) -> Vec<Uuid> {
        let mut scores = Vec::new();
        for (i, v) in voices.iter().enumerate() {
            for (id, profile) in &self.profiles {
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
        voices
            .into_iter()
            .zip(ids)
            .map(|(voice, id)| {
                id.unwrap_or_else(|| {
                    let id = self.make(template);
                    self.profiles.push((id, voice.embedding));
                    id
                })
            })
            .collect()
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
