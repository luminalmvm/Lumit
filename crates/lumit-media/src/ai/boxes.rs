use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::SystemTime;

use super::AiDocument;

const DOCUMENTS: usize = 8;

type Stamp = (PathBuf, u64, Option<SystemTime>);
type Boxes = Vec<Vec<Vec<Option<[u32; 4]>>>>;
type Key = (Stamp, bool);

fn held() -> &'static Mutex<Vec<(Key, Boxes)>> {
    static HELD: OnceLock<Mutex<Vec<(Key, Boxes)>>> = OnceLock::new();
    HELD.get_or_init(|| Mutex::new(Vec::new()))
}

fn stamp(path: &Path) -> Option<Stamp> {
    let len = lumit_ingress::files::len(path).ok()?;
    let at = lumit_ingress::files::modified(path).ok();
    Some((path.to_path_buf(), len, at))
}

pub(super) fn remember(path: &Path, groups: bool, doc: &AiDocument) {
    let (Some(stamp), Ok(mut held)) = (stamp(path), held().lock()) else {
        return;
    };
    let boxes = doc
        .artboards
        .iter()
        .map(|board| {
            let layers = board.layers.iter();
            layers
                .map(|layer| layer.pieces.iter().map(|p| p.bounds).collect())
                .collect()
        })
        .collect();
    held.retain(|((s, cut), _)| s.0 != stamp.0 || *cut != groups);
    held.push(((stamp, groups), boxes));
    if held.len() > DOCUMENTS {
        held.remove(0);
    }
}

pub(super) fn of(path: &Path, artboard: u32, index: u32, run: super::AiPart) -> Option<[u32; 4]> {
    let super::AiPart::Piece {
        index: piece,
        groups,
    } = run
    else {
        return None;
    };
    let key = (stamp(path)?, groups);
    let look = |held: &[(Key, Boxes)]| {
        let (_, boxes) = held.iter().find(|(k, _)| *k == key)?;
        *boxes
            .get(usize::try_from(artboard).ok()?)?
            .get(usize::try_from(index).ok()?)?
            .get(usize::try_from(piece).ok()?)?
    };
    if let Some(found) = look(&held().lock().ok()?) {
        return Some(found);
    }
    let reading = reading(&key)?;
    let _one = reading.lock().ok()?;
    if let Some(found) = look(&held().lock().ok()?) {
        return Some(found);
    }
    super::open_sublayers(path, key.1).ok()?;
    look(&held().lock().ok()?)
}

fn reading(key: &Key) -> Option<Arc<Mutex<()>>> {
    static READING: Mutex<Vec<(Key, Arc<Mutex<()>>)>> = Mutex::new(Vec::new());
    let mut all = READING.lock().ok()?;
    all.retain(|(_, lock)| Arc::strong_count(lock) > 1);
    if let Some((_, lock)) = all.iter().find(|(k, _)| k == key) {
        return Some(Arc::clone(lock));
    }
    let lock = Arc::new(Mutex::new(()));
    all.push((key.clone(), Arc::clone(&lock)));
    Some(lock)
}
