use super::*;
use lumit_cache::index::{FrameIndex, IndexEntry};
use lumit_render::diskio::DiskIo;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

const GIB: u64 = 1 << 30;

fn cache_claiming(folder: &Path, name: &str, frames: u64) -> PathBuf {
    let root = folder.join(name);
    std::fs::create_dir_all(root.join("frames")).expect("a cache folder");
    let mut index = FrameIndex::open(root.clone());
    for frame in 0..frames {
        let entry = IndexEntry {
            bytes: GIB,
            cost_ms: 16,
            scale_q: 1000,
            last_used: 1,
        };
        index.put(u128::from(frame), entry);
    }
    index.write_snapshot();
    std::fs::File::options()
        .write(true)
        .open(root.join("index.bin"))
        .and_then(|file| file.set_modified(SystemTime::now() - Duration::from_secs(24 * 3600)))
        .expect("last written yesterday");
    root
}

fn wait_for(what: &str, mut done: impl FnMut() -> bool) {
    let began = Instant::now();
    while !done() {
        assert!(began.elapsed() < Duration::from_secs(60), "{what}");
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn open(disk: &mut DiskIo, sent: &mut DiskSent, limit: u64, epoch: u64, root: PathBuf) {
    let location = (epoch, Some(root));
    let room = |_: &Path, used: u64| used + 4 * GIB;
    wait_for("the drive was never asked", || {
        sent.follow(disk, limit, location.clone(), room);
        sent.room.is_some()
    });
}

#[test]
fn opening_a_project_keeps_every_saved_frame_there_is_room_for() {
    let folder = tempfile::tempdir().expect("a folder");
    let other = cache_claiming(folder.path(), "other", 60);
    let small = cache_claiming(folder.path(), "small", 10);
    let big = cache_claiming(folder.path(), "big", 100);
    let mut disk = lumit_render::diskio::spawn(lumit_budget::Ledger::new(), 0);
    let mut sent = DiskSent::new();

    for (epoch, root, frames) in [(0, small, 10), (1, big, 100)] {
        open(&mut disk, &mut sent, 200 * GIB, epoch, root);
        assert_eq!(sent.room, Some((frames + 4) * GIB));

        let last = u128::MAX;
        let bytes = std::sync::Arc::new(vec![0; 8 * 4 * 4]);
        assert!(disk.park(last, 8, 4, false, bytes, 16, 1000));
        wait_for("the last frame was never saved", || disk.contains(last));
        assert_eq!(disk.stats().1, frames + 1, "no saved frame was deleted");
    }
    assert!(
        other.join("index.bin").is_file(),
        "another project's frames fit the limit too"
    );
}

#[test]
fn a_new_folder_and_a_smaller_limit_at_once_leave_the_old_folder_alone() {
    let folder = tempfile::tempdir().expect("a folder");
    let elsewhere = tempfile::tempdir().expect("another folder");
    let other = cache_claiming(folder.path(), "other", 60);
    let own = cache_claiming(folder.path(), "own", 100);
    let mut disk = lumit_render::diskio::spawn(lumit_budget::Ledger::new(), 0);
    let mut sent = DiskSent::new();

    open(&mut disk, &mut sent, 200 * GIB, 0, own.clone());
    let new = elsewhere.path().join("own");
    open(&mut disk, &mut sent, 10 * GIB, 1, new);

    assert_eq!(FrameIndex::open(own).len(), 100);
    assert!(other.join("index.bin").is_file());
}
