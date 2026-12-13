//! Reading an Illustrator document in a process of its own.
//!
//! # In plain terms
//!
//! A file can state a small artboard and hold a picture that unpacks to more
//! memory than the machine has. How much it really needs is only known part
//! way through reading it, so no check beforehand catches it. The reading is
//! done in `lumit-media-broker` instead, with a cap on its memory and a limit
//! on its time. A file that breaks the reader ends the helper, and the caller
//! gets an error. Most reads start a helper of their own. Layers and pieces
//! are drawn by up to two kept running while they are asked for one after
//! another, each holding the document between them: see [`Server`].
//!
//! Both halves are here. [`serve`] is all the helper does, and [`open`] and
//! [`read_layer`] are the caller's side. The answer comes back on the helper's
//! standard output, and the caller checks its size before taking it.
//!
//! Runs on whichever thread asked for the file, and blocks it until the helper
//! answers or its time is up.

use std::ffi::{OsStr, OsString};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{sync_channel, RecvTimeoutError};
use std::sync::{Mutex, Once, PoisonError};
use std::time::{Duration, Instant};

use lumit_ingress::{checked_raster_bytes, checked_usize, Budget};

use super::paths::AiPath;
use super::{
    bad, open_here, open_sublayers_here, piece_box_held, piece_box_here, read_layer_held,
    read_layer_here, read_paths_here, AiArtboard, AiDocument, LIMITS, MAX_SIDE, REASONS, UNREADABLE,
};
use crate::decode::{DecodedFrame, PixelFormat};
use crate::MediaError;

/// The environment variable that overrides where the helper is, for a test or
/// for running from a build tree.
pub const BROKER_EXE_ENV: &str = "LUMIT_MEDIA_BROKER";

/// How long the helper has to answer before it is stopped. A heavy document
/// draws in a few seconds, so this only ends a read that was never going to
/// finish.
pub(super) const DEADLINE: Duration = Duration::from_secs(60);

/// The most memory the helper may hold. A large document needs the file twice
/// while one layer is picked out and the frame twice while it is drawn, and
/// this leaves room for both. A file that asks for more is one that would have
/// taken the machine's memory.
#[cfg(not(target_arch = "wasm32"))]
const MEMORY_CAP: u64 = 4 << 30;

/// The longest layer list the caller takes, in bytes. Names are short, and
/// there are never more layers than `LIMITS` counts.
const MAX_LIST: u32 = 1 << 20;

/// The longest list of paths the caller takes, in bytes: room for
/// `paths::MAX_POINTS` and a little over.
const MAX_PATHS: u32 = 64 << 20;

/// Where the helper is: beside Lumit's own executable, which is where every
/// packaging step puts it.
fn broker_exe() -> Option<PathBuf> {
    if let Some(given) = std::env::var_os(BROKER_EXE_ENV) {
        return Some(PathBuf::from(given));
    }
    let name = if cfg!(windows) {
        "lumit-media-broker.exe"
    } else {
        "lumit-media-broker"
    };
    let exe = std::env::current_exe().ok()?;
    // A test program runs from a folder below the one Cargo builds the helper
    // into, so a debug build looks one folder up as well.
    let folders = if cfg!(debug_assertions) { 2 } else { 1 };
    for folder in exe.ancestors().skip(1).take(folders) {
        let helper = folder.join(name);
        if helper.is_file() {
            return Some(helper);
        }
    }
    None
}

/// A read with no helper to ask. A debug build reads in this process, so the
/// tests of the crates above pass without the helper built. A release build
/// refuses.
fn without_helper<T>(here: impl FnOnce() -> Result<T, MediaError>) -> Result<T, MediaError> {
    if cfg!(debug_assertions) {
        here()
    } else {
        Err(bad(
            "the helper that reads Illustrator files is missing from Lumit's folder",
        ))
    }
}

pub(super) fn open(path: &Path) -> Result<AiDocument, MediaError> {
    let Some(exe) = broker_exe() else {
        return without_helper(|| open_here(path));
    };
    let args = [OsStr::new("ai-open"), path.as_os_str()];
    ask(&exe, &args, DEADLINE, read_document)
}

pub(super) fn open_sublayers(path: &Path, groups: bool) -> Result<AiDocument, MediaError> {
    let Some(exe) = broker_exe() else {
        return without_helper(|| open_sublayers_here(path, groups));
    };
    let cut = OsStr::new(if groups { "groups" } else { "sublayers" });
    let args = [OsStr::new("ai-tree"), path.as_os_str(), cut];
    ask(&exe, &args, DEADLINE, read_document)
}

pub(super) fn read_layer(
    path: &Path,
    artboard: u32,
    index: Option<u32>,
    run: Option<u32>,
    target_width: Option<u32>,
    bounds: Option<[u32; 4]>,
    deadline: Duration,
) -> Result<DecodedFrame, MediaError> {
    let Some(exe) = broker_exe() else {
        return without_helper(|| read_layer_here(path, artboard, index, run, target_width));
    };
    let number = |n: Option<u32>| n.map_or_else(|| "-".to_owned(), |n| n.to_string());
    let (index, run, target_width) = (number(index), number(run), number(target_width));
    let artboard = artboard.to_string();
    let bounds = bounds.map_or_else(|| "-".to_owned(), |[x, y, w, h]| format!("{x},{y},{w},{h}"));
    let args = [
        OsStr::new("ai-read"),
        path.as_os_str(),
        OsStr::new(&index),
        OsStr::new(&target_width),
        OsStr::new(&artboard),
        OsStr::new(&run),
        OsStr::new(&bounds),
    ];
    ask_kept(&exe, &args, deadline, read_frame)
}

pub(super) fn piece_box(
    path: &Path,
    artboard: u32,
    index: u32,
    run: u32,
) -> Result<[u32; 4], MediaError> {
    let Some(exe) = broker_exe() else {
        return without_helper(|| piece_box_here(path, artboard, index, run));
    };
    let (index, run, artboard) = (index.to_string(), run.to_string(), artboard.to_string());
    let args = [
        OsStr::new("ai-box"),
        path.as_os_str(),
        OsStr::new(&index),
        OsStr::new(&run),
        OsStr::new(&artboard),
    ];
    ask_kept(&exe, &args, DEADLINE, read_box)
}

pub(super) fn read_paths(
    path: &Path,
    artboard: u32,
    index: Option<u32>,
    run: Option<u32>,
) -> Result<Vec<AiPath>, MediaError> {
    let Some(exe) = broker_exe() else {
        return without_helper(|| read_paths_here(path, artboard, index, run));
    };
    let number = |n: Option<u32>| n.map_or_else(|| "-".to_owned(), |n| n.to_string());
    let (index, run, artboard) = (number(index), number(run), artboard.to_string());
    let args = [
        OsStr::new("ai-paths"),
        path.as_os_str(),
        OsStr::new(&index),
        OsStr::new(&artboard),
        OsStr::new(&run),
    ];
    ask(&exe, &args, DEADLINE, |from| listed(from, MAX_PATHS))
}

/// All the helper does: read what `args` ask for and write the answer to
/// `out`. The arguments are `ai-open <path>`, `ai-tree <path>` with `groups` or `sublayers` after it, `ai-box <path>` with a
/// layer index and a piece's run after it, `ai-paths <path>` with a
/// layer index and a run after it, or `ai-read <path>` with a layer index, a target width and a run
/// after it, each a number or `-` for none. `ai-serve` answers `ai-read` and
/// `ai-box` requests on its input one after another, until the input closes;
/// an `ai-read` there may end with the piece's box, `left,top,width,height`.
pub fn serve(args: &[OsString], out: &mut dyn Write) -> Result<(), MediaError> {
    cap_own_memory();
    let text = |at: usize| args.get(at).and_then(|arg| arg.to_str());
    let number = |at: usize| text(at).and_then(|digits| digits.parse::<u32>().ok());
    match (text(0), args.get(1)) {
        (Some("ai-open"), Some(path)) => list(out, &open_here(Path::new(path))?)?,
        (Some("ai-serve"), _) => serve_kept(&mut std::io::stdin().lock(), out)?,
        (Some("ai-tree"), Some(path)) => list(
            out,
            &open_sublayers_here(Path::new(path), text(2) != Some("sublayers"))?,
        )?,
        (Some("ai-paths"), Some(path)) => {
            let artboard = number(3).unwrap_or(0);
            let paths = read_paths_here(Path::new(path), artboard, number(2), number(4))?;
            list(out, &paths)?;
        }
        (Some("ai-box"), Some(path)) => {
            let (Some(index), Some(run)) = (number(2), number(3)) else {
                return Err(bad("the helper was not asked for anything it does"));
            };
            let artboard = number(4).unwrap_or(0);
            for side in piece_box_here(Path::new(path), artboard, index, run)? {
                out.write_all(&side.to_le_bytes())?;
            }
        }
        (Some("ai-read"), Some(path)) => {
            let artboard = number(4).unwrap_or(0);
            let frame =
                read_layer_here(Path::new(path), artboard, number(2), number(5), number(3))?;
            out.write_all(&frame.width.to_le_bytes())?;
            out.write_all(&frame.height.to_le_bytes())?;
            out.write_all(&frame.rgba)?;
        }
        _ => return Err(bad("the helper was not asked for anything it does")),
    }
    out.flush()?;
    Ok(())
}

fn side_in_range(side: u32) -> bool {
    (1..=MAX_SIDE).contains(&side)
}

/// `value` onto the helper's output: its length, then that many bytes.
fn list(out: &mut dyn Write, value: &impl serde::Serialize) -> Result<(), MediaError> {
    let list = bincode::serialize(value).map_err(|_| bad(UNREADABLE))?;
    let length = u32::try_from(list.len()).map_err(|_| bad(UNREADABLE))?;
    out.write_all(&length.to_le_bytes())?;
    out.write_all(&list)?;
    Ok(())
}

fn listed<T: serde::de::DeserializeOwned>(from: &mut dyn Read, most: u32) -> Option<T> {
    let mut length = [0u8; 4];
    from.read_exact(&mut length).ok()?;
    let length = u32::from_le_bytes(length);
    if length > most {
        return None;
    }
    let mut list = vec![0u8; usize::try_from(length).ok()?];
    from.read_exact(&mut list).ok()?;
    bincode::deserialize(&list).ok()
}

fn read_document(from: &mut dyn Read) -> Option<AiDocument> {
    let doc: AiDocument = listed(from, MAX_LIST)?;
    let sides = |a: &AiArtboard| side_in_range(a.width) && side_in_range(a.height);
    (!doc.artboards.is_empty() && doc.artboards.iter().all(sides)).then_some(doc)
}

/// A piece's box off the helper's output: left, top, width and height, held
/// to the same limits as a frame.
fn read_box(from: &mut dyn Read) -> Option<[u32; 4]> {
    let mut sides = [0u32; 4];
    for side in &mut sides {
        let mut number = [0u8; 4];
        from.read_exact(&mut number).ok()?;
        *side = u32::from_le_bytes(number);
    }
    let [left, top, width, height] = sides;
    (left < MAX_SIDE && top < MAX_SIDE && side_in_range(width) && side_in_range(height))
        .then_some(sides)
}

/// A frame off the helper's output: its width and height, then its pixels.
/// The size is the helper's word for it, so it is held to the same limits as
/// the file's own before anything is set aside for it.
fn read_frame(from: &mut dyn Read) -> Option<DecodedFrame> {
    let mut number = [0u8; 4];
    from.read_exact(&mut number).ok()?;
    let width = u32::from_le_bytes(number);
    from.read_exact(&mut number).ok()?;
    let height = u32::from_le_bytes(number);
    if !side_in_range(width) || !side_in_range(height) {
        return None;
    }
    let bytes = checked_raster_bytes(u64::from(width), u64::from(height), 4, 1).ok()?;
    let mut rgba = Budget::new(LIMITS)
        .vec_with_capacity::<u8>(checked_usize(bytes).ok()?)
        .ok()?;
    from.take(bytes).read_to_end(&mut rgba).ok()?;
    (u64::try_from(rgba.len()).ok() == Some(bytes)).then_some(DecodedFrame {
        width,
        height,
        rgba,
        format: PixelFormat::Srgb8,
    })
}

/// Start the helper with no console window of its own. It is a console
/// program and Lumit is a windowed one, so on Windows each one would open a
/// window in front of the editor.
fn no_console(command: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    let _ = command;
}

/// Run the helper once and take its answer with `read`.
///
/// The helper is stopped whatever happens: it has answered, it has run past
/// `deadline`, or what it wrote was not an answer.
fn ask<T: Send + 'static>(
    exe: &Path,
    args: &[&OsStr],
    deadline: Duration,
    read: fn(&mut dyn Read) -> Option<T>,
) -> Result<T, MediaError> {
    let mut command = Command::new(exe);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    no_console(&mut command);
    let would_not_start = || bad("the helper that reads Illustrator files would not start");
    let mut child = command.spawn().map_err(|_| would_not_start())?;
    // Kept until the helper has gone. A helper that can't be capped is not
    // left to run.
    let cap = cap_memory(&child);
    let (Some(mut answer), Some(reason), Some(_)) =
        (child.stdout.take(), child.stderr.take(), &cap)
    else {
        stop(&mut child);
        return Err(would_not_start());
    };

    // The answer is read on a thread of its own so the wait for it can end.
    // Stopping the helper closes its output, which ends the thread.
    let (send, receive) = sync_channel(1);
    let reading = std::thread::Builder::new()
        .name("ai-helper".to_owned())
        .spawn(move || {
            let _ = send.send(read(&mut answer));
        });
    let answer = match reading {
        Ok(_) => receive.recv_timeout(deadline),
        Err(_) => Err(RecvTimeoutError::Disconnected),
    };
    stop(&mut child);
    match answer {
        Ok(Some(answer)) => Ok(answer),
        Err(RecvTimeoutError::Timeout) => Err(bad("the file took too long to read")),
        _ => Err(said(reason)),
    }
}

fn stop(child: &mut Child) {
    let _ = child.kill();
    let _ = child.wait();
}

/// A helper kept running between reads, which holds the document it last read:
/// a layer cut into hundreds of pieces is drawn a piece at a time, and each
/// read after the first skips reading and cutting the whole file again.
///
/// Up to [`KEPT`] are kept: the second only for a read that comes while the
/// first is busy, as when the pieces of a frame are read ahead two at a time.
/// Each holds its own copy of the document. A read that comes while both are
/// busy waits for one, so reading never holds more than [`KEPT`] documents.
/// Each is stopped once [`IDLE`] goes by with nothing asked of it, which lets
/// go of what it holds.
struct Server {
    child: Child,
    /// Kept until the helper has gone, as in [`ask`].
    _cap: Cap,
    input: ChildStdin,
    /// Lent to the thread that waits for each answer, and given back with it.
    output: Option<ChildStdout>,
    used: Instant,
}

#[cfg(windows)]
type Cap = Job;
#[cfg(not(windows))]
type Cap = ();

/// How many helpers are kept running at most.
const KEPT: usize = 2;

static SERVERS: [Mutex<Option<Server>>; KEPT] = [Mutex::new(None), Mutex::new(None)];

/// How long a kept helper waits for the next read before it is stopped.
const IDLE: Duration = Duration::from_secs(3);

/// The most arguments a request to a kept helper has, and the longest one, in
/// bytes.
const MOST_ARGS: u32 = 8;
const LONGEST_ARG: u32 = 1 << 16;

/// [`ask`], of the kept helper when it is free.
fn ask_kept<T: Send + 'static>(
    exe: &Path,
    args: &[&OsStr],
    deadline: Duration,
    read: fn(&mut dyn Read) -> Option<T>,
) -> Result<T, MediaError> {
    let Some(request) = request(args) else {
        return ask(exe, args, deadline, read);
    };
    // A free one, or else the read waits its turn at one of them: a helper
    // more for each read that comes at once would each hold the document.
    let mut slot = SERVERS
        .iter()
        .find_map(|slot| slot.try_lock().ok())
        .unwrap_or_else(|| {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let at = NEXT.fetch_add(1, Ordering::Relaxed) % KEPT;
            SERVERS[at].lock().unwrap_or_else(PoisonError::into_inner)
        });
    // A helper that has gone since its last answer is started again, once.
    for _ in 0..2 {
        if slot.is_none() {
            *slot = start(exe);
        }
        let Some(server) = slot.as_mut() else {
            break;
        };
        let sent = server
            .input
            .write_all(&request)
            .and_then(|()| server.input.flush());
        if sent.is_err() {
            if let Some(mut gone) = slot.take() {
                stop(&mut gone.child);
            }
            continue;
        }
        let answer = answered(server, deadline, read);
        // One that gave no answer to go on from, or is still at the last
        // read past its time, is stopped.
        if slot.as_ref().is_some_and(|kept| kept.output.is_none()) {
            if let Some(mut gone) = slot.take() {
                stop(&mut gone.child);
            }
        }
        match answer {
            Some(answer) => return answer,
            // The read is done again in a helper of its own, which says why
            // it fails.
            None => break,
        }
    }
    drop(slot);
    ask(exe, args, deadline, read)
}

/// `args` as a request to a kept helper: how many there are, then each one's
/// length and bytes. `None` for an argument that is not text.
fn request(args: &[&OsStr]) -> Option<Vec<u8>> {
    let mut request = u32::try_from(args.len()).ok()?.to_le_bytes().to_vec();
    for arg in args {
        let arg = arg.to_str()?.as_bytes();
        request.extend_from_slice(&u32::try_from(arg.len()).ok()?.to_le_bytes());
        request.extend_from_slice(arg);
    }
    Some(request)
}

/// A piece's box as a request gives it, `left,top,width,height`.
fn sides(text: &str) -> Option<[u32; 4]> {
    let mut sides = text.split(',').map(|side| side.parse::<u32>().ok());
    let found = [
        sides.next()??,
        sides.next()??,
        sides.next()??,
        sides.next()??,
    ];
    sides.next().is_none().then_some(found)
}

/// A request off a kept helper's input, as [`request`] wrote it. `None` when
/// the input has closed or holds no request.
fn requested(from: &mut dyn Read) -> Option<Vec<String>> {
    let mut number = [0u8; 4];
    from.read_exact(&mut number).ok()?;
    let count = u32::from_le_bytes(number);
    if count > MOST_ARGS {
        return None;
    }
    (0..count)
        .map(|_| {
            from.read_exact(&mut number).ok()?;
            let length = u32::from_le_bytes(number);
            if length > LONGEST_ARG {
                return None;
            }
            let mut arg = vec![0u8; usize::try_from(length).ok()?];
            from.read_exact(&mut arg).ok()?;
            String::from_utf8(arg).ok()
        })
        .collect()
}

/// Start a helper that answers one read after another, under the cap.
fn start(exe: &Path) -> Option<Server> {
    let mut command = Command::new(exe);
    command
        .arg("ai-serve")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    no_console(&mut command);
    let mut child = command.spawn().ok()?;
    let (Some(cap), Some(input), Some(output)) =
        (cap_memory(&child), child.stdin.take(), child.stdout.take())
    else {
        stop(&mut child);
        return None;
    };
    watch_idle();
    Some(Server {
        child,
        _cap: cap,
        input,
        output: Some(output),
        used: Instant::now(),
    })
}

/// The kept helper's answer to the request just sent it. `None` when it gave
/// none it could go on from: it ran past `deadline`, went away, or wrote what
/// is not an answer.
fn answered<T: Send + 'static>(
    server: &mut Server,
    deadline: Duration,
    read: fn(&mut dyn Read) -> Option<T>,
) -> Option<Result<T, MediaError>> {
    let mut output = server.output.take()?;
    let (send, receive) = sync_channel(1);
    std::thread::Builder::new()
        .name("ai-helper".to_owned())
        .spawn(move || {
            let said = said_back(&mut output, read);
            let _ = send.send((said, output));
        })
        .ok()?;
    let (said, output) = match receive.recv_timeout(deadline) {
        Ok(answer) => answer,
        Err(RecvTimeoutError::Timeout) => return Some(Err(bad("the file took too long to read"))),
        Err(RecvTimeoutError::Disconnected) => return None,
    };
    let said = said?;
    server.output = Some(output);
    server.used = Instant::now();
    Some(said)
}

/// One answer off a kept helper's output: a byte that says whether it read
/// the file, then the answer as `read` takes it, or the reason it could not.
fn said_back<T>(
    from: &mut dyn Read,
    read: fn(&mut dyn Read) -> Option<T>,
) -> Option<Result<T, MediaError>> {
    let mut status = [0u8; 1];
    from.read_exact(&mut status).ok()?;
    match status {
        [0] => read(from).map(Ok),
        [1] => {
            let mut number = [0u8; 4];
            from.read_exact(&mut number).ok()?;
            let length = u32::from_le_bytes(number);
            if length > 1024 {
                return None;
            }
            let mut text = vec![0u8; usize::try_from(length).ok()?];
            from.read_exact(&mut text).ok()?;
            Some(Err(known(&String::from_utf8_lossy(&text))))
        }
        _ => None,
    }
}

/// Stop each kept helper once it has been left with nothing to do for
/// [`IDLE`]. Started with the first one, and watches for as long as Lumit runs.
fn watch_idle() {
    static WATCHING: Once = Once::new();
    WATCHING.call_once(|| {
        let _ = std::thread::Builder::new()
            .name("ai-helper-idle".to_owned())
            .spawn(|| loop {
                std::thread::sleep(Duration::from_secs(1));
                for slot in &SERVERS {
                    let mut slot = slot.lock().unwrap_or_else(PoisonError::into_inner);
                    if slot
                        .as_ref()
                        .is_some_and(|kept| kept.used.elapsed() >= IDLE)
                    {
                        if let Some(mut kept) = slot.take() {
                            stop(&mut kept.child);
                        }
                    }
                }
            });
    });
}

/// What a kept helper does: answer each read it is sent, holding the
/// document between them, until its input closes.
fn serve_kept(input: &mut dyn Read, out: &mut dyn Write) -> Result<(), MediaError> {
    let mut held = None;
    while let Some(args) = requested(input) {
        let text = |at: usize| args.get(at).map(String::as_str);
        let number = |at: usize| text(at).and_then(|digits| digits.parse::<u32>().ok());
        let answer = match (text(0), text(1)) {
            (Some("ai-read"), Some(path)) => read_layer_held(
                &mut held,
                Path::new(path),
                (number(4).unwrap_or(0), number(2), number(5)),
                number(3),
                text(6).and_then(sides),
            )
            .map(|frame| {
                let mut answer = Vec::with_capacity(8);
                answer.extend_from_slice(&frame.width.to_le_bytes());
                answer.extend_from_slice(&frame.height.to_le_bytes());
                (answer, Some(frame.rgba))
            }),
            (Some("ai-box"), Some(path)) => match (number(2), number(3)) {
                (Some(index), Some(run)) => {
                    let at = (number(4).unwrap_or(0), index, run);
                    piece_box_held(&mut held, Path::new(path), at).map(|sides| {
                        let head = sides.iter().flat_map(|side| side.to_le_bytes());
                        (head.collect(), None)
                    })
                }
                _ => Err(bad("the helper was not asked for anything it does")),
            },
            _ => Err(bad("the helper was not asked for anything it does")),
        };
        match answer {
            Ok((head, pixels)) => {
                out.write_all(&[0])?;
                out.write_all(&head)?;
                if let Some(pixels) = pixels {
                    out.write_all(&pixels)?;
                }
            }
            Err(why) => {
                let why = why.to_string();
                let why = why
                    .as_bytes()
                    .get(..why.len().min(1024))
                    .unwrap_or_default();
                out.write_all(&[1])?;
                out.write_all(&u32::try_from(why.len()).unwrap_or(0).to_le_bytes())?;
                out.write_all(why)?;
            }
        }
        out.flush()?;
    }
    Ok(())
}

/// The helper's reason for failing, off its error output, as one of this
/// module's own. A helper that died without giving one could not read the
/// file.
fn said(reason: impl Read) -> MediaError {
    let mut text = String::new();
    let _ = reason.take(1024).read_to_string(&mut text);
    known(&text)
}

/// The helper's reason `text` as one of this module's own, or [`UNREADABLE`]
/// when it is none of them.
fn known(text: &str) -> MediaError {
    let known = REASONS
        .iter()
        .find(|known| text.trim_end().ends_with(**known));
    bad(known.copied().unwrap_or(UNREADABLE))
}

/// A Windows job object holding the helper to [`MEMORY_CAP`]. Closing it ends
/// the helper, so one is never left running after Lumit has gone.
#[cfg(windows)]
struct Job(*mut std::ffi::c_void);

// SAFETY: a job handle is a kernel handle, which any thread may use or close.
// `Job` is only ever closed once, by its `Drop`.
#[cfg(windows)]
#[allow(unsafe_code)]
unsafe impl Send for Job {}

#[cfg(windows)]
#[link(name = "kernel32")]
extern "system" {
    fn CreateJobObjectW(
        attributes: *const std::ffi::c_void,
        name: *const u16,
    ) -> *mut std::ffi::c_void;
    fn SetInformationJobObject(
        job: *mut std::ffi::c_void,
        class: u32,
        information: *const std::ffi::c_void,
        length: u32,
    ) -> i32;
    fn AssignProcessToJobObject(job: *mut std::ffi::c_void, process: *mut std::ffi::c_void) -> i32;
    fn CloseHandle(handle: *mut std::ffi::c_void) -> i32;
}

/// `JOBOBJECT_EXTENDED_LIMIT_INFORMATION`, from winnt.h.
#[cfg(windows)]
#[repr(C)]
#[derive(Default)]
struct JobLimits {
    per_process_user_time: i64,
    per_job_user_time: i64,
    flags: u32,
    minimum_working_set: usize,
    maximum_working_set: usize,
    active_processes: u32,
    affinity: usize,
    priority_class: u32,
    scheduling_class: u32,
    io: [u64; 6],
    process_memory: usize,
    job_memory: usize,
    peak_process_memory: usize,
    peak_job_memory: usize,
}

#[cfg(all(windows, target_pointer_width = "64"))]
const _: () = assert!(std::mem::size_of::<JobLimits>() == 144);

#[cfg(windows)]
impl Drop for Job {
    #[allow(unsafe_code)]
    fn drop(&mut self) {
        // SAFETY: the handle came from `CreateJobObjectW`, was checked, and is
        // closed nowhere else.
        unsafe {
            CloseHandle(self.0);
        }
    }
}

/// Put the helper under the memory cap. `None` when it could not be done.
#[cfg(windows)]
#[allow(unsafe_code)]
fn cap_memory(child: &Child) -> Option<Job> {
    use std::os::windows::io::AsRawHandle;
    /// `JobObjectExtendedLimitInformation`, from winnt.h.
    const EXTENDED_LIMITS: u32 = 9;
    /// `JOB_OBJECT_LIMIT_PROCESS_MEMORY` and `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`.
    const FLAGS: u32 = 0x0100 | 0x2000;

    let limits = JobLimits {
        flags: FLAGS,
        process_memory: usize::try_from(MEMORY_CAP).unwrap_or(usize::MAX),
        ..JobLimits::default()
    };
    // SAFETY: plain Win32 calls. The job handle is checked before it is used
    // and `Job` closes it. `limits` has the layout the call reads and outlives
    // it, and the length passed is its own. The process handle is `child`'s,
    // which is open for as long as `child` is.
    unsafe {
        let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        if job.is_null() {
            return None;
        }
        let job = Job(job);
        let set = SetInformationJobObject(
            job.0,
            EXTENDED_LIMITS,
            std::ptr::from_ref(&limits).cast(),
            u32::try_from(std::mem::size_of::<JobLimits>()).ok()?,
        );
        (set != 0 && AssignProcessToJobObject(job.0, child.as_raw_handle()) != 0).then_some(job)
    }
}

/// Off Windows the helper caps itself as it starts: see [`cap_own_memory`].
#[cfg(not(windows))]
fn cap_memory(_child: &Child) -> Option<()> {
    Some(())
}

/// The helper's cap on its own memory, set before it opens the file.
///
/// A limit on address space, which the kernel holds it to: past it the next
/// request for memory is refused, and the helper ends on that.
///
/// macOS counts what a process is given before it runs a line, which on an
/// Apple silicon Mac is some 460 GiB of address space, and refuses a limit
/// below what the process already has. So there the limit is the cap on top
/// of that. macOS 27 holds a process to it exactly. Older releases, which
/// Lumit still runs on, took the call and held nothing to it, so on macOS the
/// helper also watches itself: see [`hold_to`].
#[cfg(unix)]
#[allow(unsafe_code)]
fn cap_own_memory() {
    /// `struct rlimit`, from sys/resource.h.
    #[repr(C)]
    struct Limit {
        soft: u64,
        hard: u64,
    }
    extern "C" {
        fn setrlimit(resource: std::os::raw::c_int, limit: *const Limit) -> std::os::raw::c_int;
    }
    /// `RLIMIT_AS`, from sys/resource.h.
    const ADDRESS_SPACE: std::os::raw::c_int = if cfg!(target_os = "macos") { 5 } else { 9 };

    #[cfg(target_os = "macos")]
    let cap = MEMORY_CAP.saturating_add(own_address_space().unwrap_or(0));
    #[cfg(not(target_os = "macos"))]
    let cap = MEMORY_CAP;
    let limit = Limit {
        soft: cap,
        hard: cap,
    };
    // SAFETY: a plain libc call that reads `limit`, which has the layout it
    // expects on every 64-bit target and outlives it.
    unsafe {
        setrlimit(ADDRESS_SPACE, &limit);
    }
    #[cfg(target_os = "macos")]
    hold_to(MEMORY_CAP);
}

/// How often the helper on macOS looks at what it holds. Memory can be taken
/// at ten gigabytes a second, so the cap is passed by about a hundred
/// megabytes before the helper is ended: 110 MiB, measured on an M-series
/// Mac writing as fast as it could.
#[cfg(target_os = "macos")]
const WATCH: Duration = Duration::from_millis(10);

/// End this process when it holds more than `cap` bytes, or when what it
/// holds can't be read: a helper that can't be capped is not left to run.
///
/// The cap for a macOS that takes a limit and does not keep it. A thread that
/// does nothing else looks every [`WATCH`].
#[cfg(target_os = "macos")]
fn hold_to(cap: u64) {
    let watch = std::thread::Builder::new()
        .name("memory-cap".to_owned())
        .spawn(move || loop {
            if own_footprint().is_none_or(|held| held > cap) {
                std::process::exit(1);
            }
            std::thread::sleep(WATCH);
        });
    if watch.is_err() {
        std::process::exit(1);
    }
}

/// One of libproc's reports on this process, as the twelve 64-bit numbers
/// both of the two asked for here are. `None` when the system will not say.
#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
fn own_report(
    ask: impl FnOnce(std::os::raw::c_int, *mut [u64; 12]) -> bool,
    at: usize,
) -> Option<u64> {
    let mut report = [0u64; 12];
    let pid = std::os::raw::c_int::try_from(std::process::id()).ok()?;
    ask(pid, &mut report)
        .then(|| report.get(at).copied())
        .flatten()
}

/// The memory this process holds, as Activity Monitor counts it: what is its
/// own and in use, compressed or not.
#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
fn own_footprint() -> Option<u64> {
    /// `RUSAGE_INFO_V0`, from sys/resource.h.
    const V0: std::os::raw::c_int = 0;
    /// Where `ri_phys_footprint` is in `struct rusage_info_v0`, after a UUID
    /// that fills the first two.
    const FOOTPRINT: usize = 9;
    extern "C" {
        fn proc_pid_rusage(
            pid: std::os::raw::c_int,
            flavor: std::os::raw::c_int,
            usage: *mut [u64; 12],
        ) -> std::os::raw::c_int;
    }
    // SAFETY: a plain libproc call that fills `usage`, which is the 96 bytes
    // the flavour asked for writes and outlives the call.
    own_report(
        |pid, usage| unsafe { proc_pid_rusage(pid, V0, usage) == 0 },
        FOOTPRINT,
    )
}

/// The address space this process has, used or not, which is what the kernel
/// measures a limit on it against.
#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
fn own_address_space() -> Option<u64> {
    /// `PROC_PIDTASKINFO`, from sys/proc_info.h. `pti_virtual_size` is the
    /// first number in the `struct proc_taskinfo` it fills.
    const TASK_INFO: std::os::raw::c_int = 4;
    /// The size of that structure, which the call returns when it has filled
    /// it.
    const SIZE: std::os::raw::c_int = 96;
    extern "C" {
        fn proc_pidinfo(
            pid: std::os::raw::c_int,
            flavor: std::os::raw::c_int,
            arg: u64,
            buffer: *mut [u64; 12],
            size: std::os::raw::c_int,
        ) -> std::os::raw::c_int;
    }
    // SAFETY: a plain libproc call that fills `info`, which is the `SIZE`
    // bytes it is told it may write and outlives the call.
    own_report(
        |pid, info| unsafe { proc_pidinfo(pid, TASK_INFO, 0, info, SIZE) == SIZE },
        0,
    )
}

/// On Windows the caller caps the helper: see [`cap_memory`].
#[cfg(not(unix))]
fn cap_own_memory() {}

#[cfg(test)]
#[cfg(target_os = "macos")]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::{cap_own_memory, hold_to, own_address_space, own_footprint, MEMORY_CAP, WATCH};
    use std::process::Command;
    use std::time::Duration;

    const HELD: &str = "LUMIT_TEST_HELD_TO_A_CAP";
    const MIB: u64 = 1 << 20;

    /// Take a gigabyte in pieces, written to so that it is held, saying how
    /// much is held after each. A piece refused ends it early.
    fn take_a_gigabyte() {
        let mut taken = Vec::new();
        for _ in 0..64 {
            let mut piece = Vec::<u8>::new();
            if piece.try_reserve_exact(16 << 20).is_err() {
                return;
            }
            piece.resize(16 << 20, 1);
            taken.push(std::hint::black_box(piece));
            println!("{}", own_footprint().unwrap() / MIB);
            // Give the watcher a turn, since on a busy Mac it can miss the
            // whole gigabyte going by between two of its looks.
            std::thread::sleep(2 * WATCH);
        }
    }

    /// Run this test again as a process held in the way `how` names, and
    /// answer how it ended and the most it said it held, in MiB.
    fn held(how: &str) -> (Option<i32>, u64) {
        let child = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "ai::helper::tests::a_process_is_held_to_its_cap"])
            .args(["--nocapture", "--test-threads=1"])
            .env(HELD, how)
            .output()
            .unwrap();
        let reached = String::from_utf8_lossy(&child.stdout)
            .lines()
            .filter_map(|line| line.trim().parse::<u64>().ok())
            .next_back()
            .unwrap_or(0);
        (child.status.code(), reached)
    }

    /// Both caps on macOS, each against a process that asks for a gigabyte
    /// with far less allowed. The process is this test, run a second time.
    #[test]
    fn a_process_is_held_to_its_cap() {
        match std::env::var(HELD).as_deref() {
            // The watcher, 64 MiB above what the process starts with.
            Ok("watched") => {
                hold_to(own_footprint().unwrap() + 64 * MIB);
                take_a_gigabyte();
                std::thread::sleep(Duration::from_secs(5));
                std::process::exit(0);
            }
            // The kernel's limit, as the helper sets it. The cap itself is
            // more than a test should take, so the process first sets aside
            // all but 64 MiB of it, untouched and so costing nothing.
            Ok("limited") => {
                cap_own_memory();
                let mut aside = Vec::<u8>::new();
                let most = usize::try_from(MEMORY_CAP - 64 * MIB).unwrap();
                aside.try_reserve_exact(most).unwrap();
                take_a_gigabyte();
                std::process::exit(0);
            }
            _ => {}
        }
        let before = own_footprint().unwrap();
        let piece = std::hint::black_box(vec![1u8; 32 << 20]);
        let grew = own_footprint().unwrap() - before;
        assert!(grew >= 24 * MIB, "32 MiB taken reads as {grew} bytes");
        drop(piece);
        assert!(own_address_space().unwrap() > grew);

        let (ended, reached) = held("watched");
        assert_eq!(ended, Some(1), "the watcher ends it");
        assert!(reached < 512, "held {reached} MiB against a cap near 64");

        // Refused by the kernel within the 64 MiB left, give or take what
        // the allocator had in hand already.
        let (ended, reached) = held("limited");
        assert_eq!(ended, Some(0), "refused, and it stopped asking");
        assert!(
            reached < 256,
            "held {reached} MiB with 64 left under the limit"
        );
    }
}

#[cfg(test)]
mod kept {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::{read_box, read_frame, request, said_back, serve_kept};
    use crate::ai::tests::with_sublayers;
    use crate::ai::{piece, piece_box_here, read_layer_here};
    use std::ffi::OsStr;
    use std::io::Cursor;

    /// Pieces read one after another from a helper that holds the document
    /// come out as each read in a helper of its own, and a read it can't do
    /// is told back without stopping it.
    #[test]
    fn a_kept_helper_answers_each_read_as_a_helper_of_its_own() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("figure.ai");
        std::fs::write(&path, with_sublayers()).unwrap();
        let at = path.as_os_str();
        let mut input = Vec::new();
        for args in [
            [
                OsStr::new("ai-read"),
                at,
                OsStr::new("1"),
                OsStr::new("-"),
                OsStr::new("0"),
                OsStr::new("2147483649"),
            ],
            [
                OsStr::new("ai-read"),
                at,
                OsStr::new("1"),
                OsStr::new("-"),
                OsStr::new("0"),
                OsStr::new("2147483651"),
            ],
            [
                OsStr::new("ai-read"),
                at,
                OsStr::new("1"),
                OsStr::new("-"),
                OsStr::new("0"),
                OsStr::new("2147483650"),
            ],
        ] {
            input.extend(request(&args).unwrap());
        }
        input.extend(
            request(&[
                OsStr::new("ai-box"),
                at,
                OsStr::new("1"),
                OsStr::new("2147483650"),
            ])
            .unwrap(),
        );
        input.extend(
            request(&[
                OsStr::new("ai-read"),
                at,
                OsStr::new("1"),
                OsStr::new("-"),
                OsStr::new("0"),
                OsStr::new("-"),
            ])
            .unwrap(),
        );
        // The hat again, on a box given with it, and on one that does not fit.
        let [x, y, w, h] = piece_box_here(&path, 0, 1, piece(2)).unwrap();
        for given in [format!("{x},{y},{w},{h}"), "0,0,99,99".to_owned()] {
            input.extend(
                request(&[
                    OsStr::new("ai-read"),
                    at,
                    OsStr::new("1"),
                    OsStr::new("-"),
                    OsStr::new("0"),
                    OsStr::new("2147483650"),
                    OsStr::new(&given),
                ])
                .unwrap(),
            );
        }
        assert_eq!(piece(1), 2_147_483_649);

        let mut out = Vec::new();
        serve_kept(&mut Cursor::new(input), &mut out).unwrap();
        let mut answers = Cursor::new(out);
        let body = said_back(&mut answers, read_frame).unwrap().unwrap();
        let own = read_layer_here(&path, 0, Some(1), Some(piece(1)), None).unwrap();
        assert_eq!(
            (body.width, body.height, &body.rgba),
            (own.width, own.height, &own.rgba)
        );
        assert!(
            said_back(&mut answers, read_frame).unwrap().is_err(),
            "no fourth piece"
        );
        let hat = said_back(&mut answers, read_frame).unwrap().unwrap();
        let own = read_layer_here(&path, 0, Some(1), Some(piece(2)), None).unwrap();
        assert_eq!(hat.rgba, own.rgba);
        let sides = said_back(&mut answers, read_box).unwrap().unwrap();
        assert_eq!(sides, piece_box_here(&path, 0, 1, piece(2)).unwrap());
        let whole = said_back(&mut answers, read_frame).unwrap().unwrap();
        assert_eq!(
            whole.rgba,
            read_layer_here(&path, 0, Some(1), None, None).unwrap().rgba
        );
        for _ in 0..2 {
            let again = said_back(&mut answers, read_frame).unwrap().unwrap();
            assert_eq!(again.rgba, hat.rgba);
        }
        assert!(
            said_back(&mut answers, read_frame).is_none(),
            "nothing more"
        );
    }
}
