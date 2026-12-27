use std::{
    collections::HashMap,
    fs::DirEntry,
    path::{Path, PathBuf},
    sync::{LazyLock, Mutex, MutexGuard, PoisonError},
    time::{Duration, SystemTime},
};

use serde_json::Value;

#[derive(Clone)]
pub(crate) struct Facts {
    pub(crate) name: String,
    pub(crate) keyed: bool,
    pub(crate) audio_only: Option<bool>,
    pub(crate) has_animators: Option<bool>,
    kind: Option<String>,
    single: Option<bool>,
}

type Stamp = (u64, SystemTime);
type Kept = HashMap<PathBuf, (Stamp, Option<Facts>)>;

const SETTLED: Duration = Duration::from_secs(2);

static KEPT: LazyLock<Mutex<Kept>> = LazyLock::new(|| Mutex::new(Kept::new()));

fn kept() -> MutexGuard<'static, Kept> {
    KEPT.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(crate) fn of(entry: &DirEntry, path: &Path) -> Option<Facts> {
    let stamp = stamp_of(entry, path);
    if let Some((was, facts)) = kept().get(path) {
        if Some(*was) == stamp {
            return facts.clone();
        }
    }
    let text = std::fs::read_to_string(path).ok()?;
    let facts = read(&text, path);
    let settled = stamp.filter(|(_, modified)| modified.elapsed().is_ok_and(|age| age > SETTLED));
    match settled {
        Some(stamp) => kept().insert(path.to_path_buf(), (stamp, facts.clone())),
        None => kept().remove(path),
    };
    facts
}

pub(crate) fn holds_one(path: &Path, name: &str) -> bool {
    let stamp = match kept().get(path) {
        Some((_, None)) => return false,
        Some((stamp, Some(facts))) => {
            if facts.kind.as_deref() != Some(name) {
                return false;
            }
            if let Some(single) = facts.single {
                return single;
            }
            Some(*stamp)
        }
        None => None,
    };
    let Ok(text) = std::fs::read_to_string(path) else {
        return false;
    };
    let single = is_one(&text, name);
    if let Some((was, Some(facts))) = kept().get_mut(path) {
        if Some(*was) == stamp {
            facts.single = Some(single);
        }
    }
    single
}

fn is_one(text: &str, name: &str) -> bool {
    if !text.contains(name) {
        return false;
    }
    lumit_core::preset::from_json(text).is_ok_and(|preset| {
        preset.wiring.is_none()
            && preset.effects.iter().all(|e| e.effect.match_name == name)
            && (preset.effects.len() == 1
                || lumit_core::fx::effects::particulate::systems::one_effect(&preset.effects))
    })
}

fn stamp_of(entry: &DirEntry, path: &Path) -> Option<Stamp> {
    let mut file = entry.metadata().ok()?;
    if file.is_symlink() {
        file = std::fs::metadata(path).ok()?;
    }
    Some((file.len(), file.modified().ok()?))
}

fn read(text: &str, path: &Path) -> Option<Facts> {
    #[derive(serde::Deserialize)]
    struct Named {
        name: Option<String>,
        effects: Option<Value>,
        nodes: Option<Value>,
        transform: Option<Value>,
        animators: Option<Value>,
    }
    let named: Named = serde_json::from_str(text).ok()?;
    if !named
        .effects
        .as_ref()
        .or(named.nodes.as_ref())
        .is_some_and(Value::is_array)
    {
        return None;
    }
    let name = named
        .name
        .filter(|n| !n.trim().is_empty())
        .or_else(|| Some(path.file_stem()?.to_string_lossy().into_owned()))?;
    let audio_only = named.effects.as_ref().and_then(Value::as_array).map(|fx| {
        !fx.is_empty()
            && fx.iter().all(|effect| {
                effect
                    .pointer("/effect/match_name")
                    .and_then(Value::as_str)
                    .is_some_and(lumit_core::fx::builtins::is_audio_effect)
            })
    });
    Some(Facts {
        audio_only,
        has_animators: (named.animators.as_ref())
            .and_then(Value::as_array)
            .map(|animators| !animators.is_empty()),
        name,
        keyed: named.transform.is_some() || named.animators.is_some(),
        kind: named.effects.as_ref().and_then(kind_of),
        single: None,
    })
}

fn kind_of(effects: &Value) -> Option<String> {
    let mut kinds = (effects.as_array()?.iter())
        .map(|effect| effect.pointer("/effect/match_name").and_then(Value::as_str));
    let first = kinds.next()??;
    kinds
        .all(|kind| kind == Some(first))
        .then(|| first.to_owned())
}
