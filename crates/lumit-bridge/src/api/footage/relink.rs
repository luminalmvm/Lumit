use super::*;

impl FootageReference {
    #[frb(sync)]
    pub fn relink(&self, path: String) -> Result<(), BridgeError> {
        if path.trim().is_empty() {
            return Err(BridgeError::MediaPathUnresolved);
        }

        #[cfg_attr(not(feature = "media"), allow(unused_mut))]
        let mut picked = PathBuf::from(&path);
        let proj = self.project()?;

        #[cfg(feature = "media")]
        let mut repointed: Vec<lumit_media::sequence::MediaSource> = Vec::new();

        let ops = {
            let p = proj.read().map_err(|_| BridgeError::ReadFailed)?;
            let doc = p.store.snapshot();

            match doc.item(self.id).ok_or(BridgeError::InvalidItem)? {
                lumit_core::model::ProjectItem::Footage(_) => {}
                _ => return Err(BridgeError::InvalidItem),
            }

            #[cfg(feature = "media")]
            let mut span_name = None;
            #[cfg(feature = "media")]
            if matches!(
                doc.item(self.id),
                Some(lumit_core::model::ProjectItem::Footage(f)) if f.sequence.is_some()
            ) {
                if let Some(run) = lumit_media::sequence::detect(&picked) {
                    span_name = Some(run.display_name());
                    picked = run.first;
                }
            }

            let folder = picked.parent().map(std::path::Path::to_path_buf);
            let project_dir = p.path.as_deref().and_then(|p| p.parent());

            let mapping = match doc.item(self.id) {
                Some(lumit_core::model::ProjectItem::Footage(target)) => {
                    Self::stored_path(&p, target)
                        .and_then(|old| lumit_project::path_mapping(&old, &picked))
                }
                _ => None,
            };

            let mut ops = Vec::new();
            for item in &doc.items {
                let lumit_core::model::ProjectItem::Footage(other) = item else {
                    continue;
                };
                let is_target = other.id == self.id;

                let candidate = if is_target {
                    picked.clone()
                } else {
                    if Self::resolve_path(&p, other).is_some_and(|p| p.is_file()) {
                        continue;
                    }

                    let moved = mapping
                        .as_ref()
                        .zip(Self::stored_path(&p, other))
                        .and_then(|(mapping, old)| lumit_project::apply_mapping(mapping, &old));
                    let beside = folder.as_ref().map(|folder| {
                        let name = lumit_project::file_name_of(&other.media.relative_path)
                            .unwrap_or(other.name.as_str());
                        folder.join(name)
                    });
                    let Some(candidate) = moved
                        .into_iter()
                        .chain(beside)
                        .find(|candidate| candidate.is_file())
                    else {
                        continue;
                    };
                    candidate
                };

                let mut media = other.media.clone();
                media.absolute_path = candidate.to_string_lossy().into_owned();
                if let Some(dir) = project_dir {
                    if let Some(rel) = lumit_project::relative_between(dir, &candidate) {
                        media.relative_path = rel;
                    }
                }
                media.fingerprint = lumit_project::fingerprint_path(&candidate).ok();
                let same_file = Self::resolve_path(&p, other).as_ref() == Some(&candidate);

                #[cfg(feature = "media")]
                if let Some(name) = span_name.as_ref().filter(|_| is_target) {
                    let was = Self::stored_path(&p, other).map(|first| {
                        lumit_media::sequence::Run {
                            pattern: PathBuf::new(),
                            start: 0,
                            count: 1,
                            first,
                        }
                        .display_name()
                    });
                    let automatic = was.is_some_and(|was| {
                        was.len() == other.name.len()
                            && was.contains('[')
                            && was
                                .bytes()
                                .zip(other.name.bytes())
                                .all(|(a, b)| a == b || (a.is_ascii_digit() && b.is_ascii_digit()))
                    });
                    if automatic && *name != other.name {
                        ops.push(lumit_core::ops::Op::RenameItem {
                            id: other.id,
                            name: name.clone(),
                        });
                    }
                }
                #[cfg(feature = "media")]
                repointed.push(lumit_media::sequence::MediaSource {
                    path: candidate,
                    sequence_fps: other.sequence_fps(),
                    source_layer: other.source_layer,
                    render_pass: other.interpretation.render_pass.clone(),
                    interpret: lumit_render::source::interpretation(other),
                    stamp: None,
                });

                if !same_file || media.fingerprint != other.media.fingerprint {
                    let (now, was) = (&media.fingerprint, &other.media.fingerprint);
                    let changed = now.as_ref().zip(was.as_ref());
                    let changed =
                        changed.is_some_and(|(a, b)| a.head_tail_hash != b.head_tail_hash);
                    ops.push(lumit_core::ops::Op::SetMediaRef {
                        id: other.id,
                        media: Box::new(media),
                    });
                    if changed && doc.transcripts.contains_key(&other.id) {
                        ops.push(lumit_core::ops::Op::EditTranscript {
                            item: other.id,
                            edit: Box::new(lumit_core::transcript::TranscriptEdit::Set(None)),
                        });
                    }
                }
            }
            ops
        };

        let op = match ops.len() {
            0 | 1 => ops.into_iter().next(),
            _ => Some(lumit_core::ops::Op::Batch { ops }),
        };
        if let Some(op) = op {
            let proj = proj.write().map_err(|_| BridgeError::WriteFailed)?;
            proj.store.commit(op).map_err(BridgeError::OpError)?;
        }

        #[cfg(feature = "media")]
        for src in &repointed {
            crate::probe::request(src);
        }
        Ok(())
    }
}
