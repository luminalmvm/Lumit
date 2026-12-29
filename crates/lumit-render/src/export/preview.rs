use super::{captions, frame, sink, write, ExportFormat, ExportSpec};
use crate::headless::HeadlessRenderer;
#[cfg(not(target_arch = "wasm32"))]
use glam::{Mat3, Vec3};
use lumit_core::model::Document;
#[cfg(not(target_arch = "wasm32"))]
use lumit_gpu::yuv_pack::{plane_rows, YuvWeights};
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
    use lumit_media::encode::BitDepth;
    let float = matches!(depth, BitDepth::Half | BitDepth::Float);
    let stride = if float {
        16
    } else {
        4 * depth.bytes_per_channel()
    };
    let light = |n: f32| (n * 255.0).round() as u8;
    offer(frame, (w, h), |x, y| {
        let at = (y * w as usize + x) * stride;
        let p = bytes.get(at..at + stride)?;
        let mut rgba = [0u8; 4];
        for (n, (channel, out)) in p.chunks_exact(stride / 4).zip(&mut rgba).enumerate() {
            *out = if let [a, b, c, d] = channel {
                let linear = f32::from_le_bytes([*a, *b, *c, *d]).clamp(0.0, 1.0);
                light(if n == 3 {
                    linear
                } else if linear <= 0.0031308 {
                    linear * 12.92
                } else {
                    1.055 * linear.powf(1.0 / 2.4) - 0.055
                })
            } else {
                *channel.last()?
            };
        }
        Some(rgba)
    });
}

#[cfg(not(target_arch = "wasm32"))]
pub(super) fn planes(frame: usize, size: (u32, u32), bytes: &[u8], weights: &YuvWeights) {
    offer(frame, size, unpacked(size, bytes, weights));
}

#[cfg(not(target_arch = "wasm32"))]
fn unpacked<'a>(
    (w, h): (u32, u32),
    bytes: &'a [u8],
    weights: &YuvWeights,
) -> impl Fn(usize, usize) -> Option<[u8; 4]> + 'a {
    let row = |of: [i32; 3]| Vec3::from(of.map(|n| n as f32 / 32768.0));
    let back = Mat3::from_cols(row(weights.luma), row(weights.blue), row(weights.red))
        .transpose()
        .inverse();
    let (wide, half) = plane_rows(w);
    let blue = wide * h as usize;
    let red = blue + half * (h as usize / 2);
    move |x, y| {
        let small = y / 2 * half + x / 2;
        let from = |at: usize| bytes.get(at).map(|n| f32::from(*n));
        let yuv = Vec3::new(
            from(y * wide + x)? - 16.0,
            from(blue + small)? - 128.0,
            from(red + small)? - 128.0,
        );
        let [r, g, b] = (back * yuv)
            .to_array()
            .map(|n| n.round().clamp(0.0, 255.0) as u8);
        Some([r, g, b, 255])
    }
}

fn offer(frame: usize, (w, h): (u32, u32), pixel: impl Fn(usize, usize) -> Option<[u8; 4]>) {
    if w == 0 || h == 0 || !wanted() {
        return;
    }
    let (width, height) = size(w, h);
    let mut rgba = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        let row = y as usize * h as usize / height as usize;
        for x in 0..width {
            let Some(p) = pixel(x as usize * w as usize / width as usize, row) else {
                return;
            };
            rgba.extend(p);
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
    let (tx, _) = std::sync::mpsc::channel();
    let shape = |mut span: frame::Span| {
        let last = (span.end - span.first - 1) as f64;
        span.total = ((last * span.out_fps / span.fps).round() as usize) + 1;
        (span.total <= 32)
            .then_some(span)
            .ok_or_else(|| "sample too long".to_owned())
    };
    let outs = [(path.to_path_buf(), spec.clone())];
    let span = draw(renderer, doc, id, &outs, shape, &tx, cancel)?;
    Ok((0..span.total).map(|n| span.source(n) as u64).collect())
}

pub(super) fn draw(
    renderer: &mut HeadlessRenderer,
    doc: &Arc<Document>,
    id: Uuid,
    files: &[(std::path::PathBuf, ExportSpec)],
    shape: impl FnOnce(frame::Span) -> Result<frame::Span, String>,
    tx: &std::sync::mpsc::Sender<super::ExportEvent>,
    cancel: &AtomicBool,
) -> Result<frame::Span, String> {
    let Some((_, spec)) = files.first() else {
        return Err("no file to sample".into());
    };
    let overrides = super::apply_render_overrides(doc, &spec.render_options());
    let doc = overrides.as_ref().unwrap_or(doc);
    let hidden = captions::leave_out(doc, id, spec);
    let doc = hidden.as_ref().unwrap_or(doc);
    let paced = super::rate::drawn(doc, id, spec);
    let doc = paced.as_ref().unwrap_or(doc);
    let comp = doc.comp(id).ok_or("missing composition")?;
    let span = shape(frame::Span::of(comp, spec))?;
    renderer.sync_colour(doc);
    spec.check_with_colour(renderer.colour())?;
    let mut outs = Vec::with_capacity(files.len());
    for (path, spec) in files {
        let subtitles = captions::Embedded::of(doc, id, spec, &|| cancel.load(Ordering::Relaxed));
        let sink = sink::open(
            spec,
            comp,
            path,
            span.out_fps,
            false,
            &subtitles,
            None,
            tx,
            &AtomicBool::new(false),
            0,
            #[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
            (files.len() == 1).then_some(&*renderer),
        )?;
        outs.push(write::Out::new(
            spec.clone(),
            path.clone(),
            subtitles,
            sink,
            comp,
        ));
    }
    renderer.set_colour_output(spec.colour_space.ocio_name().map(str::to_owned));
    let result = write::frames(
        renderer,
        &|| write::renderer(doc, spec),
        doc,
        id,
        &span,
        &mut outs,
        None,
        tx,
        cancel,
        false,
        #[cfg(not(target_arch = "wasm32"))]
        None,
    );
    renderer.set_colour_output(None);
    renderer.keep_time(None);
    result.map(|()| span)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_made_from_planes_has_the_colours_the_file_was_given() {
        let weights = YuvWeights {
            luma: [5983, 20127, 2032],
            blue: [-3298, -11094, 14392],
            red: [14392, -13073, -1320],
        };
        let (w, h) = (642u32, 362u32);
        let (wide, half) = plane_rows(w);
        let sides = [[200, 40, 90], [12, 180, 250]];
        let part = |row: [i32; 3], rgb: [i32; 3], zero: i32| {
            let sum: i32 = row.iter().zip(rgb).map(|(a, b)| a * b).sum();
            (((sum + 16384) >> 15) + zero) as u8
        };
        let plane = |row, zero, (across, down, middle): (usize, u32, usize)| -> Vec<u8> {
            (0..down)
                .flat_map(|_| (0..across).map(|x| part(row, sides[usize::from(x >= middle)], zero)))
                .collect()
        };
        let mut frame = plane(weights.luma, 16, (wide, h, 321));
        frame.extend(plane(weights.blue, 128, (half, h / 2, 160)));
        frame.extend(plane(weights.red, 128, (half, h / 2, 160)));
        let pixel = unpacked((w, h), &frame, &weights);
        for (at, rgb) in [((0, 0), sides[0]), ((641, 361), sides[1])] {
            let got = pixel(at.0, at.1).unwrap();
            for (n, wanted) in rgb.into_iter().enumerate() {
                assert!((i32::from(got[n]) - wanted).abs() <= 2, "{at:?}: {got:?}");
            }
        }
        assert!(unpacked((w, h), &frame[..100], &weights)(0, 0).is_none());
    }
}
