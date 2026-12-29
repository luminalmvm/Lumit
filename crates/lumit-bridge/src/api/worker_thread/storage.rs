use super::*;

/// How often the drive the disk cache is on is asked for its free space.
const DISK_ROOM_EVERY: std::time::Duration = std::time::Duration::from_secs(5);

/// Keep the disk tier pointed at the right folder and inside its budget, and
/// mirror what it holds (docs/06 §5.4).
#[frb(ignore)]
pub(super) fn sync_disk(state: &mut WorkerState) {
    let (epoch, location) = crate::framecache::disk::location();
    let kept = &mut state.disk_sent.root;
    let root = crate::framecache::preview_enabled()
        .then(|| disk_root(&state.project, kept, epoch, &location))
        .flatten();
    let moved = state.disk_sent.follow(
        &mut state.disk,
        crate::framecache::disk::budget(),
        (epoch, root),
        crate::framecache::disk::room,
    );
    if moved {
        let root = state.disk_sent.location.1.as_deref();
        crate::framecache::disk::publish_root(root.map(|r| r.to_string_lossy().into_owned()));
        state.disk_wanted.clear();
        state.unparked.clear();
        // A different folder holds different frames, so there may be something
        // to promote again — and everything held is unparked as far as the new
        // folder is concerned, thus there is a backup to make.
        state.fill_exhausted = false;
        state.backup_exhausted = false;
    }
    let clears = crate::framecache::disk::clears();
    if clears != state.seen_disk_clears && state.disk.clear() {
        state.seen_disk_clears = clears;
        state.disk_wanted.clear();
        state.unparked.clear();
        lumit_render::sim::spill::clear();
    }
    let (disk_used, disk_entries) = state.disk.stats();
    crate::framecache::disk::publish(disk_used, disk_entries);
}

#[frb(ignore)]
pub(super) struct DiskSent {
    pub(super) budget: u64,
    pub(super) room: Option<u64>,
    pub(super) location: (u64, Option<std::path::PathBuf>),
    room_asked: web_time::Instant,
    root: crate::project_cache::KeptRoot,
}

impl DiskSent {
    pub(super) fn new() -> Self {
        Self {
            budget: 0,
            room: None,
            location: (u64::MAX, None),
            room_asked: crate::turns::long_ago(DISK_ROOM_EVERY),
            root: crate::project_cache::KeptRoot::default(),
        }
    }

    pub(super) fn follow(
        &mut self,
        disk: &mut lumit_render::diskio::DiskIo,
        budget: u64,
        location: (u64, Option<std::path::PathBuf>),
        room: impl Fn(&std::path::Path, u64) -> u64,
    ) -> bool {
        let moved = location != self.location;
        if budget != self.budget {
            if moved && !disk.set_root(None) || !disk.set_cap(budget) {
                return false;
            }
            self.budget = budget;
        }
        if moved {
            if !disk.set_root(location.1.clone()) {
                return false;
            }
            self.location = location;
            self.room = None;
            self.room_asked = crate::turns::long_ago(DISK_ROOM_EVERY);
        }
        // The drive is asked now and then rather than every turn, and the answer
        // only sent on when it has moved by more than a frame or two.
        if self.room_asked.elapsed() >= DISK_ROOM_EVERY {
            if let Some(used) = disk.used_once_open() {
                let root = self.location.1.as_deref();
                let room = root.map_or(u64::MAX, |r| room(r, used));
                let changed = |sent| room.abs_diff(sent) > 256 << 20;
                if self.room.is_none_or(changed) && disk.set_room(room) {
                    self.room = Some(room);
                }
                self.room_asked = web_time::Instant::now();
            }
        }
        moved
    }
}

/// Where this project's parked frames belong, for the location the user chose.
///
/// `None` means the tier stays off — only possible on a platform with no home
/// directory at all, since an unsaved project falls back to the application's
/// own cache folder rather than losing the tier (a project caches from the
/// moment it is created; the document's id is in the `.lum` and survives every
/// save, so its frames are still there tomorrow).
#[frb(ignore)]
fn disk_root(
    project: &ProjectReference,
    kept: &mut crate::project_cache::KeptRoot,
    epoch: u64,
    location: &crate::framecache::disk::Location,
) -> Option<std::path::PathBuf> {
    let project = project.state().ok()?;
    let project = project.read().ok()?;
    kept.root(&project, epoch, location)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests;
