use std::collections::HashMap;
use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use lumit_core::connections::permits;
use lumit_ingress::files::rename;

const PREFIX: &str = ".lumit-export-";
const LOCK: &str = ".lock";
const FRAMES: &str = ".frames";
const NEW: Duration = Duration::from_secs(60);
const KEPT: Duration = Duration::from_secs(7 * 24 * 60 * 60);
const WAITS: usize = 10;

pub(super) struct Folder {
    lock: Option<File>,
    folder: PathBuf,
}

impl Drop for Folder {
    fn drop(&mut self) {
        self.lock.take();
        if !self.folder.as_os_str().is_empty() {
            let _ = std::fs::remove_dir_all(&self.folder);
        }
    }
}

impl Folder {
    pub(super) fn beside(dir: &Path) -> Result<Self, String> {
        let make = || -> io::Result<Self> {
            let made = tempfile::Builder::new().prefix(PREFIX).tempdir_in(dir)?;
            let mut folder = Self {
                lock: None,
                folder: made.keep(),
            };
            let lock = File::create(folder.path().join(LOCK))?;
            let _ = lock.try_lock();
            folder.lock = Some(lock);
            Ok(folder)
        };
        make().map_err(|e| e.to_string())
    }

    pub(super) fn left_at(folder: &Path) -> Option<(Self, Vec<u8>)> {
        if !permits(folder) || !folder.file_name()?.to_string_lossy().starts_with(PREFIX) {
            return None;
        }
        let frames = std::fs::read(folder.join(FRAMES)).ok()?;
        let lock = File::options().write(true).open(folder.join(LOCK)).ok()?;
        if lock.try_lock().is_err() || lock.metadata().map_or(true, |m| m.len() > 0) {
            return None;
        }
        let folder = Self {
            lock: Some(lock),
            folder: folder.to_path_buf(),
        };
        Some((folder, frames))
    }

    pub(super) fn describe(&self, frames: &[u8]) -> Result<(), String> {
        std::fs::write(self.path().join(FRAMES), frames).map_err(|e| e.to_string())
    }

    pub(super) fn path(&self) -> &Path {
        &self.folder
    }

    pub(super) fn bytes(&self) -> u64 {
        std::fs::read_dir(self.path())
            .into_iter()
            .flatten()
            .filter_map(|entry| entry.ok()?.metadata().ok())
            .map(|meta| meta.len())
            .sum()
    }

    pub(super) fn deliver(mut self, chosen: &Path) -> (Landed, Result<(), String>) {
        if let Some(lock) = self.lock.take() {
            let _ = lock.set_len(1);
        }
        let _ = std::fs::remove_file(self.path().join(FRAMES));
        let moves =
            std::fs::remove_file(self.path().join(LOCK)).and_then(|()| moves(self.path(), chosen));
        match moves {
            Ok(moves) => self.place(moves, chosen, |_, to| settled(to)),
            Err(e) => (
                Landed::default(),
                Err(self.keep(chosen, vec![e.to_string()])),
            ),
        }
    }

    fn place(
        self,
        moves: Vec<Move>,
        chosen: &Path,
        ready: impl Fn(&Path, &Path) -> io::Result<()>,
    ) -> (Landed, Result<(), String>) {
        let (mut landed, mut refused, mut kept) = (Landed::default(), Vec::new(), Vec::new());
        for file in whole_files(moves, |(_, to)| to) {
            let each = |act: &dyn Fn(&Path, &Path) -> io::Result<()>| {
                file.iter()
                    .find_map(|(from, to)| Some((to, act(from, to).err()?)))
            };
            let Some((target, why)) = each(&ready).or_else(|| each(&rename)) else {
                landed
                    .files
                    .extend(file.into_iter().map(|(_, to)| to).min());
                continue;
            };
            let why = could_not_replace(target, &why);
            landed.failed.push(target.clone());
            if let [(from, to)] = &file[..] {
                let free = free_name(to);
                if rename(from, &free).is_ok() {
                    refused.push(format!("{why}. Saved as {}", name(&free)));
                    continue;
                }
            }
            kept.push(why);
        }
        if !kept.is_empty() {
            refused.push(self.keep(chosen, kept));
        }
        let moved = if refused.is_empty() {
            Ok(())
        } else {
            Err(refused.join("; "))
        };
        (landed, moved)
    }

    fn keep(mut self, chosen: &Path, why: Vec<String>) -> String {
        let hidden = std::mem::take(&mut self.folder);
        let kept = free_name(&chosen.with_extension(""));
        let kept = rename(&hidden, &kept).map_or(hidden, |()| kept);
        format!("{}. Saved in {}", why.join("; "), name(&kept))
    }
}

#[derive(Default)]
pub struct Landed {
    pub files: Vec<PathBuf>,
    pub failed: Vec<PathBuf>,
}

type Move = (PathBuf, PathBuf);

pub(super) fn whole_files<T>(files: Vec<T>, path: impl Fn(&T) -> &PathBuf) -> Vec<Vec<T>> {
    let mut whole: Vec<Vec<T>> = Vec::new();
    let mut at = HashMap::new();
    for file in files {
        let next = whole.len();
        let n = *at.entry(numbered(path(&file))).or_insert(next);
        match whole.get_mut(n) {
            Some(parts) => parts.push(file),
            None => whole.push(vec![file]),
        }
    }
    whole
}

fn numbered(path: &Path) -> PathBuf {
    let extension = path.extension().unwrap_or_default();
    let stem = Path::new(path.file_stem().unwrap_or_default());
    let number = stem.extension().unwrap_or_default().as_encoded_bytes();
    if number.len() < 5 || !number.iter().all(u8::is_ascii_digit) {
        return path.to_path_buf();
    }
    path.with_file_name(stem.with_extension(extension))
}

fn moves(folder: &Path, chosen: &Path) -> io::Result<Vec<Move>> {
    let dir = chosen.parent().unwrap_or_else(|| Path::new(""));
    let mut moves = std::fs::read_dir(folder)?
        .map(|file| file.map(|f| (f.path(), dir.join(f.file_name()))))
        .filter(|file| !file.as_ref().is_ok_and(|(from, _)| from.is_dir()))
        .collect::<io::Result<Vec<_>>>()?;
    moves.sort_by_cached_key(|(_, to)| (to.file_name() == chosen.file_name(), to.clone()));
    Ok(moves)
}

pub fn finish_moving(folder: &Path, chosen: &Path, over: bool) -> Option<Result<(), String>> {
    let ours = folder.file_name()?.to_string_lossy().starts_with(PREFIX);
    if !ours || !permits(folder) || !permits(chosen) || folder.join(FRAMES).exists() {
        return None;
    }
    match std::fs::metadata(folder.join(LOCK)) {
        Ok(lock) if lock.len() > 0 => std::fs::remove_file(folder.join(LOCK)).ok()?,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        _ => return None,
    }
    let moves = moves(folder, chosen).ok()?;
    if moves.is_empty() {
        let _ = std::fs::remove_dir(folder);
        return None;
    }
    let folder = Folder {
        lock: None,
        folder: folder.to_path_buf(),
    };
    let at = |path: &Path| std::fs::metadata(path).and_then(|m| m.modified()).ok();
    let (_, moved) = folder.place(moves, chosen, |from, to| {
        if to.exists() && (!over || at(to) > at(from)) {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        settled(to)
    });
    Some(moved)
}

pub(in crate::export) fn could_not_replace(target: &Path, why: &io::Error) -> String {
    let name = name(target);
    match why.raw_os_error() {
        Some(code @ (32 | 33)) if cfg!(windows) => format!("{name} is in use (os error {code})"),
        _ => format!("{name}: {why}"),
    }
}

fn name(path: &Path) -> std::borrow::Cow<'_, str> {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
}

fn free_name(path: &Path) -> PathBuf {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let extension = path
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()))
        .unwrap_or_default();
    (1..)
        .map(|n| path.with_file_name(format!("{stem}_{n}{extension}")))
        .find(|free| !free.exists())
        .unwrap_or_else(|| path.to_path_buf())
}

fn settled(target: &Path) -> io::Result<()> {
    for _ in 0..WAITS {
        if replaceable(target).is_ok() {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    replaceable(target)
}

pub(super) fn replaceable(target: &Path) -> io::Result<()> {
    let meta = match std::fs::metadata(target) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        meta => meta?,
    };
    if meta.is_dir() {
        return Err(io::ErrorKind::IsADirectory.into());
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const DELETE: u32 = 0x0001_0000;
        const SHARE_ALL: u32 = 7;
        if meta.permissions().readonly() {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        File::options()
            .access_mode(DELETE)
            .share_mode(SHARE_ALL)
            .open(target)?;
    }
    Ok(())
}

fn ours(dir: &Path) -> impl Iterator<Item = PathBuf> {
    let entries = std::fs::read_dir(dir).into_iter().flatten().flatten();
    entries
        .filter(|entry| {
            entry.file_name().to_string_lossy().starts_with(PREFIX)
                && entry.file_type().is_ok_and(|kind| kind.is_dir())
        })
        .map(|entry| entry.path())
}

pub fn clear_left(dir: &Path, all: bool) {
    if !permits(dir) {
        return;
    }
    for folder in ours(dir) {
        let Ok(lock) = File::options().write(true).open(folder.join(LOCK)) else {
            continue;
        };
        let made = lock.metadata().and_then(|meta| meta.modified());
        let kept = !all && folder.join(FRAMES).exists();
        let wait = if kept { KEPT } else { NEW };
        let settled = made.is_ok_and(|at| {
            SystemTime::now()
                .duration_since(at)
                .is_ok_and(|age| age > wait)
        });
        if settled && lock.try_lock().is_ok() && lock.metadata().is_ok_and(|m| m.len() == 0) {
            drop(lock);
            let _ = std::fs::remove_dir_all(folder);
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    fn left(dir: &Path) -> Vec<String> {
        let mut names: Vec<_> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    fn finished(dir: &Path, names: &[&str]) -> Folder {
        let folder = Folder::beside(dir).unwrap();
        for name in names {
            std::fs::write(folder.path().join(name), b"finished").unwrap();
        }
        folder
    }

    #[test]
    fn a_finished_export_that_cannot_replace_its_target_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("shot.mp4");
        std::fs::create_dir(&out).unwrap();
        let why = finished(dir.path(), &["shot.mp4"])
            .deliver(&out)
            .1
            .unwrap_err();
        assert!(why.contains("Saved as shot_1.mp4"), "{why}");
        assert_eq!(left(dir.path()), ["shot.mp4", "shot_1.mp4"]);
        let kept = std::fs::read(dir.path().join("shot_1.mp4")).unwrap();
        assert_eq!(kept, b"finished");
    }

    #[test]
    fn an_export_ended_while_its_files_were_moving_is_finished_later() {
        let dir = tempfile::tempdir().unwrap();
        let chosen = dir.path().join("shot.png");
        let ended = |lock: Option<&[u8]>, names: &[&str]| {
            let mut folder = finished(dir.path(), names);
            folder.lock.take();
            match lock {
                Some(lock) => std::fs::write(folder.path().join(LOCK), lock).unwrap(),
                None => std::fs::remove_file(folder.path().join(LOCK)).unwrap(),
            }
            std::mem::take(&mut folder.folder)
        };
        let stills = ["shot.00002.png", "shot.00003.png"];

        let half = ended(Some(b""), &stills);
        assert!(finish_moving(&half, &chosen, false).is_none());
        std::fs::remove_dir_all(half).unwrap();

        std::fs::write(dir.path().join("shot.00001.png"), b"finished").unwrap();
        let whole = ended(Some(b"1"), &stills);
        finish_moving(&whole, &chosen, false).unwrap().unwrap();
        let three = ["shot.00001.png", "shot.00002.png", "shot.00003.png"];
        assert_eq!(left(dir.path()), three);

        std::fs::write(dir.path().join("shot.00002.png"), b"somebody's").unwrap();
        let late = ended(None, &stills);
        let why = finish_moving(&late, &chosen, false).unwrap().unwrap_err();
        assert!(why.contains("Saved in shot_1"), "{why}");
        let kept = std::fs::read(dir.path().join("shot.00002.png")).unwrap();
        assert_eq!(kept, b"somebody's");
        assert_eq!(left(&dir.path().join("shot_1")), stills);

        let again = ended(None, &stills);
        let was = SystemTime::now() - KEPT;
        for name in stills {
            let old = File::options().write(true).open(again.join(name)).unwrap();
            old.set_modified(was).unwrap();
        }
        assert!(finish_moving(&again, &chosen, true).unwrap().is_err());
        assert_eq!(left(&dir.path().join("shot_2")), stills);

        let again = ended(None, &stills);
        finish_moving(&again, &chosen, true).unwrap().unwrap();
        let kept = std::fs::read(dir.path().join("shot.00002.png")).unwrap();
        assert_eq!(kept, b"finished");
        assert!(finish_moving(&ended(None, &[]), &chosen, true).is_none());
        assert_eq!(left(dir.path()).len(), 5);
    }

    #[test]
    fn a_finished_export_survives_a_missing_lock_file() {
        let dir = tempfile::tempdir().unwrap();
        let folder = finished(dir.path(), &["shot.mp4"]);
        std::fs::remove_file(folder.path().join(LOCK)).unwrap();
        let why = folder.deliver(&dir.path().join("shot.mp4")).1.unwrap_err();
        assert!(why.contains("Saved in shot_1"), "{why}");
        let kept = std::fs::read(dir.path().join("shot_1/shot.mp4")).unwrap();
        assert_eq!(kept, b"finished");
    }

    #[test]
    fn a_file_in_the_way_stops_only_its_own() {
        let dir = tempfile::tempdir().unwrap();
        let set = [
            "shot.00001.png",
            "shot.00002.png",
            "shot.mp4",
            "shot.srt",
            "shot_sound.wav",
        ];
        std::fs::write(dir.path().join("shot.mp4"), b"earlier").unwrap();
        std::fs::create_dir(dir.path().join("shot_sound.wav")).unwrap();
        std::fs::create_dir(dir.path().join("shot.00002.png")).unwrap();
        let out = dir.path().join("shot.mp4");
        let (landed, moved) = finished(dir.path(), &set).deliver(&out);
        let why = moved.unwrap_err();
        assert!(why.contains("Saved as shot_sound_1.wav"), "{why}");
        assert!(why.contains("shot.00002.png: "), "{why}");
        assert!(why.ends_with(". Saved in shot_1"), "{why}");
        let at = ["shot.srt", "shot.mp4"];
        assert_eq!(landed.files, at.map(|name| dir.path().join(name)));
        let refused = ["shot.00002.png", "shot_sound.wav"];
        assert_eq!(landed.failed, refused.map(|name| dir.path().join(name)));
        assert_eq!(std::fs::read(&out).unwrap(), b"finished");
        assert_eq!(left(&dir.path().join("shot_1")), &set[..2]);
        let there = [
            "shot.00002.png",
            "shot.mp4",
            "shot.srt",
            "shot_1",
            "shot_sound.wav",
            "shot_sound_1.wav",
        ];
        assert_eq!(left(dir.path()), there);
    }

    #[test]
    fn a_running_exports_frames_are_not_taken() {
        let dir = tempfile::tempdir().unwrap();
        let mut running = finished(dir.path(), &["a.mp4"]);
        running.describe(b"frames").unwrap();
        assert!(Folder::left_at(running.path()).is_none());
        assert!(running.path().join("a.mp4").exists());
        running.lock.take();
        let (_, frames) = Folder::left_at(running.path()).unwrap();
        assert_eq!(frames, b"frames");
        assert!(Folder::left_at(dir.path()).is_none());
    }

    #[test]
    fn a_crashed_exports_folder_is_cleared_and_a_running_ones_is_not() {
        let dir = tempfile::tempdir().unwrap();
        let long_ago = SystemTime::now() - NEW * 2;
        let running = finished(dir.path(), &["a.mp4"]);
        let crashed = finished(dir.path(), &["b.mp4"]);
        for folder in [&running, &crashed] {
            folder
                .lock
                .as_ref()
                .unwrap()
                .set_modified(long_ago)
                .unwrap();
        }
        let mut crashed = crashed;
        crashed.lock.take();
        let crashed = std::mem::take(&mut crashed.folder);
        std::fs::create_dir(dir.path().join(".lumit-export-mine")).unwrap();
        std::fs::write(crashed.join(FRAMES), b"").unwrap();
        clear_left(dir.path(), false);
        assert!(crashed.exists());
        clear_left(dir.path(), true);
        assert!(!crashed.exists());
        assert!(running.path().join("a.mp4").exists());
        assert!(dir.path().join(".lumit-export-mine").exists());
    }
}
