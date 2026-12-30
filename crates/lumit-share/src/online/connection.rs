use super::*;

/// One frame: its kind, its length, and what it carries. Nothing longer than
/// a batch is ever given to this.
pub(super) fn frame(kind: u8, parts: &[&[u8]]) -> Vec<u8> {
    let length: usize = parts.iter().map(|part| part.len()).sum();
    let mut bytes = Vec::with_capacity(5 + length);
    bytes.push(kind);
    bytes.extend_from_slice(&(length as u32).to_le_bytes());
    for part in parts {
        bytes.extend_from_slice(part);
    }
    bytes
}

pub(super) fn number<const N: usize>(bytes: &mut &[u8]) -> Option<[u8; N]> {
    take(bytes, N)?.try_into().ok()
}

pub(super) fn failed(bytes: &[u8]) -> ShareError {
    #[derive(Deserialize)]
    struct Said {
        error: String,
    }
    let said = serde_json::from_slice::<Said>(bytes);
    match said
        .map_or_else(|_| String::new(), |said| said.error)
        .as_str()
    {
        // No project by that invite, or no way to the server just now.
        // Whoever is looking for one goes on looking.
        "not_found" | "offline" => ShareError::Unreachable,
        code => ShareError::Server(code.chars().take(64).collect()),
    }
}

pub(super) struct Door {
    pub(super) reader: BufReader<TcpStream>,
    pub(super) socket: TcpStream,
}

impl Door {
    pub(super) fn send(&mut self, kind: u8, parts: &[&[u8]]) -> Result<(), ShareError> {
        Ok(self.socket.write_all(&frame(kind, parts))?)
    }

    /// The next frame. Its length is held against what its kind may be
    /// before anything is read, and the buffer grows as the bytes arrive, so
    /// a length that lies reserves nothing.
    pub(super) fn recv(&mut self) -> Result<(u8, Vec<u8>), ShareError> {
        let mut head = [0u8; 5];
        self.reader.read_exact(&mut head)?;
        let [kind, a, b, c, d] = head;
        let length = u32::from_le_bytes([a, b, c, d]) as usize;
        let limit = match kind {
            ENTRY => 16 + BATCH_LIMIT,
            PART_IS => PIECE,
            _ => MESSAGE_LIMIT,
        };
        if length > limit {
            return Err(too_large(length, limit));
        }
        let mut bytes = Vec::new();
        (&mut self.reader)
            .take(length as u64)
            .read_to_end(&mut bytes)?;
        if bytes.len() != length {
            return Err(std::io::Error::from(ErrorKind::UnexpectedEof).into());
        }
        Ok((kind, bytes))
    }

    pub(super) fn ask(
        &mut self,
        kind: u8,
        parts: &[&[u8]],
        answer: u8,
    ) -> Result<Vec<u8>, ShareError> {
        self.send(kind, parts)?;
        match self.recv()? {
            (kind, bytes) if kind == answer => Ok(bytes),
            (FAILED, bytes) => Err(failed(&bytes)),
            _ => Err(ShareError::OutOfTurn),
        }
    }
}

pub(super) struct Seat {
    /// The invite as it is handed out. Replaced when the host makes a new
    /// one, and when the person is given one for a project that has moved.
    pub(super) invite: Mutex<Invite>,
    /// What the host's password came to, on the machine that set one. Its
    /// invite is not the key by itself. Anyone who joined with the password
    /// holds an invite that is.
    pub(super) lock: Option<Lock>,
    pub(super) name: String,
    /// What the server knows this machine's edits by from one connection to
    /// the next. Made up afresh for each store, as its edits are numbered
    /// afresh, unless edits of the last one are still in doubt.
    pub(super) token: u64,
    /// The token the server last knew this copy by, for one that was closed
    /// and opened again under a new one and has not been seated since. Only
    /// what became of the copy is asked by it.
    pub(super) was: Option<u64>,
    pub(super) root: Option<PathBuf>,
    pub(super) names: Names,
    /// The Lumit this machine runs. Always this one: it is here, and not
    /// read from the constant where it is used, so that the tests can have
    /// two of them meet.
    pub(super) version: &'static str,
}

impl Seat {
    pub(super) fn new(
        invite: Invite,
        lock: Option<Lock>,
        name: &str,
        token: u64,
        root: Option<PathBuf>,
    ) -> Seat {
        Seat {
            invite: Mutex::new(invite),
            lock,
            name: name.chars().take(64).collect(),
            token,
            was: None,
            root,
            names: Names::default(),
            version: VERSION,
        }
    }

    pub(super) fn channel(&self) -> Key {
        let invite = self.invite.lock();
        match self.lock {
            Some(lock) if invite.locked => locked_key(&invite.link, &lock),
            _ => invite.key,
        }
    }

    pub(super) fn look(&self) -> bool {
        self.invite.lock().look
    }

    pub(super) fn keys(&self) -> Keys {
        let (link, look) = {
            let invite = self.invite.lock();
            (invite.link, invite.look)
        };
        keys(&self.channel(), &link, look)
    }
}

/// Dial the door and say which project this is about. `Unreachable` while
/// the interface keeps no door.
pub(super) fn dial(seat: &Seat) -> Result<Door, ShareError> {
    dial_as(seat, seat.token)
}

pub(super) fn dial_as(seat: &Seat, token: u64) -> Result<Door, ShareError> {
    let port = match ONLINE_DOOR.load(Ordering::Relaxed) {
        0 => return Err(ShareError::Unreachable),
        port => port,
    };
    let keys = seat.keys();
    let name = to_letters(&seal(&keys.name, b"name", seat.name.as_bytes())?);
    let at = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let socket = TcpStream::connect_timeout(&at, GREETING).map_err(|_| ShareError::Unreachable)?;
    socket.set_nodelay(true)?;
    socket.set_read_timeout(Some(ANSWER))?;
    socket.set_write_timeout(Some(ANSWER))?;
    let (id, access) = (keys.id, keys.access);
    let line = format!("{CALL} {PROTOCOL} {id} {access} {token} {name}\n");
    (&socket).write_all(line.as_bytes())?;
    let reader = BufReader::new(socket.try_clone()?);
    Ok(Door { reader, socket })
}

#[derive(Deserialize)]
pub(super) struct Meta {
    pub(super) protocol: u32,
    pub(super) version: String,
    pub(super) schema: String,
    pub(super) wrap: String,
    #[serde(default)]
    pub(super) host: bool,
    /// Missing is yes.
    pub(super) writable: Option<bool>,
    #[serde(default)]
    pub(super) looks: bool,
    #[serde(default)]
    pub(super) head: Option<u64>,
    /// The sequence its snapshot was taken at.
    #[serde(default)]
    pub(super) snapshot: Option<u64>,
}

pub(super) struct Met {
    pub(super) door: Door,
    pub(super) seal: Key,
    pub(super) host: bool,
    pub(super) writable: bool,
    pub(super) looks: bool,
    pub(super) head: Option<u64>,
    pub(super) snapshot: Option<u64>,
    /// The schema what is stored was written at.
    pub(super) schema: String,
    /// How this Lumit stands to the one that keeps the project, when it is
    /// another.
    pub(super) apart: Option<Versions>,
}

/// How a machine running the Lumit `mine` stands to the project `meta` is
/// of. `None` when it can join as it is. Versions are held against each
/// other by their numbers, so 0.10.0 is after 0.9.0.
///
/// A project of another protocol is refused outright, and so is one whose
/// version does not read as one: there is no saying which is the newer.
pub(super) fn stands(mine: &str, meta: &Meta) -> Result<Option<Versions>, ShareError> {
    use std::cmp::Ordering::{Equal, Less};
    let version: String = meta.version.chars().take(64).collect();
    let refused = |host| ShareError::Refused(Refusal::Version { host });
    if meta.protocol != PROTOCOL {
        return Err(refused(version));
    }
    if meta.version == mine && meta.schema == SCHEMA_VERSION {
        return Ok(None);
    }
    let held = |mine, theirs| Some(semver_triple(mine)?.cmp(&semver_triple(theirs)?));
    let held = held(mine, &meta.version).zip(held(SCHEMA_VERSION, &meta.schema));
    Ok(match held {
        None => return Err(refused(version)),
        Some((Equal, Equal)) => None,
        // Behind in either, and it cannot read what the project holds.
        Some((Less, _) | (_, Less)) => Some(Versions::Update { version }),
        Some(_) if meta.host => Some(Versions::Movable { version }),
        Some(_) => Some(Versions::HostFirst { version }),
    })
}

/// Find the project a seat's invite names, whichever Lumit keeps it.
pub(super) fn find(seat: &Seat) -> Result<Met, ShareError> {
    let mut door = dial(seat)?;
    let meta: Meta = serde_json::from_slice(&door.ask(META, &[], META_IS)?)?;
    let apart = stands(seat.version, &meta)?;
    let mut wrapped = [0u8; NONCE + 32 + TAG];
    hex::decode_to_slice(&meta.wrap, &mut wrapped).map_err(|_| ShareError::Unreachable)?;
    let seal = open(&seat.keys().wrap, b"wrap", &wrapped);
    let seal = seal.and_then(|seal| seal.try_into().ok());
    Ok(Met {
        door,
        seal: seal.ok_or(ShareError::Unreachable)?,
        host: meta.host,
        writable: meta.writable != Some(false),
        looks: meta.looks,
        head: meta.head,
        snapshot: meta.snapshot,
        schema: meta.schema,
        apart,
    })
}

/// Find the project a seat's invite names, to join. Not one that another
/// version of Lumit keeps: edits are what is stored, so every machine has
/// to agree on every one of them.
pub(super) fn meet(seat: &Seat) -> Result<Met, ShareError> {
    let met = find(seat)?;
    match met.apart.clone() {
        Some(apart) => Err(ShareError::Versions(apart)),
        None => Ok(met),
    }
}

/// What a snapshot seals: the whole document, who changed what up to
/// there, and the notes people have left. Without the lists beside it a
/// machine that starts from a snapshot would know nothing of what was done
/// or said before it.
#[derive(Serialize)]
pub(super) struct Stored<'a> {
    pub(super) document: &'a Document,
    pub(super) activity: &'a [Sitting],
    pub(super) notes: &'a [Note],
}

/// What a batch seals: who made it, by what clock in seconds since 1970,
/// the edits, and any notes its person left. Read back loosely, as
/// [`By::of`] and [`activity::notes_of`] have it.
#[derive(Serialize)]
pub(super) struct Batch<'a> {
    pub(super) who: Uuid,
    pub(super) name: &'a str,
    pub(super) at: u64,
    pub(super) ops: &'a Value,
    #[serde(skip_serializing_if = "<[Note]>::is_empty")]
    pub(super) notes: &'a [Note],
}

/// How many of `ops` are edits to count. One that changes nothing is there
/// to keep a place in the order, for a note or for an edit that stays on
/// its own machine, and is nobody's work.
pub(super) fn counted(ops: &[Op]) -> usize {
    let nothing = |op: &&Op| matches!(op, Op::Batch { ops } if ops.is_empty());
    ops.len() - ops.iter().filter(nothing).count()
}

/// A snapshot as it is stored: scrubbed, deflated and sealed, for its place
/// in the order.
pub(super) fn sealed_snapshot(
    seal_key: &Key,
    seat: &Seat,
    document: &Document,
    (activity, notes): (&[Sitting], &[Note]),
    seq: u64,
) -> Result<Vec<u8>, ShareError> {
    let stored = Stored {
        document,
        activity,
        notes,
    };
    let json = scrubbed(&stored, &seat.names)?;
    let packed = miniz_oxide::deflate::compress_to_vec(&json, 6);
    let sealed = seal(seal_key, &snapshot_data(seq), &packed)?;
    if sealed.len() > SNAPSHOT_LIMIT {
        return Err(too_large(sealed.len(), SNAPSHOT_LIMIT));
    }
    Ok(sealed)
}

/// Store a snapshot through the door, which wants its length first. `moved`
/// is the Lumit that takes the project over with it, for the one snapshot
/// that moves a project forward, and is said after the length.
pub(super) fn put_snapshot(
    door: &mut Door,
    seq: u64,
    sealed: &[u8],
    moved: Option<&str>,
    stop: &AtomicBool,
) -> Result<(), ShareError> {
    let length = sealed.len() as u64;
    let moved = moved.map(|version| {
        let schema = SCHEMA_VERSION;
        serde_json::json!({ "version": version, "schema": schema }).to_string()
    });
    let moved = moved.unwrap_or_default();
    let header = [&seq.to_le_bytes(), &length.to_le_bytes(), moved.as_bytes()];
    door.send(PUT_SNAPSHOT, &header)?;
    for part in sealed.chunks(PIECE) {
        if stop.load(Ordering::Relaxed) {
            return Err(ShareError::Unreachable);
        }
        door.send(PART, &[part])?;
    }
    door.ask(END, &[], OK).map(drop)
}

pub(super) struct Hello {
    pub(super) me: u32,
    pub(super) colour: u8,
    pub(super) head: u64,
    pub(super) heard: u64,
    pub(super) writable: bool,
}

pub(super) fn live(door: &mut Door, after: u64) -> Result<Hello, ShareError> {
    door.send(LIVE, &[&after.to_le_bytes()])?;
    let (kind, bytes) = door.recv()?;
    let mut bytes = &bytes[..];
    let hello = |bytes: &mut &[u8]| {
        Some(Hello {
            me: u32::from_le_bytes(number(bytes)?),
            colour: take(bytes, 1)?.first().copied()?,
            head: u64::from_le_bytes(number(bytes)?),
            heard: u64::from_le_bytes(number(bytes)?),
            writable: take(bytes, 1)? != [0],
        })
    };
    match kind {
        HELLO => hello(&mut bytes).ok_or(ShareError::OutOfTurn),
        REFUSED if bytes == [1] => Err(ShareError::Refused(Refusal::Full)),
        FAILED => Err(failed(bytes)),
        _ => Err(ShareError::OutOfTurn),
    }
}

pub(super) struct Entry {
    /// The sequence it ends at.
    pub(super) last: u64,
    /// Whose seat it came from.
    pub(super) peer: u32,
    /// The edits in it. None when the machine has had it already.
    pub(super) ops: Vec<Op>,
    pub(super) by: By,
    pub(super) notes: Vec<Note>,
}

/// Open one entry of the order, for a machine that has everything up to
/// `head`. `OutOfTurn` when it does not follow on, and `Unsafe` when it does
/// and cannot be opened or is not one this machine will hold.
pub(super) fn entry(
    seal: &Key,
    seat: &Seat,
    mut bytes: &[u8],
    head: u64,
) -> Result<Entry, ShareError> {
    let mut header = || {
        let first = u64::from_le_bytes(number(&mut bytes)?);
        let count = u32::from_le_bytes(number(&mut bytes)?);
        let peer = u32::from_le_bytes(number(&mut bytes)?);
        let base = first.checked_sub(1)?;
        Some((base, base.checked_add(u64::from(count))?, count, peer))
    };
    let (base, last, count, peer) = header().ok_or(ShareError::OutOfTurn)?;
    if last <= head {
        let (last, ops, by) = (head, Vec::new(), By::default());
        return Ok(Entry {
            last,
            peer,
            ops,
            by,
            notes: Vec::new(),
        });
    }
    // Every machine's head is the end of a batch, so one that starts
    // anywhere else has lost its place.
    if base != head {
        return Err(ShareError::OutOfTurn);
    }
    let packed = open(seal, &batch_data(base, count), bytes).ok_or(ShareError::Unsafe)?;
    let plain = miniz_oxide::inflate::decompress_to_vec_with_limit(&packed, BATCH_PLAIN);
    let plain = plain.map_err(|_| ShareError::Unsafe)?;
    let most = weigh::most(DOCUMENT_LIMIT);
    weigh::within(&plain, most).map_err(|_| ShareError::Unsafe)?;
    let batch = serde_json::from_slice::<Value>(&plain);
    let mut batch = batch.map_err(|_| ShareError::Unsafe)?;
    let ops = batch.get_mut("ops").map(Value::take);
    let ops = ops.ok_or(ShareError::Unsafe)?;
    // Who and when are the sender's word for it, and only ever shown. The
    // edits are what has to be right.
    let by = By::of(&batch, &ops);
    let notes = activity::notes_of(&batch, last);
    let ops: Vec<Op> = serde_json::from_value(ops).map_err(|_| ShareError::Unsafe)?;
    let ops = cleaned(ops, most, &seat.names, seat.root.as_deref());
    let ops = ops.map_err(|_| ShareError::Unsafe)?;
    if !ops.iter().all(sane) {
        return Err(ShareError::Unsafe);
    }
    Ok(Entry {
        last,
        peer,
        ops,
        by,
        notes,
    })
}

pub(super) struct Connected {
    pub(super) door: Door,
    pub(super) seal: Key,
    pub(super) host: bool,
    pub(super) looks: bool,
    pub(super) hello: Hello,
    /// The sequence of the snapshot the server has, and how many sealed
    /// bytes of entries follow it.
    pub(super) snapshot: u64,
    pub(super) bytes: u64,
    pub(super) people: Option<Vec<u8>>,
    /// Who changed what, as the snapshot and the entries after it make it,
    /// and the notes people have left.
    pub(super) activity: Vec<Sitting>,
    pub(super) notes: Vec<Note>,
}

/// What a machine has of the project at one place in the order: the document
/// there, and the lists as they stood. The stored snapshot is one, and so is
/// what a machine that was in the project still holds when it comes back.
pub(super) struct Had {
    pub(super) head: u64,
    pub(super) document: Document,
    pub(super) activity: Vec<Sitting>,
    pub(super) notes: Vec<Note>,
    /// The sequence of the snapshot the server has, as far as is known, and
    /// how many sealed bytes of entries have been counted since.
    pub(super) snapshot: u64,
    pub(super) bytes: u64,
}

/// Fetch the project from a door that has it: `had`, or the stored snapshot
/// for a machine that has nothing, and every entry after that applied in
/// order. Answers the document as the server has it now, on a connection
/// that is live from there.
pub(super) fn fetch(
    met: Met,
    seat: &Seat,
    stop: &AtomicBool,
    had: Option<Had>,
) -> Result<(Connected, Document), ShareError> {
    let Met {
        mut door,
        seal,
        host,
        looks,
        schema,
        apart,
        ..
    } = met;
    let root = seat.root.as_deref();
    let fetched = had.is_none();
    let had = match had {
        Some(had) => had,
        None => fetch_snapshot(
            &mut door,
            &seal,
            seat,
            apart.is_some().then_some(&schema),
            stop,
        )?,
    };
    let Had {
        head: from,
        mut document,
        activity: mut list,
        mut notes,
        snapshot,
        bytes,
    } = had;

    let (mut head, mut bytes, mut people, mut looks) = (from, bytes, None, looks);
    // Go live from there, and take in what came after. The line can go
    // again before that is done. A machine that has just fetched the whole
    // snapshot keeps it, and asks again from where it had got to until
    // nothing more has come for [`LINE_GONE`]. One that carried on from
    // what it had has nothing to lose: whoever called asks again.
    let mut last = Instant::now();
    let hello = loop {
        let mut caught = || -> Result<Hello, ShareError> {
            let hello = live(&mut door, head)?;
            while head < hello.head {
                if stop.load(Ordering::Relaxed) {
                    return Err(ShareError::Unreachable);
                }
                match door.recv()? {
                    (ENTRY, sealed) => {
                        let entered = entry(&seal, seat, &sealed, head)?;
                        let Entry {
                            last: end, ops, by, ..
                        } = entered;
                        if counted(&ops) > 0 {
                            activity::fold(&mut list, by, counted(&ops), end);
                        }
                        for note in entered.notes {
                            activity::note(&mut notes, note);
                        }
                        for mut op in ops {
                            place(&mut op, &document, root);
                            // An edit that does not apply where its author
                            // made it is not skipped: this machine would end
                            // up on a document nobody else has.
                            apply(&mut document, &op).map_err(|_| ShareError::Unsafe)?;
                        }
                        head = end;
                        bytes += sealed.len() as u64;
                        last = Instant::now();
                    }
                    (PEOPLE, seats) => people = Some(seats),
                    (LOOKS, on) => looks = on == [1],
                    (PRESENT | NOTED, _) => {}
                    (LOST, _) => return Err(ShareError::Unreachable),
                    _ => return Err(ShareError::OutOfTurn),
                }
            }
            Ok(hello)
        };
        match caught() {
            Err(ShareError::Unreachable | ShareError::Io(_))
                if fetched && last.elapsed() < LINE_GONE && !stop.load(Ordering::Relaxed) =>
            {
                thread::sleep(Duration::from_secs(1));
                door = dial(seat)?;
            }
            caught => break caught?,
        }
    };
    let connected = Connected {
        door,
        seal,
        host,
        looks,
        // The head this machine reached, which is the one it goes on from.
        hello: Hello { head, ..hello },
        snapshot,
        bytes,
        people,
        activity: list,
        notes,
    };
    Ok((connected, document))
}

/// The stored snapshot, opened: what the project was at the sequence it was
/// taken at. `older` is the schema it was written at, when an older Lumit
/// than this one keeps the project.
pub(super) fn fetch_snapshot(
    door: &mut Door,
    seal: &Key,
    seat: &Seat,
    older: Option<&String>,
    stop: &AtomicBool,
) -> Result<Had, ShareError> {
    let root = seat.root.as_deref();
    door.send(GET_SNAPSHOT, &[])?;
    let mut sealed = Vec::new();
    let snapshot = loop {
        match door.recv()? {
            // The door asks for the rest of a snapshot that was cut on its
            // way, so the parts of one may be a long time coming. One with
            // nothing in it is the door saying it is still asking.
            (PART_IS, part) if sealed.len() + part.len() <= SNAPSHOT_LIMIT => {
                sealed.extend_from_slice(&part);
            }
            // A newer snapshot has taken the place of the one that was
            // coming, and follows from its start.
            (AGAIN_IS, _) => sealed.clear(),
            (END_IS, seq) => break number(&mut &seq[..]).map(u64::from_le_bytes),
            (FAILED, why) => return Err(failed(&why)),
            _ => return Err(ShareError::OutOfTurn),
        }
        if stop.load(Ordering::Relaxed) {
            return Err(ShareError::Unreachable);
        }
    };
    let snapshot = snapshot.ok_or(ShareError::OutOfTurn)?;
    // Sealed with where it stands in the order, so an old one handed back
    // in a newer one's place does not open.
    let packed = open(seal, &snapshot_data(snapshot), &sealed).ok_or(ShareError::Unsafe)?;
    drop(sealed);
    let limit = DOCUMENT_LIMIT as usize;
    let json = miniz_oxide::inflate::decompress_to_vec_with_limit(&packed, limit);
    let json = json.map_err(|_| ShareError::Unsafe)?;
    let most = weigh::most(DOCUMENT_LIMIT);
    weigh::within(&json, most).map_err(|_| ShareError::Unsafe)?;
    let stored = serde_json::from_slice::<Value>(&json);
    let mut stored = stored.map_err(|_| ShareError::Unsafe)?;
    drop(json);
    let document = stored.get_mut("document").map(Value::take);
    // What an older Lumit stored is walked up to this one's schema before
    // it is typed, as a file that Lumit wrote is.
    let document = document.map(|document| match older {
        Some(schema) => lumit_project::migrate(document, schema),
        None => document,
    });
    let document = document.and_then(|document| serde_json::from_value(document).ok());
    let document: Document = document.ok_or(ShareError::Unsafe)?;
    let document = cleaned(document, most, &seat.names, root);
    let document = document.map_err(|_| ShareError::Unsafe)?;
    if !sane_document(&document) {
        return Err(ShareError::Unsafe);
    }
    let list = stored.get_mut("activity").map(Value::take);
    let notes = stored.get_mut("notes").map(Value::take);
    Ok(Had {
        head: snapshot,
        document,
        activity: activity::stored(list, snapshot),
        notes: activity::stored_notes(notes, snapshot),
        snapshot,
        bytes: 0,
    })
}

/// Move a project that an older Lumit keeps forward to this one: fetch what
/// is stored, build the document at the head of the order with this Lumit,
/// and store that as a new snapshot under this Lumit's version. From then on
/// the project is this version's. Everyone connected is cut off by the
/// server, and finds out how they stand when they ask for it again.
///
/// The snapshot is brought up to this Lumit's schema as a file of the older
/// Lumit's is on opening, the edits after it are applied in order, and the
/// rest of what opening a file does is done to what comes of them. If any of
/// it will not read or will not apply this stops with `Unsafe`, and nothing
/// at the server is changed: the project is still the older Lumit's, and
/// still works there. Nothing is stored that is not the whole head.
///
/// Fine to ask of a project that has been moved already. Only the host's
/// machine may: anyone else gets [`ShareError::Versions`], or `forbidden`
/// from the server.
pub(super) fn carry_forward(seat: &Seat, stop: &AtomicBool) -> Result<(), ShareError> {
    for _ in 0..FORWARD_TRIES {
        let met = find(seat)?;
        match &met.apart {
            None => return Ok(()),
            Some(Versions::Movable { .. }) => {}
            Some(apart) => return Err(ShareError::Versions(apart.clone())),
        }
        let (connected, mut document) = fetch(met, seat, stop, None)?;
        // Live only to be sent the edits. What is stored goes on a
        // connection of its own.
        let _ = connected.door.socket.shutdown(Shutdown::Both);
        lumit_project::forward_migrate(&mut document).map_err(|_| ShareError::Unsafe)?;
        let (seal, head) = (connected.seal, connected.hello.head);
        let lists = (&connected.activity[..], &connected.notes[..]);
        let sealed = sealed_snapshot(&seal, seat, &document, lists, head)?;
        let moved = Some(seat.version);
        match put_snapshot(&mut dial(seat)?, head, &sealed, moved, stop) {
            Err(ShareError::Server(code)) if code == "stale" => {}
            done => return done,
        }
    }
    Err(ShareError::OutOfTurn)
}
