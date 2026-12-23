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
    refused: Mutex<Vec<Wanted>>,
}

impl Footage for Shelf {
    fn make(&self, _: &Wanted, _: &AtomicBool) -> Option<PathBuf> {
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

#[test]
fn a_file_that_cannot_be_written_is_given_up_and_the_next_one_arrives() {
    let root = std::env::temp_dir().join(format!("lumit-bulk-blocked-{}", std::process::id()));
    fs::create_dir_all(&root).unwrap();
    let file = root.join("clip.mov");
    fs::write(&file, vec![7u8; 300_000]).unwrap();
    let (blocked, clear) = (Uuid::now_v7(), Uuid::now_v7());
    let shelf = |name: &str| {
        Arc::new(Shelf {
            folder: root.join(name),
            file: file.clone(),
            blocked,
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
