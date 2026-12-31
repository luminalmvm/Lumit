use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex, PoisonError};
use std::time::Duration;

use lumit_render::standin::Smaller;

static MAKING: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());
static MADE: Condvar = Condvar::new();

struct Turn<'a>(&'a Path);

impl<'a> Turn<'a> {
    fn take(dest: &'a Path, stop: &AtomicBool) -> Option<Self> {
        let mut making = MAKING.lock().unwrap_or_else(PoisonError::into_inner);
        while making.iter().any(|path| path == dest) {
            if stop.load(Ordering::Relaxed) {
                return None;
            }
            making = MADE
                .wait_timeout(making, Duration::from_millis(100))
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
        making.push(dest.to_path_buf());
        Some(Self(dest))
    }
}

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        let mut making = MAKING.lock().unwrap_or_else(PoisonError::into_inner);
        making.retain(|path| path != self.0);
        drop(making);
        MADE.notify_all();
    }
}

pub(super) fn made(
    source: &Path,
    dest: &Path,
    parts: Option<&[(usize, usize)]>,
    smaller: Smaller,
    stop: &AtomicBool,
) -> bool {
    let turn = Turn::take(dest, stop);
    turn.is_some() && (dest.is_file() || encode(source, dest, parts, smaller, stop))
}

/// Encode a stand-in of `source` at `dest`, to one side first so a file at
/// `dest` is always a whole one.
#[cfg(feature = "media")]
fn encode(
    source: &Path,
    dest: &Path,
    parts: Option<&[(usize, usize)]>,
    smaller: Smaller,
    stop: &AtomicBool,
) -> bool {
    let Some(folder) = dest.parent() else {
        return false;
    };
    let name = dest.file_name().unwrap_or_default().to_string_lossy();
    let making = folder.join(format!("making-{name}"));
    let made = std::fs::create_dir_all(folder).is_ok()
        && lumit_render::standin::transcode(source, &making, parts, smaller, stop, &mut |_, _| {})
            .is_ok()
        && !stop.load(Ordering::Relaxed)
        && lumit_ingress::files::rename(&making, dest).is_ok();
    if !made {
        let _ = std::fs::remove_file(&making);
    }
    made
}

#[cfg(not(feature = "media"))]
fn encode(_: &Path, _: &Path, _: Option<&[(usize, usize)]>, _: Smaller, _: &AtomicBool) -> bool {
    false
}
