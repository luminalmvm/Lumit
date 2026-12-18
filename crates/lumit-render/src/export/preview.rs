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

static REQUESTED: AtomicBool = AtomicBool::new(false);
static LATEST: Mutex<Option<Picture>> = Mutex::new(None);

pub fn request() -> Option<Picture> {
    let image = LATEST.lock().ok()?.take();
    REQUESTED.store(true, Ordering::Release);
    image
}

pub fn reset() {
    REQUESTED.store(false, Ordering::Release);
    if let Ok(mut image) = LATEST.lock() {
        *image = None;
    }
}

pub(crate) fn wanted() -> bool {
    REQUESTED.swap(false, Ordering::AcqRel)
}

pub(crate) fn publish(image: Picture) {
    if let Ok(mut latest) = LATEST.try_lock() {
        *latest = Some(image);
    }
}

pub(crate) fn size(w: u32, h: u32) -> (u32, u32) {
    let edge = w.max(h).max(640);
    (
        (w.saturating_mul(640) / edge).max(1),
        (h.saturating_mul(640) / edge).max(1),
    )
}

pub(super) fn packed(frame: usize, (w, h): (u32, u32), bytes: &[u8], stride: usize) {
    if w == 0 || h == 0 || !wanted() {
        return;
    }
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
                rgba.push(channel[channel.len() - 1]);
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
) -> Result<usize, String> {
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
    );
    renderer.set_colour_output(None);
    result.map(|()| span.total)
}
