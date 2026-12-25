//! Fresh links for the later pieces of a divided link.

use std::collections::HashMap;

use super::*;

type Pieces = Vec<Vec<(usize, usize)>>;

/// Give the later pieces of a divided link an id of their own.
///
/// A cut or an overwrite leaves both pieces of a clip carrying its link, so a
/// razor through a picture clip and its sound leaves four clips sharing one
/// id. On the row with the most pieces of a link the first keeps it and the
/// second, third and so on take a fresh one each. The pieces on every other
/// row take the id of the piece they play over, so the later halves pair up
/// with each other and with nothing else.
#[frb(ignore)]
pub(super) fn relink(rows: &mut [Row]) {
    let mut pieces: Vec<(Uuid, Pieces)> = Vec::new();
    let mut places: HashMap<Uuid, usize> = HashMap::new();
    for (r, row) in rows.iter().enumerate() {
        let mut order: Vec<usize> = (0..row.clips.len()).collect();
        order.sort_by_key(|i| row.clips[*i].place_start);
        for i in order {
            let Some(link) = row.clips[i].link else {
                continue;
            };
            let at = *places.entry(link).or_insert_with(|| {
                pieces.push((link, Vec::new()));
                pieces.len() - 1
            });
            let on = &mut pieces[at].1;
            match on.last_mut().filter(|held| held[0].0 == r) {
                Some(held) => held.push((r, i)),
                None => on.push(vec![(r, i)]),
            }
        }
    }
    for (link, on) in pieces {
        let most = on.iter().map(Vec::len).max().unwrap_or(0);
        let Some(lead) = on.iter().find(|held| held.len() == most && most > 1) else {
            continue;
        };
        let span = |(r, i): (usize, usize)| {
            let clip: &Clip = &rows[r].clips[i];
            (clip.place_start.to_f64(), clip.place_end().to_f64())
        };
        let leads: Vec<(f64, f64)> = lead.iter().map(|at| span(*at)).collect();
        let mut ids = vec![link];
        ids.resize_with(most, Uuid::now_v7);
        let mut given: Vec<(usize, usize, Uuid)> = Vec::new();
        for held in &on {
            let mut from = 0;
            for (nth, at) in held.iter().enumerate() {
                let (start, end) = span(*at);
                let shared = |j: &usize| leads[*j].1.min(end) - leads[*j].0.max(start);
                let left = most + nth + 1 - held.len();
                let best =
                    (from..left).max_by(|a, b| shared(a).total_cmp(&shared(b)).then(b.cmp(a)));
                let best = best.unwrap_or(from);
                given.push((at.0, at.1, ids[best]));
                from = best + 1;
            }
        }
        for (r, i, id) in given {
            rows[r].clips[i].link = Some(id);
        }
    }
}
