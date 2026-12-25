use super::{captions, frame, sink, write, ExportFormat, ExportSpec};
use crate::headless::HeadlessRenderer;
use lumit_core::model::Document;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use uuid::Uuid;

pub struct Picture {
    pub frame: u64,
    pub size: (u32, u32),
    pub rgba: Vec<u8>,
}

use std::sync::Condvar;
use std::time::{Duration, Instant};

struct Monitor {
    comp: Option<Uuid>,
    finished: bool,
    latest: Option<Picture>,
    watched: Option<Instant>,
}

static READY: Condvar = Condvar::new();
static MONITOR: Mutex<Monitor> = Mutex::new(Monitor {
    comp: None,
    finished: false,
    latest: None,
    watched: None,
});

pub fn request() -> (Option<Uuid>, Option<Picture>) {
    let mut state = MONITOR.lock().unwrap_or_else(|e| e.into_inner());
    state.watched = Some(Instant::now());
    if state.finished && state.latest.is_none() {
        state.comp = None;
    }
    let comp = state.comp;
    if comp.is_none() {
        return (None, None);
    }
    let (mut state, _) = READY
        .wait_timeout_while(state, Duration::from_millis(150), |s| {
            s.latest.is_none() && s.comp == comp && !s.finished
        })
        .unwrap_or_else(|e| e.into_inner());
    if state.finished && state.latest.is_none() {
        state.comp = None;
    }
    (state.comp, state.latest.take())
}

pub(super) struct Session;

impl Session {
    pub(super) fn start(comp: Uuid) -> Self {
        super::still::clear();
        let mut state = MONITOR.lock().unwrap_or_else(|e| e.into_inner());
        state.latest = None;
        state.comp = Some(comp);
        state.finished = false;
        READY.notify_all();
        Self
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let mut state = MONITOR.lock().unwrap_or_else(|e| e.into_inner());
        state.finished = true;
        READY.notify_all();
    }
}

pub(crate) fn wanted() -> bool {
    if super::still::wanted() {
        return true;
    }
    let state = MONITOR.lock().unwrap_or_else(|e| e.into_inner());
    state
        .watched
        .is_some_and(|at| at.elapsed() < Duration::from_millis(500))
}

pub(crate) fn publish(image: Picture) {
    super::still::offer(&image.rgba, image.size);
    let mut state = MONITOR.lock().unwrap_or_else(|e| e.into_inner());
    state.latest = Some(image);
    READY.notify_one();
}

pub(crate) fn size(w: u32, h: u32) -> (u32, u32) {
    let edge = w.max(h).max(960);
    (
        (w.saturating_mul(960) / edge).max(1),
        (h.saturating_mul(960) / edge).max(1),
    )
}

pub(super) fn packed(
    frame: usize,
    (w, h): (u32, u32),
    bytes: &[u8],
    depth: lumit_media::encode::BitDepth,
) {
    if w == 0 || h == 0 || !wanted() {
        return;
    }
    use lumit_media::encode::BitDepth;
    let float = matches!(depth, BitDepth::Half | BitDepth::Float);
    let stride = if float {
        16
    } else {
        4 * depth.bytes_per_channel()
    };
    let (width, height) = size(w, h);
    let mut rgba = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        let row = (y as usize * h as usize / height as usize) * w as usize;
        for x in 0..width {
            let at = (row + x as usize * w as usize / width as usize) * stride;
            let Some(p) = bytes.get(at..at + stride) else {
                return;
            };
            for channel in p.chunks_exact(stride / 4) {
                if let [a, b, c, d] = channel {
                    let linear = f32::from_le_bytes([*a, *b, *c, *d]).clamp(0.0, 1.0);
                    let code = if rgba.len() % 4 == 3 {
                        linear
                    } else if linear <= 0.0031308 {
                        linear * 12.92
                    } else {
                        1.055 * linear.powf(1.0 / 2.4) - 0.055
                    };
                    rgba.push((code * 255.0).round() as u8);
                } else {
                    rgba.push(channel[channel.len() - 1]);
                }
            }
        }
    }
    publish(Picture {
        frame: frame as u64,
        size: (width, height),
        rgba,
    });
}

pub fn sample(
    renderer: &mut HeadlessRenderer,
    doc: &Arc<Document>,
    id: Uuid,
    spec: &ExportSpec,
    path: &std::path::Path,
    cancel: &AtomicBool,
) -> Result<Vec<u64>, String> {
    if !matches!(spec.format, ExportFormat::Video(_)) || !spec.also.is_empty() {
        return Err("unsupported sample format".into());
    }
    let overrides = super::apply_render_overrides(doc, &spec.render_options());
    let doc = overrides.as_ref().unwrap_or(doc);
    let hidden = captions::leave_out(doc, id, spec);
    let doc = hidden.as_ref().unwrap_or(doc);
    let comp = doc.comp(id).ok_or("missing composition")?;
    let mut span = frame::Span::of(comp, spec);
    span.total =
        (((span.end - span.first - 1) as f64 * span.out_fps / span.fps).round() as usize) + 1;
    if span.total > 32 {
        return Err("sample too long".into());
    }
    renderer.sync_colour(doc);
    spec.check_with_colour(renderer.colour())?;
    let (tx, _) = std::sync::mpsc::channel();
    let subtitles = captions::Embedded::of(doc, id, spec, &|| cancel.load(Ordering::Relaxed));
    let sink = sink::open(
        spec,
        comp,
        path,
        span.out_fps,
        false,
        &subtitles,
        &tx,
        &AtomicBool::new(false),
        0,
        #[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
        Some(renderer),
    )?;
    let mut output = write::Out::new(spec.clone(), path.to_path_buf(), subtitles, sink, comp);
    renderer.set_colour_output(spec.colour_space.ocio_name().map(str::to_owned));
    let result = write::frames(
        renderer,
        &|| write::renderer(doc, spec),
        doc,
        id,
        &span,
        std::slice::from_mut(&mut output),
        None,
        &tx,
        cancel,
        false,
        #[cfg(not(target_arch = "wasm32"))]
        None,
    );
    renderer.set_colour_output(None);
    result.map(|()| (0..span.total).map(|n| span.source(n) as u64).collect())
}
