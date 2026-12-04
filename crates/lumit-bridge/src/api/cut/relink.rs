//! Fresh links for the later pieces of a divided link.

use super::*;
use std::collections::HashMap;

/// Give the later pieces of a divided link an id of their own.
///
/// A cut or an overwrite leaves both pieces of a clip carrying its link, so a
/// razor through a picture clip and its sound leaves four clips sharing one
/// id. On each row the first clip of a link keeps it and the second, third
/// and so on take a fresh one each, the same fresh one on every row, so the
/// later halves pair up with each other and with nothing else.
#[frb(ignore)]
pub(super) fn relink(rows: &mut [Row]) {
    // A link, and the ids its later pieces have been given so far.
    let mut fresh: HashMap<Uuid, Vec<Uuid>> = HashMap::new();
    for row in rows {
        let mut order: Vec<usize> = (0..row.clips.len())
            .filter(|&i| row.clips[i].link.is_some())
            .collect();
        order.sort_by_key(|i| row.clips[*i].place_start);
        let mut seen = HashMap::<Uuid, usize>::new();
        for i in order {
            let Some(link) = row.clips[i].link else {
                continue;
            };
            let count = seen.entry(link).or_default();
            let nth = *count;
            *count += 1;
            if nth == 0 {
                continue;
            }
            let ids = fresh.entry(link).or_default();
            while ids.len() < nth {
                ids.push(Uuid::now_v7());
            }
            row.clips[i].link = Some(ids[nth - 1]);
        }
    }
}
