//! Telling the voices of a whole job apart, so one person is one speaker
//! in every file the job hears.

use super::*;

#[derive(Default)]
pub(super) struct Voices {
    heard: Vec<Vec<lumit_ml::speech::Voice>>,
    given: Vec<Vec<Uuid>>,
    names: Vec<(Uuid, String)>,
    one: Option<Uuid>,
    preview: BTreeMap<Uuid, lumit_ml::speech::Voice>,
}

impl Voices {
    pub(super) fn begin_item(&mut self) {
        self.preview.clear();
    }

    /// The speakers for a newly heard file's voices. Every file so far is
    /// clustered together; a cluster that already holds voices given a
    /// speaker keeps that speaker, and a new one gets a new speaker.
    pub(super) fn speakers_for(
        &mut self,
        voices: Vec<lumit_ml::speech::Voice>,
        count: Option<u32>,
        template: &str,
        partial: bool,
    ) -> Vec<Uuid> {
        let examples: Vec<_> = self.preview.values().cloned().collect();
        let speakers: Vec<_> = self.preview.keys().copied().collect();
        let all: Vec<_> = self
            .heard
            .iter()
            .map(Vec::as_slice)
            .chain([examples.as_slice(), voices.as_slice()])
            .collect();
        let clusters = lumit_ml::speech::cluster(&all, count);
        let mut votes: BTreeMap<u32, BTreeMap<Uuid, usize>> = BTreeMap::new();
        for (file, given) in self.given.iter().chain([&speakers]).enumerate() {
            for (voice, speaker) in given.iter().enumerate() {
                if let Some(cluster) = clusters.get(file).and_then(|c| c.get(voice)) {
                    *votes
                        .entry(*cluster)
                        .or_default()
                        .entry(*speaker)
                        .or_default() += 1;
                }
            }
        }
        let mut chosen: BTreeMap<u32, Uuid> = BTreeMap::new();
        let newest = clusters.last().cloned().unwrap_or_default();
        let ids: Vec<Uuid> = newest
            .iter()
            .map(|cluster| {
                if let Some(id) = chosen.get(cluster) {
                    return *id;
                }
                let id = votes
                    .get(cluster)
                    .and_then(|v| v.iter().max_by_key(|(_, n)| **n).map(|(id, _)| *id))
                    .unwrap_or_else(|| self.make(template));
                chosen.insert(*cluster, id);
                id
            })
            .collect();
        if partial {
            for (voice, id) in voices.into_iter().zip(&ids) {
                self.preview.entry(*id).or_insert(voice);
            }
        } else {
            self.heard.push(voices);
            self.given.push(ids.clone());
        }
        ids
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
