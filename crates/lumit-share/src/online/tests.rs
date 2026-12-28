mod concurrent;
mod newcomers;
mod notes;
mod paths;
mod versions;
use super::*;
use crate::invite::from_letters;
use crate::set_online_door;
use lumit_core::model::{Composition, LinearColour, ProjectItem, SolidDef};
use lumit_core::shared::footprint;
use std::collections::{HashMap, HashSet};
use std::io::BufRead;
use std::net::TcpListener;

/// What the door says when the server's socket has gone, and the code
/// the server closes one with when its project moves to another Lumit.
const MOVED_ON: u16 = 4426;

const OLD: &str = "0.0.1";

struct Seated {
    seat: u32,
    colour: u8,
    token: u64,
    /// What the server marks this person with for everyone: 1 signed in
    /// to the account that keeps the project, 2 here by the invite
    /// that can only look.
    mark: u8,
    name: Vec<u8>,
    socket: TcpStream,
}

/// One project as the stand-in keeps it, which is what Lumit's server
/// would: nothing it can read.
#[derive(Default)]
struct Stored {
    access: String,
    /// What it was made with, which is most of its meta.
    made: serde_json::Value,
    snapshot: Option<(u64, Vec<u8>)>,
    /// Each batch after the snapshot: its first sequence, how many
    /// edits are in it, and the sealed bytes.
    entries: Vec<(u64, u32, Vec<u8>)>,
    head: u64,
    heard: HashMap<u64, u64>,
    seats: Vec<Seated>,
    next: u32,
    /// Its host's Lumit Pro has ended: it is read and not added to.
    frozen: bool,
    /// How many sealed bytes of entries it keeps past its snapshot
    /// before it turns an append away until a newer one is stored, and
    /// how many it has turned away for that.
    room: Option<usize>,
    turned: u32,
    /// No snapshot fits: storing one is answered as too large.
    tight: bool,
    /// Whose turn it is to append, as the server keeps it: the seats
    /// told an append was stale, first told first, and when the first
    /// of them has until.
    turns: Vec<u32>,
    until: Option<Instant>,
}

/// How long the stand-in keeps a turn for whoever it told was stale.
/// Lumit's server keeps one for three times as long.
const TURN: Duration = Duration::from_secs(1);

impl Stored {
    /// A seat has had its turn to append, or has gone. If the turn was
    /// its, the next one's starts now.
    fn took(&mut self, seat: u32) {
        if let Some(at) = self.turns.iter().position(|turn| *turn == seat) {
            self.turns.remove(at);
            if at == 0 {
                self.until = Some(Instant::now() + TURN);
            }
        }
    }

    fn looks(&self, access: &str) -> bool {
        self.made["look"] == access
    }

    fn tell(&self, but: u32, kind: u8, parts: &[&[u8]]) {
        let bytes = frame(kind, parts);
        for seated in self.seats.iter().filter(|seated| seated.seat != but) {
            let _ = (&seated.socket).write_all(&bytes);
        }
    }

    fn people(&self) {
        let mut list = (self.seats.len() as u32).to_le_bytes().to_vec();
        for seated in &self.seats {
            list.extend_from_slice(&seated.seat.to_le_bytes());
            list.extend_from_slice(&[seated.colour, seated.mark]);
            list.extend_from_slice(&(seated.name.len() as u16).to_le_bytes());
            list.extend_from_slice(&seated.name);
        }
        self.tell(0, PEOPLE, &[&list]);
    }

    /// Seat a machine that has gone live: its hello, every entry after
    /// the one it has, and then it is one of the people. One that comes
    /// back takes its seat from the connection it had, which is closed
    /// first.
    fn sit(
        &mut self,
        (token, mark): (u64, u8),
        name: &[u8],
        socket: &TcpStream,
        after: u64,
    ) -> Option<u32> {
        self.seats.retain(|seated| {
            if seated.token == token {
                let _ = seated.socket.shutdown(Shutdown::Both);
            }
            seated.token != token
        });
        if self.snapshot.as_ref().is_none_or(|(seq, _)| after < *seq) {
            return None;
        }
        self.next += 1;
        let seat = self.next;
        let colour = (1..=u8::MAX).find(|c| self.seats.iter().all(|s| s.colour != *c))?;
        let heard = self.heard.get(&token).copied().unwrap_or(0);
        let (head, heard) = (self.head.to_le_bytes(), heard.to_le_bytes());
        let writable = [u8::from(!self.frozen)];
        let hello = [&seat.to_le_bytes()[..], &[colour], &head, &heard, &writable];
        let mut said = frame(HELLO, &hello);
        for (first, count, sealed) in self.entries.iter().filter(|entry| entry.0 > after) {
            let header = [&first.to_le_bytes()[..], &count.to_le_bytes(), &[0xff; 4]];
            said.extend(frame(ENTRY, &[&header.concat(), sealed]));
        }
        (&*socket).write_all(&said).ok()?;
        self.seats.push(Seated {
            seat,
            colour,
            token,
            mark,
            name: name.to_vec(),
            socket: socket.try_clone().ok()?,
        });
        self.people();
        Some(seat)
    }
}

#[derive(Default)]
struct Tricks {
    /// There is no way to the server: its connection is dropped and
    /// every call it makes goes unanswered.
    shut: HashSet<u64>,
    /// Its appends go in and are never answered.
    deaf: HashSet<u64>,
    /// Its appends never arrive, and are counted.
    mute: HashMap<u64, u32>,
    /// How many times in a row it has been told an append was stale,
    /// and the most that has come to.
    stale: HashMap<u64, (u32, u32)>,
    /// Not signed in to the account that keeps the project. Everyone
    /// else is taken for its host.
    guests: HashSet<u64>,
    /// On a slow line: how long each kilobyte of an append takes to
    /// arrive from it. Whatever the others append meanwhile is in first.
    slow: HashMap<u64, Duration>,
    fetched: HashMap<u64, u32>,
    /// What the server says became of whatever an access opened, to
    /// whoever asks by it.
    gone: HashMap<String, &'static str>,
    /// The machines removed when an invite was replaced. Each is told
    /// so, where anyone else who asks by that invite is told what
    /// became of it.
    removed: HashSet<u64>,
    /// Its next fetch of the snapshot starts with part of one that a
    /// newer has replaced, and is told so.
    again: HashSet<u64>,
    /// Its next go at going live finds the line gone.
    lost: HashSet<u64>,
    /// Its line drops under an append of more than this many bytes,
    /// which never arrives.
    cut: HashMap<u64, usize>,
}

/// The door and Lumit's server in one, in memory: it speaks the door's
/// frames, keeps each project's snapshot, entries and `heard`, appends
/// only on the head it is told, and passes on what one machine says to
/// the others. One for every test here, since there is one door.
#[derive(Default)]
struct Stand {
    projects: Mutex<HashMap<String, Stored>>,
    tricks: Mutex<Tricks>,
}

fn stand() -> &'static Stand {
    static STAND: OnceLock<&'static Stand> = OnceLock::new();
    STAND.get_or_init(|| {
        let stand: &'static Stand = Box::leak(Box::default());
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        set_online_door(Some(listener.local_addr().unwrap().port()));
        thread::spawn(move || {
            for socket in listener.incoming().flatten() {
                thread::spawn(move || stand.serve(&socket));
            }
        });
        stand
    })
}

fn read(from: &mut impl Read) -> Option<(u8, Vec<u8>)> {
    let mut head = [0u8; 5];
    from.read_exact(&mut head).ok()?;
    let [kind, a, b, c, d] = head;
    let mut bytes = vec![0; u32::from_le_bytes([a, b, c, d]) as usize];
    from.read_exact(&mut bytes).ok()?;
    Some((kind, bytes))
}

impl Stand {
    fn with<T>(&self, id: &str, access: &str, f: impl FnOnce(&mut Stored) -> T) -> Option<T> {
        let mut projects = self.projects.lock();
        let stored = projects.get_mut(id);
        let opens = |stored: &&mut Stored| stored.access == access || stored.looks(access);
        stored.filter(opens).map(f)
    }

    fn serve(&self, socket: &TcpStream) -> Option<()> {
        let mut reader = BufReader::new(socket.try_clone().ok()?);
        let mut line = String::new();
        reader.read_line(&mut line).ok()?;
        let words: Vec<&str> = line.split_whitespace().collect();
        let [CALL, "1", id, access, token, name] = words[..] else {
            return None;
        };
        let (token, name) = (token.parse::<u64>().ok()?, from_letters(name)?);
        if self.tricks.lock().shut.contains(&token) {
            return None;
        }
        let say = |kind: u8, parts: &[&[u8]]| {
            let mut socket = socket;
            socket.write_all(&frame(kind, parts)).ok()
        };
        let fail = |code: &str| {
            let said = serde_json::json!({ "error": code }).to_string();
            say(FAILED, &[said.as_bytes()])
        };
        loop {
            let (kind, bytes) = read(&mut reader)?;
            match kind {
                CREATE => {
                    let stored = Stored {
                        access: access.to_owned(),
                        made: serde_json::from_slice(&bytes).ok()?,
                        ..Stored::default()
                    };
                    self.projects.lock().insert(id.to_owned(), stored);
                    say(OK, &[])?;
                }
                META => {
                    let why = {
                        let tricks = self.tricks.lock();
                        let why = tricks.gone.get(access).copied();
                        why.map(|why| match tricks.removed.contains(&token) {
                            true => "removed",
                            false => why,
                        })
                    };
                    if let Some(why) = why {
                        fail(why)?;
                        continue;
                    }
                    let meta = self.with(id, access, |stored| {
                        let mut meta = stored.made.clone();
                        if stored.looks(access) {
                            meta["wrap"] = meta["look_wrap"].take();
                        }
                        meta["looks"] = (!stored.made["look"].is_null()).into();
                        let snapshot = stored.snapshot.as_ref().map(|(seq, _)| *seq);
                        meta["snapshot"] = snapshot.into();
                        meta["head"] = stored.head.into();
                        meta["host"] = (!self.tricks.lock().guests.contains(&token)).into();
                        meta["writable"] = (!stored.frozen).into();
                        meta.to_string()
                    });
                    match meta {
                        Some(meta) => say(META_IS, &[meta.as_bytes()])?,
                        None => fail("not_found")?,
                    }
                }
                GET_SNAPSHOT => {
                    *self.tricks.lock().fetched.entry(token).or_default() += 1;
                    let stored = self.with(id, access, |stored| stored.snapshot.clone());
                    match stored.flatten() {
                        Some((seq, sealed)) => {
                            if self.tricks.lock().again.remove(&token) {
                                say(PART_IS, &[b"the start of another"])?;
                                say(PART_IS, &[])?;
                                say(AGAIN_IS, &[])?;
                            }
                            for part in sealed.chunks(PIECE) {
                                say(PART_IS, &[part])?;
                            }
                            say(END_IS, &[&seq.to_le_bytes()])?;
                        }
                        None => fail("not_found")?,
                    }
                }
                PUT_SNAPSHOT => {
                    let mut bytes = &bytes[..];
                    let seq = u64::from_le_bytes(number(&mut bytes)?);
                    let size = u64::from_le_bytes(number(&mut bytes)?);
                    // What is left says which Lumit takes the project
                    // over. Only the host may say another, and only of
                    // the head: every edit of the older Lumit's has to
                    // be in what the newer one stores.
                    let to: Option<Value> = serde_json::from_slice(bytes).ok();
                    let mut sealed = Vec::new();
                    loop {
                        match read(&mut reader)? {
                            (PART, part) => sealed.extend(part),
                            (END, _) => break,
                            _ => return None,
                        }
                    }
                    let guest = self.tricks.lock().guests.contains(&token);
                    let taken = self.with(id, access, |stored| {
                        if stored.looks(access) {
                            return "look_only";
                        }
                        let to = to.filter(|to| {
                            let differs = |field| to[field] != stored.made[field];
                            differs("version") || differs("schema")
                        });
                        if to.is_some() && guest {
                            return "forbidden";
                        }
                        if stored.tight {
                            return "too_large";
                        }
                        let moving = to.is_some();
                        let past = |had: u64| seq > had || (seq == had && moving);
                        let newer = stored.snapshot.as_ref().is_none_or(|(had, _)| past(*had));
                        let behind = seq > stored.head || (moving && seq != stored.head);
                        if behind || !newer || sealed.len() as u64 != size {
                            return "stale";
                        }
                        let ends = |entry: &(u64, u32, Vec<u8>)| entry.0 + u64::from(entry.1) - 1;
                        stored.entries.retain(|entry| ends(entry) > seq);
                        stored.snapshot = Some((seq, sealed));
                        if let Some(to) = to {
                            stored.made["version"] = to["version"].clone();
                            stored.made["schema"] = to["schema"].clone();
                            stored.tell(0, LOST, &[&MOVED_ON.to_le_bytes()]);
                            for seated in stored.seats.drain(..) {
                                let _ = seated.socket.shutdown(Shutdown::Both);
                            }
                        }
                        ""
                    });
                    match taken {
                        Some("") => say(OK, &[])?,
                        Some(code) => fail(code)?,
                        None => fail("stale")?,
                    }
                }
                LIVE => {
                    if self.tricks.lock().lost.remove(&token) {
                        return None;
                    }
                    let after = u64::from_le_bytes(number(&mut &bytes[..])?);
                    let host = !self.tricks.lock().guests.contains(&token);
                    let seat = self.with(id, access, |stored| {
                        let mark = u8::from(host) | (u8::from(stored.looks(access)) << 1);
                        stored.sit((token, mark), &name, socket, after)
                    });
                    match seat.flatten() {
                        Some(seat) => return self.live(id, seat, token, &mut reader),
                        None => fail("not_found")?,
                    }
                }
                _ => return None,
            }
        }
    }

    fn live(&self, id: &str, seat: u32, token: u64, reader: &mut impl Read) -> Option<()> {
        while let Some((kind, bytes)) = read(reader) {
            let slow = self.tricks.lock().slow.get(&token).copied();
            if let Some(a_kilobyte) = slow.filter(|_| kind == APPEND) {
                thread::sleep(a_kilobyte * (bytes.len() >> 10) as u32);
            }
            let cut = self.tricks.lock().cut.get(&token).copied();
            if cut.is_some_and(|cut| kind == APPEND && bytes.len() > cut) {
                break;
            }
            let mut projects = self.projects.lock();
            let stored = projects.get_mut(id);
            let seated = |stored: &&mut Stored| stored.seats.iter().any(|s| s.seat == seat);
            let Some(stored) = stored.filter(seated) else {
                break;
            };
            let mut rest = &bytes[..];
            let mine = |seated: &&Seated| seated.seat == seat;
            let looking = stored.seats.iter().filter(mine).any(|s| s.mark & 2 != 0);
            match kind {
                APPEND if looking => {
                    for seated in stored.seats.iter().filter(mine) {
                        let _ = (&seated.socket).write_all(&frame(REFUSED, &[&[4]]));
                    }
                }
                APPEND => self.append(stored, seat, token, rest)?,
                PRESENCE => stored.tell(seat, PRESENT, &[&seat.to_le_bytes(), rest]),
                NOTE => {
                    let to = u32::from_le_bytes(number(&mut rest)?);
                    let said = frame(NOTED, &[&seat.to_le_bytes(), rest]);
                    for seated in stored.seats.iter().filter(|seated| seated.seat == to) {
                        let _ = (&seated.socket).write_all(&said);
                    }
                }
                _ => break,
            }
        }
        // Found by its seat, as a move renames the project. A seat left
        // behind holds the connection open after the machine has hung
        // up, which Lumit's door never does.
        let mut projects = self.projects.lock();
        let mine = |seated: &Seated| seated.seat == seat && seated.token == token;
        let held = |(_, stored): &(&String, &Stored)| stored.seats.iter().any(mine);
        let found = projects.iter().find(held).map(|(id, _)| id.clone());
        if let Some(stored) = projects.get_mut(found.as_deref().unwrap_or(id)) {
            let before = stored.seats.len();
            stored.seats.retain(|seated| seated.seat != seat);
            stored.took(seat);
            if stored.seats.len() != before {
                stored.people();
            }
        }
        Some(())
    }

    /// The heart of it: a batch goes in only if it names the head.
    fn append(&self, stored: &mut Stored, seat: u32, token: u64, mut bytes: &[u8]) -> Option<()> {
        let base = u64::from_le_bytes(number(&mut bytes)?);
        let first_id = u64::from_le_bytes(number(&mut bytes)?);
        let count = u32::from_le_bytes(number(&mut bytes)?);
        let mut tricks = self.tricks.lock();
        if let Some(muted) = tricks.mute.get_mut(&token) {
            *muted += 1;
            return Some(());
        }
        let answer = |kind: u8, head: u64| {
            let seated = stored.seats.iter().find(|seated| seated.seat == seat)?;
            let said = frame(kind, &[&head.to_le_bytes()]);
            (&seated.socket).write_all(&said).ok()
        };
        if stored.frozen {
            let seated = stored.seats.iter().find(|seated| seated.seat == seat)?;
            return (&seated.socket).write_all(&frame(REFUSED, &[&[2]])).ok();
        }
        // Whoever was told stale has the next turn, for a few seconds at
        // most, and anyone else who sends meanwhile waits behind them.
        let now = Instant::now();
        while !stored.turns.is_empty() && stored.until.is_some_and(|until| now > until) {
            stored.turns.remove(0);
            stored.until = stored.until.map(|until| until + TURN);
        }
        let turn = stored.turns.first().copied();
        let (run, worst) = tricks.stale.entry(token).or_default();
        if base != stored.head || turn.is_some_and(|turn| turn != seat) {
            if !stored.turns.contains(&seat) {
                if stored.turns.is_empty() {
                    stored.until = Some(now + TURN);
                }
                stored.turns.push(seat);
            }
            *run += 1;
            *worst = (*worst).max(*run);
            return answer(STALE, stored.head);
        }
        *run = 0;
        let kept: usize = stored.entries.iter().map(|entry| entry.2.len()).sum();
        if stored.room.is_some_and(|room| kept > room) {
            stored.turned += 1;
            let seated = stored.seats.iter().find(|seated| seated.seat == seat)?;
            return (&seated.socket).write_all(&frame(REFUSED, &[&[5]])).ok();
        }
        let first = base + 1;
        stored.entries.push((first, count, bytes.to_vec()));
        stored.head += u64::from(count);
        stored.heard.insert(token, first_id + u64::from(count) - 1);
        if let Some(at) = stored.turns.iter().position(|turn| *turn == seat) {
            stored.turns.remove(at);
            if at == 0 {
                stored.until = Some(now + TURN);
            }
        }
        let header = [
            &first.to_le_bytes()[..],
            &count.to_le_bytes(),
            &seat.to_le_bytes(),
        ];
        stored.tell(seat, ENTRY, &[&header.concat(), bytes]);
        if tricks.deaf.contains(&token) {
            return Some(());
        }
        answer(ACK, stored.head)
    }

    /// Cut a machine off, as losing its network would, or let it back.
    fn shut(&self, token: u64, shut: bool) {
        if !shut {
            self.tricks.lock().shut.remove(&token);
            return;
        }
        self.tricks.lock().shut.insert(token);
        for stored in self.projects.lock().values() {
            for seated in stored.seats.iter().filter(|seated| seated.token == token) {
                let _ = seated.socket.shutdown(Shutdown::Both);
            }
        }
    }

    /// Put a batch in the order as someone with the key and no manners
    /// would: whatever `sealed` makes for the head it is given, under
    /// whatever count is claimed for it. Everyone seated is sent it.
    fn forge(&self, id: &str, count: u32, sealed: impl FnOnce(u64) -> Vec<u8>) {
        let mut projects = self.projects.lock();
        let stored = projects.get_mut(id).unwrap();
        let (first, sealed) = (stored.head + 1, sealed(stored.head));
        stored.head += u64::from(count);
        let header = [&first.to_le_bytes()[..], &count.to_le_bytes(), &[0xff; 4]];
        stored.tell(0, ENTRY, &[&header.concat(), &sealed]);
        stored.entries.push((first, count, sealed));
    }

    /// Move a project to a new invite, as the server does when the
    /// host's interface asks it to with what [`Member::move_to`] gave.
    fn moved(&self, id: &str, body: &str) {
        let body: serde_json::Value = serde_json::from_str(body).unwrap();
        let text = |field: &str| body[field].as_str().unwrap().to_owned();
        let mut projects = self.projects.lock();
        let mut stored = projects.remove(id).unwrap();
        let removed = body["seat"].as_u64();
        stored.seats.retain(|seated| {
            let gone = Some(u64::from(seated.seat)) == removed;
            if gone {
                let _ = (&seated.socket).write_all(&frame(REMOVED, &[]));
                let _ = seated.socket.shutdown(Shutdown::Both);
            }
            !gone
        });
        stored.access = text("access");
        stored.made["wrap"] = body["wrap"].clone();
        stored.made["look"] = body["look"].clone();
        stored.made["look_wrap"] = body["look_wrap"].clone();
        for seated in &stored.seats {
            let theirs = match seated.mark & 2 {
                0 => &body["moved"],
                _ => &body["moved_look"],
            };
            let Some(theirs) = theirs.as_str() else {
                continue;
            };
            let said = frame(MOVED, &[&hex::decode(theirs).unwrap()]);
            let _ = (&seated.socket).write_all(&said);
        }
        projects.insert(text("id"), stored);
    }

    /// Turn the invite that can only look on or off, as the server does
    /// when the host's interface asks it to with what
    /// [`Member::look_body`] gave. Off puts out whoever is here by it.
    fn looked(&self, id: &str, body: &str) {
        let body: serde_json::Value = serde_json::from_str(body).unwrap();
        let mut projects = self.projects.lock();
        let stored = projects.get_mut(id).unwrap();
        stored.made["look"] = body["look"].clone();
        stored.made["look_wrap"] = body["wrap"].clone();
        let on = !body["look"].is_null();
        stored.seats.retain(|seated| {
            let out = !on && seated.mark & 2 != 0;
            let said = match out {
                true => frame(REMOVED, &[]),
                false => frame(LOOKS, &[&[u8::from(on)]]),
            };
            let _ = (&seated.socket).write_all(&said);
            if out {
                let _ = seated.socket.shutdown(Shutdown::Both);
            }
            !out
        });
        stored.people();
    }
}

fn until(what: &str, done: impl Fn() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < Duration::from_secs(20), "{what}");
        thread::sleep(Duration::from_millis(5));
    }
}

fn solid(store: &DocumentStore, name: &str) -> Uuid {
    let id = Uuid::now_v7();
    let item = ProjectItem::Solid(SolidDef {
        id,
        name: name.into(),
        colour: LinearColour([1.0, 1.0, 1.0, 1.0]),
        width: 1920,
        height: 1080,
        extra: serde_json::Map::new(),
    });
    let index = store.snapshot().items.len();
    let item = Box::new(item);
    store.commit(Op::AddItem { index, item }).unwrap();
    id
}

/// A composition to work in. Making one is an edit that names none.
fn comp(store: &DocumentStore, name: &str) -> Uuid {
    let id = Uuid::now_v7();
    let made: Composition = serde_json::from_value(serde_json::json!({
        "id": id,
        "name": name,
        "width": 1920,
        "height": 1080,
        "frame_rate": lumit_core::time::FrameRate::new(60, 1).unwrap(),
        "duration": lumit_core::time::Duration(lumit_core::time::Rational::new(30, 1).unwrap()),
        "background": LinearColour([0.0, 0.0, 0.0, 1.0]),
        "layers": [],
    }))
    .unwrap();
    let index = store.snapshot().items.len();
    let item = Box::new(ProjectItem::Composition(made.into()));
    store.commit(Op::AddItem { index, item }).unwrap();
    id
}

fn mix(store: &DocumentStore, comp: Uuid, on: bool) {
    store.commit(Op::SetSoundMix { comp, on }).unwrap();
}

/// Who changed what as a machine has it, without what is its alone:
/// which of it is new there.
fn changes(machine: &Machine) -> Vec<Sitting> {
    let list = machine.0.activity().into_iter();
    list.map(|sitting| Sitting {
        new: false,
        ..sitting
    })
    .collect()
}

fn renamed(id: Uuid, name: &str) -> Op {
    let name = name.into();
    Op::RenameItem { id, name }
}

fn rename(store: &DocumentStore, id: Uuid, name: &str) {
    store.commit(renamed(id, name)).unwrap();
}

fn name_of(store: &DocumentStore, id: Uuid) -> Option<String> {
    let document = store.snapshot();
    document.item(id).map(|item| item.name().to_owned())
}

fn quiet() -> Events {
    Arc::new(|_| {})
}

fn hearing() -> (Events, Arc<Mutex<Vec<Event>>>) {
    let heard = Arc::new(Mutex::new(Vec::new()));
    let sink = heard.clone();
    (Arc::new(move |event| sink.lock().push(event)), heard)
}

type Machine = (Member, Arc<DocumentStore>);

fn host(items: usize, events: Events) -> (Machine, Vec<Uuid>) {
    stand();
    let store = Arc::new(DocumentStore::new(Document::new()));
    let items = (0..items).map(|n| solid(&store, &format!("solid {n}")));
    let items = items.collect();
    let member = share(store.clone(), "A", None, None, events).unwrap();
    ((member, store), items)
}

fn joined(invite: &Invite, name: &str, events: Events) -> Machine {
    joined_as(seat(invite, name, VERSION, false), events)
}

fn reopened(file: &Document) -> (Document, Resuming) {
    resume(&mut file.clone(), Path::new("")).expect("the copy is still a member")
}

fn started(document: Document, resuming: Resuming, events: Events) -> Machine {
    let store = Arc::new(DocumentStore::new(document));
    (resuming.start(store.clone(), events).unwrap(), store)
}

/// What the server holds of a member's project, opened and read: its
/// snapshot with every entry after it applied in order, and the edits
/// those entries hold.
fn held(member: &Member) -> (Document, Vec<Op>) {
    let (inner, id) = (&member.inner, member.access().0);
    let key = inner.seal.get().unwrap();
    let projects = stand().projects.lock();
    let stored = &projects[&id];
    let (seq, sealed) = stored.snapshot.as_ref().unwrap();
    let packed = open(key, &snapshot_data(*seq), sealed).unwrap();
    let json = miniz_oxide::inflate::decompress_to_vec(&packed).unwrap();
    let mut stored_at: Value = serde_json::from_slice(&json).unwrap();
    let mut document: Document = serde_json::from_value(stored_at["document"].take()).unwrap();
    let (mut head, mut all) = (*seq, Vec::new());
    for (first, count, sealed) in &stored.entries {
        let header = [&first.to_le_bytes()[..], &count.to_le_bytes(), &[0; 4]];
        let bytes = [&header.concat()[..], sealed].concat();
        let Entry { last, ops, .. } = entry(key, &inner.seat, &bytes, head).unwrap();
        for op in &ops {
            apply(&mut document, op).unwrap();
        }
        head = last;
        all.extend(ops);
    }
    assert_eq!(head, stored.head);
    (document, all)
}

/// Wait until every machine is in step with the server, with every
/// edit it made answered, and then hold each one's document against the
/// one the server holds. Answers the edits in the server's entries.
fn settled(machines: &[&Machine]) -> Vec<Op> {
    let id = machines[0].0.access().0;
    let head = || stand().projects.lock().get(&id).map(|stored| stored.head);
    let settles = || {
        let head = head();
        machines.iter().all(|(member, store)| {
            let in_step = !member.away() && store.saving_apart().is_none();
            let here = member.inner.line.lock().head;
            in_step && store.unanswered() == 0 && Some(here) == head
        })
    };
    // Each machine as it stands, so a run that never settles says which
    // part of it is stuck.
    let state = || {
        let each: Vec<String> = machines
            .iter()
            .map(|(member, store)| {
                format!(
                    "{} away {} apart {} unanswered {} at {}",
                    member.inner.seat.name,
                    member.away(),
                    store.saving_apart().is_some(),
                    store.unanswered(),
                    member.inner.line.lock().head,
                )
            })
            .collect();
        format!("server at {:?}, {}", head(), each.join(", "))
    };
    let start = Instant::now();
    while !settles() {
        assert!(
            start.elapsed() < Duration::from_secs(20),
            "every machine has everything and has had every edit answered: {}",
            state()
        );
        thread::sleep(Duration::from_millis(5));
    }
    let (theirs, edits) = held(&machines[0].0);
    for (member, store) in machines {
        let differs = footprint(&store.snapshot(), &theirs);
        let name = &member.inner.seat.name;
        assert!(
            differs.is_empty(),
            "{name} is not on the server's document: {differs:?}"
        );
    }
    edits
}

fn seat(invite: &Invite, name: &str, version: &'static str, host: bool) -> Seat {
    let seat = Seat {
        version,
        ..Seat::new(invite.clone(), None, name, token(), None)
    };
    if !host {
        stand().tricks.lock().guests.insert(seat.token);
    }
    seat
}

fn old_host() -> (Machine, Uuid) {
    stand();
    let store = Arc::new(DocumentStore::new(Document::new()));
    let item = solid(&store, "solid");
    let invite = Invite::online(random().unwrap(), None);
    let seat = seat(&invite, "A", OLD, true);
    let member = share_as(store.clone(), seat, quiet()).unwrap();
    ((member, store), item)
}

fn joined_as(seat: Seat, events: Events) -> Machine {
    let (document, joining) = join_as(seat).unwrap();
    let store = Arc::new(DocumentStore::new(document));
    (joining.start(store.clone(), events).unwrap(), store)
}

fn kept_by(id: &str) -> String {
    let projects = stand().projects.lock();
    projects[id].made["version"].as_str().unwrap().to_owned()
}

fn told(heard: &Mutex<Vec<Event>>, apart: &Versions) -> bool {
    heard.lock().contains(&Event::Versions(apart.clone()))
}

#[test]
fn a_guest_hears_about_an_edit_that_can_no_longer_land() {
    let store = Arc::new(DocumentStore::new(Document::new()));
    let item = solid(&store, "before");
    let (events, heard) = hearing();
    let seat = Seat::new(Invite::online([1; 32], None), None, "B", token(), None);
    let inner = Inner::new(store.clone(), events, seat, store.snapshot().id);
    inner.seal.set([2; 32]).unwrap();
    let copy = store.snapshot().id;
    let _ = kept::keep_before(&store.snapshot(), 0, &[]);
    let first = kept::before_returns(copy);
    assert_eq!(first.len(), 1);
    store.share(true, inner.tap());
    rename(&store, item, "after");
    store
        .commit_remote(
            &Op::RemoveItem { id: item },
            None,
            RemoteTag { peer: 2, id: 1 },
        )
        .unwrap();
    assert!(matches!(store.pending().as_slice(), [(_, None)]));
    assert!(inner.batch(0).is_none());
    assert!(store.pending().is_empty());
    assert!(matches!(&heard.lock()[..], [Event::Dropped(what)] if what.len() == 1));
    let copies = kept::before_returns(copy);
    assert_eq!(copies.len(), 2);
    assert_eq!(copies[1], first[0]);
    let (mine, _) = lumit_project::open(&copies[0].path).unwrap();
    assert_eq!(mine.item(item).unwrap().name(), "after");
    assert!(inner.batch(0).is_none());
    assert_eq!(copies, kept::before_returns(copy));
    kept::forget_before_return(copy);
}

#[test]
fn opening_my_copy_restores_the_correction_from_before_a_remote_deletion() {
    use lumit_core::model::{FootageItem, MediaRef};
    use lumit_core::time::{Rational, SourceTime};
    use lumit_core::transcript::{Transcript, TranscriptEdit, Word};
    let item = Uuid::now_v7();
    let mut doc = Document::new();
    let copy = doc.id;
    doc.items.push(ProjectItem::Footage(FootageItem {
        id: item,
        name: "Talk".into(),
        media: MediaRef {
            relative_path: "Talk.mp4".into(),
            absolute_path: String::new(),
            fingerprint: None,
            extra: Default::default(),
        },
        colour_space: None,
        sequence: None,
        source_layer: None,
        interpretation: Default::default(),
        extra: Default::default(),
    }));
    let word = |text: &str| {
        Word::new(
            text,
            SourceTime(Rational::ZERO),
            SourceTime(Rational::new(1, 1).unwrap()),
            1.0,
        )
    };
    doc.transcripts.insert(
        item,
        Arc::new(Transcript {
            language: "en".into(),
            stream: 0,
            words: vec![word("heard")],
            speakers: vec![],
            model: String::new(),
            extra: Default::default(),
        }),
    );
    let store = Arc::new(DocumentStore::new(doc));
    let (events, heard) = hearing();
    let seat = Seat::new(Invite::online([1; 32], None), None, "B", token(), None);
    let inner = Inner::new(store.clone(), events, seat, copy);
    inner.seal.set([2; 32]).unwrap();
    store.share(true, inner.tap());
    let replace = |words| Op::EditTranscript {
        item,
        edit: Box::new(TranscriptEdit::Words {
            at: 0,
            remove: 1,
            words,
        }),
    };
    store.commit(replace(vec![word("herd")])).unwrap();
    store
        .commit_remote(&replace(vec![]), None, RemoteTag { peer: 2, id: 1 })
        .unwrap();
    assert!(inner.batch(0).is_none());
    assert!(matches!(&heard.lock()[..], [Event::Dropped(what)] if what.len() == 1));
    let copies = kept::before_returns(copy);
    let (mine, _) = lumit_project::open(&copies[0].path).unwrap();
    assert_eq!(mine.transcripts[&item].words, [word("herd")]);
    kept::forget_before_return(copy);
}

#[test]
fn every_refusal_before_the_person_looks_keeps_its_own_copy() {
    let seed = DocumentStore::new(Document::new());
    let item = solid(&seed, "before");
    let doc = Document::clone(&seed.snapshot());
    let copy = doc.id;
    let names = ["first", "second", "third"];
    for name in names {
        let store = DocumentStore::new(doc.clone());
        store.share(true, Arc::new(|_| {}));
        rename(&store, item, name);
        let gone = Op::RemoveItem { id: item };
        let tag = RemoteTag { peer: 2, id: 1 };
        store.commit_remote(&gone, None, tag).unwrap();
        kept::keep_lost(store.cast_adrift());
    }
    let mut kept: Vec<_> = kept::before_returns(copy)
        .iter()
        .map(|copy| lumit_project::open(&copy.path).unwrap().0)
        .map(|doc| doc.item(item).unwrap().name().to_owned())
        .collect();
    kept.sort();
    assert_eq!(kept, names);
    kept::forget_before_return(copy);
}
