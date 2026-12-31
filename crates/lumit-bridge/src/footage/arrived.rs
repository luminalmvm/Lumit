use std::path::Path;

use lumit_share::bulk::Wanted;
use uuid::Uuid;

use super::{footage, here, Asking, Carrier, Here, Tell, Told};

impl Carrier {
    pub(super) fn arrived(&self, wanted: &Wanted, path: &Path, tell: &Tell) -> bool {
        let place = |item: Uuid| {
            let path = path.to_string_lossy().into_owned();
            self.store.place_media(&[(item, path)]);
        };
        let mut placed = false;
        let doc = self.store.snapshot();
        match wanted {
            Wanted::StandIn { item } => {
                if footage(&doc, *item).is_some_and(|f| here(f) == Here::Missing) {
                    place(*item);
                    placed = true;
                }
            }
            Wanted::Original { item } => {
                let print = footage(&doc, *item).and_then(|f| f.media.fingerprint.clone());
                let same = match (print, lumit_project::fingerprint_path(path)) {
                    (Some(wanted), Ok(got)) => wanted.likely_same_content(&got),
                    (None, Ok(_)) => true,
                    _ => false,
                };
                if same {
                    place(*item);
                    placed = true;
                } else {
                    let _ = std::fs::remove_file(path);
                    if let Ok(mut refused) = self.refused.lock() {
                        refused.insert(wanted.clone());
                    }
                }
            }
            Wanted::Part { .. } => {}
            Wanted::Analysis { id } => {
                if self.take_in(&doc, *id, path) {
                    tell(Told::Placed);
                }
            }
            Wanted::Export { job } => {
                if let Ok(mut asked) = self.asked.lock() {
                    if asked.0 == *job {
                        let dest = asked.1.clone();
                        let moved = lumit_ingress::files::rename(path, &dest).is_ok()
                            || (std::fs::copy(path, &dest).is_ok()
                                && std::fs::remove_file(path).is_ok());
                        asked.2 = if moved {
                            Asking::Done {
                                path: dest.to_string_lossy().into_owned(),
                            }
                        } else {
                            Asking::Failed { why: String::new() }
                        };
                    }
                }
            }
        }
        tell(Told::Changed);
        placed
    }
}
