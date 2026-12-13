use std::cell::Cell;
use std::collections::VecDeque;
use std::io::Write;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{
    mpsc::{sync_channel, SyncSender},
    LazyLock, Mutex,
};
use std::time::Instant;
use uuid::Uuid;

struct Event {
    at: u64,
    request: u64,
    name: &'static str,
    data: [u64; 3],
}

type FrameKey = (Uuid, u32, u64);

struct Trace {
    start: Instant,
    requests: Mutex<VecDeque<(FrameKey, u64)>>,
    writer: SyncSender<Event>,
    next: AtomicU64,
    missed: AtomicU64,
}

static TRACE: LazyLock<Option<Trace>> = LazyLock::new(|| {
    if cfg!(target_arch = "wasm32") {
        return None;
    }
    let path = std::env::var_os("LUMIT_FRAME_TRACE").filter(|p| !p.is_empty())?;
    let mut output = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .ok()?;
    let (writer, events) = sync_channel::<Event>(4096);
    std::thread::Builder::new()
        .name("frame trace".into())
        .spawn(move || {
            let mut line = String::with_capacity(96);
            while let Ok(event) = events.recv() {
                use std::fmt::Write as _;
                let [a, b, c] = event.data;
                line.clear();
                let _ = writeln!(
                    line,
                    "{}\t{}\t{}\t{a}\t{b}\t{c}",
                    event.at, event.request, event.name
                );
                if output.write_all(line.as_bytes()).is_err() {
                    break;
                }
            }
        })
        .ok()?;
    Some(Trace {
        start: Instant::now(),
        writer,
        next: AtomicU64::new(1),
        requests: Default::default(),
        missed: AtomicU64::new(0),
    })
});

thread_local! {
    static ACTIVE: Cell<u64>=const {Cell::new(0)};
}

impl Trace {
    fn number(&self) -> u64 {
        self.next.fetch_add(1, Ordering::Relaxed)
    }

    fn write(&self, request: u64, name: &'static str, data: [u64; 3]) {
        let at = self.start.elapsed().as_micros() as u64;
        let missed = self.missed.swap(0, Ordering::Relaxed);
        if missed != 0
            && self
                .writer
                .try_send(Event {
                    at,
                    request,
                    name: "lost",
                    data: [missed, 0, 0],
                })
                .is_err()
        {
            self.missed.fetch_add(missed, Ordering::Relaxed);
        }
        if self
            .writer
            .try_send(Event {
                at,
                request,
                name,
                data,
            })
            .is_err()
        {
            self.missed.fetch_add(1, Ordering::Relaxed);
        }
    }
}

pub fn queued(comp: Uuid, view: u32, frame: u64) {
    let Some(trace) = &*TRACE else { return };
    let id = trace.number();
    trace.write(id, "request", [frame, u64::from(view), 0]);
    if let Ok(mut requests) = trace.requests.lock() {
        if requests.len() == 256 {
            requests.pop_front();
        }
        requests.push_back(((comp, view, frame), id));
    }
}

pub struct Scope(Option<u64>);

impl Drop for Scope {
    fn drop(&mut self) {
        if let Some(previous) = self.0 {
            mark("worker_end", 0, 0, 0);
            ACTIVE.set(previous);
        }
    }
}

pub fn play_start(view: u32, from: u64, speed: u64) -> u64 {
    let Some(trace) = &*TRACE else { return 0 };
    let id = trace.number();
    trace.write(id, "play_start", [from, u64::from(view), speed]);
    id
}

pub fn begin(comp: Uuid, view: u32, frame: u64, session: Option<u64>) -> Scope {
    let Some(trace) = &*TRACE else {
        return Scope(None);
    };
    let same = session
        .is_none()
        .then(|| {
            let mut requests = trace.requests.lock().ok()?;
            let key = (comp, view, frame);
            let at = requests.iter().rposition(|(input, _)| *input == key)?;
            let (_, id) = requests.remove(at)?;
            requests.retain(|(k, n)| k.0 != comp || k.1 != view || *n > id);
            Some(id)
        })
        .flatten();
    let id = same.unwrap_or_else(|| trace.number());
    let previous = ACTIVE.replace(id);
    trace.write(
        id,
        if session.is_some() { "play" } else { "scrub" },
        [frame, u64::from(view), session.unwrap_or_default()],
    );
    Scope(Some(previous))
}

pub fn mark(name: &'static str, a: u64, b: u64, c: u64) {
    if let Some(trace) = &*TRACE {
        trace.write(ACTIVE.get(), name, [a, b, c]);
    }
}

pub fn enabled() -> bool {
    TRACE.is_some()
}

pub(crate) struct Transfer(Option<Instant>);

impl Transfer {
    pub(crate) fn start() -> Self {
        Self(enabled().then(Instant::now))
    }

    pub(crate) fn record(self, reason: &'static str, bytes: u64, frame: u64) {
        if let Some(start) = self.0 {
            mark(reason, bytes, start.elapsed().as_micros() as u64, frame);
        }
    }

    pub(crate) fn image(self, reason: &'static str, texture: &wgpu::Texture) {
        if self.0.is_some() {
            let bpp = texture.format().block_copy_size(None).unwrap_or_default();
            self.record(
                reason,
                u64::from(texture.width()) * u64::from(texture.height()) * u64::from(bpp),
                0,
            );
        }
    }
}
