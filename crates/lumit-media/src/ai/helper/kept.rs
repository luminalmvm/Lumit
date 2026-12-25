use std::sync::TryLockError;

use super::*;
use crate::ai::paths::objects_held;

struct Server {
    child: Child,
    _cap: lumit_tether::Job,
    input: ChildStdin,
    output: Option<ChildStdout>,
    used: Instant,
    file: OsString,
}

const KEPT: usize = 2;

static SERVERS: [Mutex<Option<Server>>; KEPT] = [Mutex::new(None), Mutex::new(None)];

const IDLE: Duration = Duration::from_secs(3);

const MOST_ARGS: u32 = 8;
const LONGEST_ARG: u32 = 1 << 16;

pub(super) fn ask_kept<T: Send + 'static>(
    exe: &Path,
    args: &[&OsStr],
    deadline: Duration,
    wait: bool,
    read: fn(&mut dyn Read) -> Option<T>,
) -> Result<T, MediaError> {
    let Some(request) = request(args) else {
        return ask(exe, args, deadline, read);
    };
    let started = Instant::now();
    let left = || deadline.saturating_sub(started.elapsed());
    let free = |slot: &'static Mutex<Option<Server>>| match slot.try_lock() {
        Ok(slot) => Some(slot),
        Err(TryLockError::Poisoned(slot)) => Some(slot.into_inner()),
        Err(TryLockError::WouldBlock) => None,
    };
    let file = args.get(1).copied().unwrap_or_default();
    let holding = |wanted: Option<&OsStr>| {
        let mut slots = SERVERS.iter().filter_map(free);
        slots.find(|slot| slot.as_ref().map(|kept| kept.file.as_os_str()) == wanted)
    };
    let mut slot = loop {
        let found = holding(Some(file)).or_else(|| holding(None));
        if let Some(slot) = found.or_else(|| SERVERS.iter().find_map(free)) {
            break slot;
        }
        if !wait {
            return ask(exe, args, left(), read);
        }
        if left().is_zero() {
            return Err(bad("the file took too long to read"));
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    for _ in 0..2 {
        if slot.is_none() {
            *slot = start(exe);
        }
        let Some(server) = slot.as_mut() else {
            break;
        };
        server.file = file.to_owned();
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
        let answer = answered(server, left(), read);
        if slot.as_ref().is_some_and(|kept| kept.output.is_none()) {
            if let Some(mut gone) = slot.take() {
                stop(&mut gone.child);
            }
        }
        match answer {
            Some(answer) => return answer,
            None => break,
        }
    }
    drop(slot);
    ask(exe, args, left(), read)
}

fn request(args: &[&OsStr]) -> Option<Vec<u8>> {
    let mut request = u32::try_from(args.len()).ok()?.to_le_bytes().to_vec();
    for arg in args {
        let arg = arg.to_str()?.as_bytes();
        request.extend_from_slice(&u32::try_from(arg.len()).ok()?.to_le_bytes());
        request.extend_from_slice(arg);
    }
    Some(request)
}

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

fn start(exe: &Path) -> Option<Server> {
    let mut command = Command::new(exe);
    command
        .arg("ai-serve")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    lumit_tether::prepare(&mut command);
    let mut child = command.spawn().ok()?;
    let (Some(cap), Some(input), Some(output)) = (
        lumit_tether::Job::bind(&child, Some(MEMORY_CAP)),
        child.stdin.take(),
        child.stdout.take(),
    ) else {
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
        file: OsString::new(),
    })
}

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

fn watch_idle() {
    static WATCHING: Once = Once::new();
    WATCHING.call_once(|| {
        let _ = std::thread::Builder::new()
            .name("ai-helper-idle".to_owned())
            .spawn(|| loop {
                std::thread::sleep(Duration::from_secs(1));
                for slot in &SERVERS {
                    let mut slot = match slot.try_lock() {
                        Ok(slot) => slot,
                        Err(TryLockError::Poisoned(slot)) => slot.into_inner(),
                        Err(TryLockError::WouldBlock) => continue,
                    };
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

type Answer = (Vec<u8>, Option<Vec<u8>>);

fn listing(value: &impl serde::Serialize) -> Result<Answer, MediaError> {
    let mut answer = Vec::new();
    list(&mut answer, value)?;
    Ok((answer, None))
}

pub(super) fn serve_kept(input: &mut dyn Read, out: &mut dyn Write) -> Result<(), MediaError> {
    let mut held = None;
    while let Some(args) = requested(input) {
        let text = |at: usize| args.get(at).map(String::as_str);
        let number = |at: usize| text(at).and_then(|digits| digits.parse::<u32>().ok());
        let answer = match (text(0), text(1)) {
            (Some("ai-read"), Some(path)) => read_layer_held(
                &mut held,
                Path::new(path),
                (number(4).unwrap_or(0), number(2), part(text(5))?),
                number(3),
                text(6).and_then(sides),
            )
            .map(|frame| {
                let mut answer = Vec::with_capacity(8);
                answer.extend_from_slice(&frame.width.to_le_bytes());
                answer.extend_from_slice(&frame.height.to_le_bytes());
                (answer, Some(frame.rgba))
            }),
            (Some("ai-box"), Some(path)) => match (number(2), part(text(3))?) {
                (Some(index), Some(run)) => {
                    let at = (number(4).unwrap_or(0), index, run);
                    piece_box_held(&mut held, Path::new(path), at).map(|sides| {
                        let head = sides.iter().flat_map(|side| side.to_le_bytes());
                        (head.collect(), None)
                    })
                }
                _ => Err(bad("the helper was not asked for anything it does")),
            },
            (Some("ai-tree"), Some(path)) if text(2) == Some("shapes") => {
                describe_shapes(&mut held, Path::new(path)).and_then(|doc| listing(&doc))
            }
            (Some("ai-paths"), Some(path)) => match (number(2), part(text(4))?) {
                (Some(index), Some(OBJECTS)) => {
                    let artboard = number(3).unwrap_or(0);
                    objects_held(&mut held, Path::new(path), artboard, index)
                        .and_then(|paths| listing(&paths))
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

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::{request, said_back, serve_kept};
    use crate::ai::helper::{read_box, read_document, read_frame, read_list};
    use crate::ai::tests::with_sublayers;
    use crate::ai::{
        open_sublayers_here, piece, piece_box_here, read_layer_here, read_paths_here, OBJECTS,
    };
    use std::ffi::OsStr;
    use std::io::Cursor;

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
                OsStr::new("g1"),
            ],
            [
                OsStr::new("ai-read"),
                at,
                OsStr::new("1"),
                OsStr::new("-"),
                OsStr::new("0"),
                OsStr::new("g3"),
            ],
            [
                OsStr::new("ai-read"),
                at,
                OsStr::new("1"),
                OsStr::new("-"),
                OsStr::new("0"),
                OsStr::new("g2"),
            ],
        ] {
            input.extend(request(&args).unwrap());
        }
        input.extend(
            request(&[OsStr::new("ai-box"), at, OsStr::new("1"), OsStr::new("g2")]).unwrap(),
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
        let [x, y, w, h] = piece_box_here(&path, 0, 1, piece(2)).unwrap();
        for given in [format!("{x},{y},{w},{h}"), "0,0,99,99".to_owned()] {
            input.extend(
                request(&[
                    OsStr::new("ai-read"),
                    at,
                    OsStr::new("1"),
                    OsStr::new("-"),
                    OsStr::new("0"),
                    OsStr::new("g2"),
                    OsStr::new(&given),
                ])
                .unwrap(),
            );
        }
        input.extend(request(&[OsStr::new("ai-tree"), at, OsStr::new("shapes")]).unwrap());
        let objects = OBJECTS.to_string();
        for layer in ["1", "0", "1"] {
            input.extend(
                request(&[
                    OsStr::new("ai-paths"),
                    at,
                    OsStr::new(layer),
                    OsStr::new("0"),
                    OsStr::new(&objects),
                ])
                .unwrap(),
            );
        }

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
        let listed = said_back(&mut answers, read_document).unwrap().unwrap();
        let mut own = open_sublayers_here(&path, true).unwrap();
        for layer in &mut own.artboards[0].layers {
            layer.pieces.clear();
        }
        assert_eq!(listed, own, "the same layers with no pieces");
        for layer in [1, 0, 1] {
            let paths = said_back(&mut answers, read_list).unwrap().unwrap();
            let own = read_paths_here(&path, 0, Some(layer), Some(OBJECTS)).unwrap();
            assert_eq!(paths, own);
            let owners: Vec<Option<u32>> = paths.iter().map(|p| p.owner).collect();
            if layer == 1 {
                assert_eq!(owners, [None, Some(0), Some(1)]);
            } else {
                assert_eq!(owners, [None]);
            }
        }
        assert!(
            said_back(&mut answers, read_frame).is_none(),
            "nothing more"
        );
    }
}
