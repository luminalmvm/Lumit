use super::*;
use lumit_core::{model::Document, store::DocumentStore};
use std::net::{IpAddr, Ipv4Addr};

#[test]
fn a_limit_makes_a_taker_wait() {
    let (limits, stop) = (Limits::default(), AtomicBool::new(false));
    let start = Instant::now();
    for _ in 0..20 {
        limits.up.take(PIECE, &stop);
    }
    assert!(start.elapsed() < Duration::from_millis(200));

    limits.set(20 * PIECE as u64, 0);
    std::thread::sleep(Duration::from_millis(50));
    let start = Instant::now();
    for _ in 0..40 {
        limits.up.take(PIECE, &stop);
    }
    assert!(start.elapsed() > Duration::from_millis(800));
    assert_eq!(limits.get(), (20 * PIECE as u64, 0));
}

struct Shelf {
    folder: PathBuf,
    file: PathBuf,
    blocked: Uuid,
    making: Duration,
    refused: Mutex<Vec<Wanted>>,
}

impl Footage for Shelf {
    fn make(&self, _: &Wanted, _: &AtomicBool) -> Option<PathBuf> {
        thread::sleep(self.making);
        Some(self.file.clone())
    }

    fn room(&self, wanted: &Wanted) -> Option<PathBuf> {
        let item = wanted.item()?;
        let folder = if item == self.blocked {
            &self.file
        } else {
            &self.folder
        };
        Some(folder.join(format!("{item}.bin")))
    }

    fn told(&self, news: News) {
        if let News::Refused { wanted } = news {
            self.refused.lock().push(wanted);
        }
    }
}

fn shared(
    root: &Path,
    blocked: Uuid,
    making: Duration,
    bytes: usize,
) -> (crate::host::Host, crate::guest::Guest, Arc<Shelf>) {
    let file = root.join("clip.mov");
    fs::create_dir_all(root).unwrap();
    fs::write(&file, vec![7u8; bytes]).unwrap();
    let shelf = |name: &str| {
        Arc::new(Shelf {
            folder: root.join(name),
            file: file.clone(),
            blocked,
            making,
            refused: Mutex::new(Vec::new()),
        })
    };
    let store = || Arc::new(DocumentStore::new(Document::new()));
    let quiet: crate::Events = Arc::new(|_| {});
    let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let host = crate::host::host(
        store(),
        "Host",
        loopback,
        0,
        None,
        None,
        None,
        quiet.clone(),
    );
    let host = host.unwrap();
    host.carry_footage(shelf("host"), Arc::new(Limits::default()));
    let (document, joining) = crate::guest::join(host.invite("127.0.0.1"), "Guest", None).unwrap();
    let guest = joining
        .start(Arc::new(DocumentStore::new(document)), quiet)
        .unwrap();
    let lacks = shelf("guest");
    guest.carry_footage(lacks.clone(), Arc::new(Limits::default()));
    (host, guest, lacks)
}

#[test]
fn a_file_that_cannot_be_written_is_given_up_and_the_next_one_arrives() {
    let root = std::env::temp_dir().join(format!("lumit-bulk-blocked-{}", std::process::id()));
    let (blocked, clear) = (Uuid::now_v7(), Uuid::now_v7());
    let (host, guest, lacks) = shared(&root, blocked, Duration::ZERO, 300_000);
    guest.want(Wanted::Original { item: blocked });
    guest.want(Wanted::Original { item: clear });
    let arrived = lacks.folder.join(format!("{clear}.bin"));
    let start = Instant::now();
    while lacks.refused.lock().is_empty() || !arrived.is_file() {
        assert!(start.elapsed() < Duration::from_secs(20));
        thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(*lacks.refused.lock(), [Wanted::Original { item: blocked }]);
    host.stop();
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn a_guest_that_lacks_hundreds_of_files_is_given_them_all() {
    let root = std::env::temp_dir().join(format!("lumit-bulk-many-{}", std::process::id()));
    let (host, guest, lacks) = shared(&root, Uuid::now_v7(), Duration::from_millis(5), 3_000);
    let items: Vec<Uuid> = (0..400).map(|_| Uuid::now_v7()).collect();
    for item in &items {
        guest.want(Wanted::StandIn { item: *item });
    }
    let start = Instant::now();
    let here = || {
        let here = |item: &&Uuid| lacks.folder.join(format!("{item}.bin")).is_file();
        items.iter().filter(here).count()
    };
    while here() < items.len() {
        assert_eq!(lacks.refused.lock().len(), 0);
        assert!(start.elapsed() < Duration::from_secs(60), "{}", here());
        thread::sleep(Duration::from_millis(50));
    }
    host.stop();
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn a_file_that_landed_while_it_was_asked_for_again_is_left_whole() {
    let root = std::env::temp_dir().join(format!("lumit-bulk-landed-{}", std::process::id()));
    let item = Uuid::now_v7();
    let making = Duration::from_millis(500);
    let (host, guest, lacks) = shared(&root, Uuid::now_v7(), making, 300_000);
    let whole = lacks.folder.join(format!("{item}.bin"));
    fs::create_dir_all(&lacks.folder).unwrap();
    fs::copy(&lacks.file, part(&whole)).unwrap();
    thread::sleep(Duration::from_millis(500));
    guest.want(Wanted::StandIn { item });
    fs::rename(part(&whole), &whole).unwrap();
    let start = Instant::now();
    while lacks.refused.lock().is_empty() && start.elapsed() < Duration::from_secs(3) {
        thread::sleep(Duration::from_millis(20));
    }
    assert!(fs::read(&whole).unwrap().iter().all(|byte| *byte == 7));
    host.stop();
    let _ = fs::remove_dir_all(&root);
}
