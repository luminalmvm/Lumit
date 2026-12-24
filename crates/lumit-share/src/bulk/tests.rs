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
    unmade: Uuid,
    making: Duration,
    refused: Mutex<Vec<Wanted>>,
}

impl Footage for Shelf {
    fn make(&self, wanted: &Wanted, _: &AtomicBool) -> Option<PathBuf> {
        thread::sleep(self.making);
        (wanted.item() != Some(self.unmade)).then(|| self.file.clone())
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

const UNMADE: Uuid = Uuid::from_u128(1);

fn shared(
    root: &Path,
    blocked: Uuid,
    making: Duration,
    bytes: usize,
) -> (crate::host::Host, crate::guest::Guest, Arc<Shelf>) {
    let (host, guest, _, lacks) = seated(root, blocked, making, bytes);
    guest.carry_footage(lacks.clone(), Arc::new(Limits::default()));
    (host, guest, lacks)
}

fn seated(
    root: &Path,
    blocked: Uuid,
    making: Duration,
    bytes: usize,
) -> (
    crate::host::Host,
    crate::guest::Guest,
    Arc<Shelf>,
    Arc<Shelf>,
) {
    let file = root.join("clip.mov");
    fs::create_dir_all(root).unwrap();
    fs::write(&file, vec![7u8; bytes]).unwrap();
    let shelf = |name: &str| {
        Arc::new(Shelf {
            folder: root.join(name),
            file: file.clone(),
            blocked,
            unmade: UNMADE,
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
    let hosts = shelf("host");
    host.carry_footage(hosts.clone(), Arc::new(Limits::default()));
    let (document, joining) = crate::guest::join(host.invite("127.0.0.1"), "Guest", None).unwrap();
    let guest = joining
        .start(Arc::new(DocumentStore::new(document)), quiet)
        .unwrap();
    (host, guest, hosts, shelf("guest"))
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

#[test]
fn a_file_wanted_before_its_holder_can_send_it_arrives_once_they_can() {
    let root = std::env::temp_dir().join(format!("lumit-bulk-early-{}", std::process::id()));
    let (host, guest, hosts, guests) = seated(&root, Uuid::now_v7(), Duration::ZERO, 300_000);
    let (item, start) = (Uuid::now_v7(), Instant::now());
    want_early(&host, &guest, item);
    assert!(hosts.refused.lock().is_empty());
    guest.carry_footage(guests, Arc::new(Limits::default()));
    let arrived = hosts.folder.join(format!("{item}.bin"));
    while !arrived.is_file() {
        assert!(start.elapsed() < Duration::from_secs(20));
        thread::sleep(Duration::from_millis(20));
    }
    host.stop();
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn a_file_wanted_of_someone_who_leaves_is_refused() {
    let root = std::env::temp_dir().join(format!("lumit-bulk-left-{}", std::process::id()));
    let (host, guest, hosts, _) = seated(&root, Uuid::now_v7(), Duration::ZERO, 3_000);
    let (item, start) = (Uuid::now_v7(), Instant::now());
    want_early(&host, &guest, item);
    drop(guest);
    while hosts.refused.lock().is_empty() {
        assert!(start.elapsed() < Duration::from_secs(40));
        thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(*hosts.refused.lock(), [Wanted::StandIn { item }]);
    host.stop();
    let _ = fs::remove_dir_all(&root);
}

fn want_early(host: &crate::host::Host, guest: &crate::guest::Guest, item: Uuid) {
    let start = Instant::now();
    guest.set_holds(vec![Held { item, bytes: 3_000 }]);
    while host.holders(item).is_empty() {
        assert!(start.elapsed() < Duration::from_secs(20));
        thread::sleep(Duration::from_millis(20));
    }
    host.want(Wanted::StandIn { item });
}

#[test]
fn a_file_the_host_says_it_has_and_cannot_send_is_refused() {
    let root = std::env::temp_dir().join(format!("lumit-bulk-unmade-{}", std::process::id()));
    let (host, guest, lacks) = shared(&root, Uuid::now_v7(), Duration::ZERO, 3_000);
    let (item, start) = (UNMADE, Instant::now());
    host.set_holds(vec![Held { item, bytes: 3_000 }]);
    guest.want(Wanted::StandIn { item });
    while lacks.refused.lock().is_empty() {
        assert!(start.elapsed() < Duration::from_secs(20));
        thread::sleep(Duration::from_millis(20));
    }
    host.stop();
    let _ = fs::remove_dir_all(&root);
}

fn patient() -> (Arc<Hub>, Arc<Shelf>) {
    let shelf = Arc::new(Shelf {
        folder: PathBuf::new(),
        file: PathBuf::new(),
        blocked: UNMADE,
        unmade: UNMADE,
        making: Duration::ZERO,
        refused: Mutex::default(),
    });
    (Hub::patient(shelf.clone(), Arc::default()), shelf)
}

#[test]
fn a_file_being_put_in_place_is_not_asked_for_again_on_a_new_link() {
    let (hub, _) = patient();
    let taking = |item, landing| Taking {
        wanted: Wanted::Original { item },
        peer: 1,
        path: PathBuf::new(),
        file: None,
        landing,
        done: 9,
        total: 9,
        most: 9,
        told: Instant::now(),
    };
    let (landing, moving) = (Uuid::now_v7(), Uuid::now_v7());
    hub.taking.lock().insert(1, taking(landing, true));
    hub.taking.lock().insert(2, taking(moving, false));
    assert_eq!(hub.put_down(1), [Wanted::Original { item: moving }]);
    assert!(hub.taking.lock().contains_key(&1));
}

#[test]
fn a_file_wanted_as_a_link_goes_waits_for_the_next_one() {
    let (hub, shelf) = patient();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let socket = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    hub.links.lock().push(Link {
        id: 1,
        peer: 1,
        out: sync_channel(1).0,
        make: sync_channel(1).0,
        socket,
    });
    let item = Uuid::now_v7();
    hub.holds(1, vec![Held { item, bytes: 9 }]);
    let wanted = Wanted::Original { item };
    hub.want(wanted.clone());
    assert!(shelf.refused.lock().is_empty());
    assert!(hub.waiting.lock().contains(&wanted));
    hub.waiting.lock().clear();
    hub.ask_or_wait(1, wanted.clone());
    assert_eq!(*hub.waiting.lock(), [wanted]);
}
