use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::Arc;

use lumit_core::fx::points::stepped;
use lumit_core::model::{Composition, Document};
use lumit_gpu::device::Fault;
use lumit_gpu::yuv_pack::YuvWeights;
use lumit_media::encode::BitDepth;
use uuid::Uuid;

use super::{captions, frame, held, Channels, ExportEvent, ExportSpec};
use crate::headless::Present;
use crate::mix::mixdown::audio_samples_through;
use crate::profile::viewer::Transfer;

pub(super) struct Out {
    pub(super) spec: ExportSpec,
    pub(super) path: PathBuf,
    pub(super) subtitles: captions::Embedded,
    pub(super) sink: Sink,
    pub(super) limit: Option<u64>,
    cut: Option<usize>,
    pack: frame::Pack,
}

impl Out {
    pub(super) fn new(
        spec: ExportSpec,
        path: PathBuf,
        subtitles: captions::Embedded,
        sink: Sink,
        comp: &Composition,
    ) -> Self {
        let pack = frame::Pack::new(&spec, comp, sink.size());
        Self {
            spec,
            path,
            subtitles,
            sink,
            limit: None,
            cut: None,
            pack,
        }
    }

    fn share(&self, total: usize) -> f64 {
        let Some(limit) = self.limit else {
            return 0.0;
        };
        let size = std::fs::metadata(&self.path).map_or(0, |m| m.len());
        let share = size as f64 / limit.max(1) as f64;
        self.cut
            .map_or(share, |n| share * total as f64 / n.max(1) as f64)
    }
}

struct Room<'a> {
    path: &'a std::path::Path,
    limit: Option<u64>,
    cut: &'a mut Option<usize>,
}

impl Room<'_> {
    fn full(&mut self, written: usize) -> bool {
        if self.cut.is_none() && written.is_multiple_of(16) {
            let over = |limit| std::fs::metadata(self.path).is_ok_and(|m| m.len() > limit);
            *self.cut = self.limit.is_some_and(over).then_some(written);
        }
        self.cut.is_some()
    }
}

/// The renderer an export draws with, set up to write files.
pub(super) fn renderer(
    doc: &Arc<Document>,
    spec: &ExportSpec,
) -> Result<crate::headless::HeadlessRenderer, String> {
    // The export renders through the SAME walk the Viewer does — the headless
    // preview at full decode quality (preview == export by
    // construction, gated by the bit-identity matrix in `headless::tests`).
    // Its own renderer on its own device, so an export never contends with the
    // Viewer's GPU work.
    let mut renderer =
        crate::headless::HeadlessRenderer::new().map_err(|e| format!("export renderer: {e}"))?;
    if let Some((vram, ram)) = lumit_budget::process::process_budgets() {
        renderer.set_memory_budgets(vram, ram);
        renderer.ledger().join_process();
    }
    // A layer whose model engine will not paint stops the run here rather than
    // being drawn with the built-in engine and written to the file under the
    // model's name. The pre-flight turns away everything the document alone can
    // show; this is the rest of it (docs/08 §3.1, docs/impl/addons.md §6.3).
    renderer.refuse_substitution();
    renderer.hand_over_prefetched();
    let card = renderer.governor().vram.budget;
    renderer.set_effect_cache_budget(usize::try_from(card / 16).unwrap_or(usize::MAX));
    renderer.file_repeated_effect_outputs(true);
    // The project's colour config, before anything is written: the refusal has
    // to happen with the config in hand, and it has to happen before a file
    // exists rather than halfway through one.
    renderer.sync_colour(doc);
    spec.check_with_colour(renderer.colour())?;
    // A config's space is delivered by binding its baked table to the SAME
    // display blit the Viewer presents through (docs/impl/ocio.md §5.2). Not a
    // second transform at the pack stage: that would be a second implementation
    // of one transform in the delivery path, which is the exact structure the
    // preview-equals-export promise forbids.
    renderer.set_colour_output(spec.colour_space.ocio_name().map(str::to_owned));
    renderer.set_transparent_background(spec.channels == Channels::RgbAlpha);
    renderer.ledger().mark_export();
    Ok(renderer)
}

struct WaitsForPlugins(bool);

impl WaitsForPlugins {
    fn start() -> Self {
        Self(stepped::wait_for_plugins(true))
    }
}

impl Drop for WaitsForPlugins {
    fn drop(&mut self) {
        stepped::wait_for_plugins(self.0);
    }
}

/// Render every frame of `span` once and write it to every file in `outs`,
/// with the sound and captions that go beside it. The files share the first
/// one's depth, rate and quality.
#[allow(clippy::too_many_arguments)]
pub(super) fn frames(
    renderer: &mut crate::headless::HeadlessRenderer,
    open: &dyn Fn() -> Result<crate::headless::HeadlessRenderer, String>,
    doc: &Arc<Document>,
    comp_id: Uuid,
    span: &frame::Span,
    outs: &mut [Out],
    mut audio_mix: Option<frame::Sound>,
    tx: &Sender<ExportEvent>,
    cancel: &AtomicBool,
    monitor: bool,
    #[cfg(not(target_arch = "wasm32"))] mut pass: Option<&mut super::resume::Pass<'_>>,
) -> Result<Vec<f64>, String> {
    let _session = monitor.then(|| super::preview::Session::start(comp_id));
    let _waits = monitor.then(WaitsForPlugins::start);
    for out in outs.iter_mut() {
        out.pack.drawn_by(renderer);
    }
    let Some(first) = outs.first() else {
        return Ok(Vec::new());
    };
    let (out_fps, total) = (span.out_fps, span.total);
    renderer.keep_time(span.clock);
    let (depth, quality) = (first.spec.depth, first.spec.render.quality);
    let size = first.sink.size();
    let rate = first.spec.audio_rate;
    #[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
    let encoder_pool = match outs {
        [one] => match &one.sink {
            Sink::Video { encoder, .. } => encoder.export_pool(),
            _ => None,
        },
        _ => None,
    };
    #[cfg(target_arch = "wasm32")]
    let skip = 0;
    #[cfg(not(target_arch = "wasm32"))]
    let skip = pass.as_ref().map_or(0, |p| p.skip);
    #[cfg(not(target_arch = "wasm32"))]
    let mut prefixes = match pass.as_deref_mut() {
        Some(p) => p.attach(outs)?,
        None => Vec::new(),
    };
    #[cfg(not(target_arch = "wasm32"))]
    let mixing = audio_mix.is_some();
    #[cfg(not(target_arch = "wasm32"))]
    if let Some(p) = pass.as_ref() {
        p.phase(
            if skip > 0 {
                super::resume::Phase::Reusing
            } else {
                super::resume::Phase::Exporting
            },
            mixing,
        );
    }
    #[cfg(not(target_arch = "wasm32"))]
    let weights = match outs {
        [Out {
            sink: Sink::Video { encoder, .. },
            pack,
            ..
        }] if depth == BitDepth::Eight && pack.leaves_alone() => encoder
            .plane_weights()
            .map(|[luma, blue, red]| YuvWeights { luma, blue, red }),
        _ => None,
    };
    #[cfg(target_arch = "wasm32")]
    let weights: Option<YuvWeights> = None;
    let (packs, writers): (Vec<_>, Vec<_>) = outs
        .iter_mut()
        .map(|out| {
            let sound = frame::carries_sound(&out.spec);
            let room = Room {
                path: &out.path,
                limit: out.limit,
                cut: &mut out.cut,
            };
            (&out.pack, (&mut out.sink, &mut out.subtitles, sound, room))
        })
        .unzip();

    #[cfg(not(target_arch = "wasm32"))]
    let reused = std::sync::Mutex::new(None);
    let mut looks: Vec<(bool, BitDepth)> = Vec::new();
    for pack in &packs {
        if !looks.contains(&pack.look()) {
            looks.push(pack.look());
        }
    }
    looks.sort_by_key(|(_, depth)| *depth == BitDepth::Eight);
    let eight = looks.iter().all(|(_, depth)| *depth == BitDepth::Eight);
    // The files are written on a thread of their own, so one frame is encoded
    // while the next is rendered. Only one finished frame waits between the
    // two, so this holds a frame or two more than a loop that took turns.
    let (rendered, written) = std::thread::scope(|s| {
        let (frames, queued) = std::sync::mpsc::sync_channel::<Vec<Picture>>(1);
        let mut writers = writers;
        #[cfg(not(target_arch = "wasm32"))]
        let copied = &reused;
        let writer = std::thread::Builder::new()
            .name("lumit-export-writer".into())
            .spawn_scoped(s, move || -> Result<usize, String> {
                let mut count = 0;
                for (frame_n, packed) in queued.iter().enumerate() {
                    #[cfg(not(target_arch = "wasm32"))]
                    if skip > 0 && frame_n == skip {
                        prefixes.clear();
                        drop(copied.lock().unwrap_or_else(|p| p.into_inner()).take());
                    }
                    match packed.first() {
                        Some(Picture::Bytes(bytes)) if monitor => {
                            super::preview::packed(span.source(frame_n), size, bytes, depth);
                        }
                        #[cfg(not(target_arch = "wasm32"))]
                        Some(Picture::Planes(bytes)) if monitor => {
                            if let Some(weights) = &weights {
                                super::preview::planes(span.source(frame_n), size, bytes, weights);
                            }
                        }
                        _ => {}
                    }
                    #[cfg_attr(target_arch = "wasm32", allow(unused_variables))]
                    for (n, ((sink, subtitles, _, room), rgba)) in
                        writers.iter_mut().zip(packed).enumerate()
                    {
                        if room.full(frame_n) {
                            continue;
                        }
                        match rgba {
                            #[cfg(not(target_arch = "wasm32"))]
                            Picture::Reuse => {
                                if let Sink::Video { encoder, .. } = &mut **sink {
                                    prefixes
                                        .get_mut(n)
                                        .and_then(Option::as_mut)
                                        .ok_or("missing video checkpoint")?
                                        .copy_one(encoder)
                                        .map_err(|e| e.to_string())?;
                                }
                            }
                            #[cfg(not(target_arch = "wasm32"))]
                            Picture::Planes(bytes) => match &mut **sink {
                                Sink::Video { encoder, size } => encoder
                                    .write_planes(&bytes, lumit_gpu::yuv_pack::plane_rows(size.0))
                                    .map_err(|e| e.to_string())?,
                                _ => return Err("export: unexpected plane data".into()),
                            },
                            Picture::Bytes(bytes) => sink.write_rgba(&bytes)?,
                            #[cfg(all(
                                feature = "desktop-vulkan",
                                any(windows, target_os = "linux")
                            ))]
                            Picture::Vulkan(image, preview) => match &mut **sink {
                                Sink::Video { encoder, .. } => {
                                    encoder.write_vulkan(image).map_err(|e| e.to_string())?;
                                    if let Some(picture) = preview {
                                        super::preview::publish(picture);
                                    }
                                }
                                _ => return Err("Vulkan picture on a non-video output".into()),
                            },
                        }
                        subtitles.feed(sink, (frame_n + 1) as f64 / out_fps)?;
                    }
                    if writers.iter().all(|(_, _, _, room)| room.cut.is_some()) {
                        break;
                    }
                    if let Some(mix) = &mut audio_mix {
                        let through = if frame_n + 1 == total {
                            usize::MAX
                        } else {
                            audio_samples_through(frame_n + 1, out_fps, rate)
                        };
                        mix.through(through, cancel, |block, _| {
                            for (sink, _, sound, room) in &mut writers {
                                let sounds = *sound && room.cut.is_none();
                                if let (true, Sink::Video { encoder, .. }) = (sounds, &mut **sink) {
                                    encoder.write_audio(block).map_err(|e| e.to_string())?;
                                }
                            }
                            Ok(())
                        })?;
                    }
                    count = frame_n + 1;
                    if count > skip {
                        let _ = tx.send(ExportEvent::Progress {
                            frame: count,
                            total,
                        });
                    }
                }
                Ok(count)
            })
            .map_err(|e| format!("export writer: {e}"))?;
        // Crop in composition pixels first, then letterbox into each file's
        // frame when the size was changed, then pack to what each file carries.
        // The two arms differ only in how wide a channel is: a sixteen-bit
        // export reads the composite back at sixteen bits and stays there, so
        // the extra width is the pipeline's own rather than a stretched byte.
        let draw = |renderer: &mut crate::headless::HeadlessRenderer,
                    src: usize,
                    depth: BitDepth|
         -> Result<Rendered, String> {
            Ok(match depth {
                // Only started here: the bytes are collected by `finish`
                // below once the next frame is on its way.
                BitDepth::Eight => {
                    #[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
                    if let Some(pool) = &encoder_pool {
                        let transfer = Transfer::start();
                        return Ok(
                            match renderer.render_for_encoder(
                                doc, comp_id, src as u64, quality, pool, monitor,
                            )? {
                                Ok((image, preview)) => {
                                    let (width, height) = image.size();
                                    transfer.record(
                                        "export_gpu",
                                        width as u64 * height as u64 * 4,
                                        src as u64,
                                    );
                                    match preview {
                                        Some(read) => Rendered::Monitored(image, read),
                                        None => Rendered::Bytes(vec![Picture::Vulkan(image, None)]),
                                    }
                                }
                                Err(readback) => {
                                    Rendered::Coming(readback, "export_recovery", false)
                                }
                            },
                        );
                    }
                    let (read, packed) = renderer.start_preview_as(
                        doc,
                        comp_id,
                        src as u64,
                        quality,
                        weights.as_ref(),
                    )?;
                    Rendered::Coming(
                        read,
                        if packed { "export_yuv" } else { "export_u8" },
                        packed,
                    )
                }
                BitDepth::Sixteen => renderer
                    .start_preview_wide(doc, comp_id, src as u64, quality, Present::Rgba16)
                    .map(|(pending, _, _)| Rendered::Wide(pending, depth))?,
                // The float depths read the composite back as it stands: no
                // display transform, no curve, no clamp (docs/06 §7.4a). The
                // channel and alpha choices still apply, as they are about what
                // the file carries, not about how bright it is.
                BitDepth::Half | BitDepth::Float => renderer
                    .start_preview_wide(doc, comp_id, src as u64, quality, Present::LinearF32)
                    .map(|(pending, _, _)| Rendered::Wide(pending, depth))?,
            })
        };
        let collect = |renderer: &mut crate::headless::HeadlessRenderer,
                       frame: Rendered,
                       src: usize,
                       packs: &[&frame::Pack]|
         -> Result<Vec<Picture>, String> {
            #[cfg_attr(target_arch = "wasm32", allow(unused_variables))]
            let (pending, reason, planes) =
                match frame {
                    Rendered::Bytes(packed) => return Ok(packed),
                    #[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
                    Rendered::Monitored(image, pending) => {
                        let size = pending.size();
                        let preview = renderer.finish_preview(pending).ok().map(|rgba| {
                            super::preview::Picture {
                                size,
                                rgba,
                                frame: span.shown(src) as u64,
                            }
                        });
                        return Ok(vec![Picture::Vulkan(image, preview)]);
                    }
                    Rendered::Wide(pending, depth) => {
                        let transfer = Transfer::start();
                        let (reason, bytes, packed) = if depth == BitDepth::Sixteen {
                            let px = renderer.finish_preview16(pending)?;
                            let bytes = std::mem::size_of_val(px.as_slice());
                            (
                                "export_u16",
                                bytes,
                                pack_all(packs, px, |p, px| p.frame(px)),
                            )
                        } else {
                            let px = renderer.finish_preview_linear(pending)?;
                            let bytes = std::mem::size_of_val(px.as_slice());
                            (
                                "export_float",
                                bytes,
                                pack_all(packs, px, |p, px| p.float(px)),
                            )
                        };
                        transfer.record(reason, bytes as u64, src as u64);
                        return Ok(packed);
                    }
                    Rendered::Coming(pending, reason, planes) => (pending, reason, planes),
                };
            let transfer = Transfer::start();
            let pixels = renderer.finish_preview(pending)?;
            transfer.record(reason, pixels.len() as u64, src as u64);
            #[cfg(not(target_arch = "wasm32"))]
            if planes {
                return Ok(vec![Picture::Planes(pixels)]);
            }
            Ok(pack_all(packs, pixels, |p, px| p.frame(px)))
        };
        let render = |renderer: &mut crate::headless::HeadlessRenderer,
                      src: usize|
         -> Result<Vec<Rendered>, String> {
            if looks.len() < 2 {
                return draw(renderer, src, depth).map(|drawn| vec![drawn]);
            }
            let mut drawn = Vec::with_capacity(looks.len());
            for (n, (clear, depth)) in looks.iter().enumerate() {
                renderer.set_transparent_background(*clear);
                renderer.drawn_again(n + 1 < looks.len());
                drawn.push(draw(renderer, src, *depth)?);
            }
            Ok(drawn)
        };
        let finish = |renderer: &mut crate::headless::HeadlessRenderer,
                      drawn: Vec<Rendered>,
                      src: usize|
         -> Result<Vec<Picture>, String> {
            let mut packed: Vec<_> = packs.iter().map(|_| None).collect();
            let whole = drawn.len() < looks.len();
            for (look, drawn) in looks.iter().zip(drawn) {
                let (at, mine): (Vec<_>, Vec<_>) = packs
                    .iter()
                    .copied()
                    .enumerate()
                    .filter(|(_, pack)| whole || pack.look() == *look)
                    .unzip();
                for (at, picture) in at.into_iter().zip(collect(renderer, drawn, src, &mine)?) {
                    packed[at] = Some(picture);
                }
            }
            Ok(packed.into_iter().flatten().collect())
        };
        // A frame the card could not draw comes back black or half drawn, so
        // each is watched, and one it had no room for is drawn again once the
        // card has finished with everything before it, on a new device if it
        // was lost. One that still can't be drawn fails the export: a file is
        // never written with a frame missing from it.
        let broken = std::cell::Cell::new(false);
        let drawing = std::cell::Cell::new(skip);
        let guarded = |renderer: &mut crate::headless::HeadlessRenderer,
                       src: usize|
         -> Result<Result<Vec<Rendered>, String>, String> {
            drawing.set(src);
            renderer.watch_faults();
            let over_before = renderer.frames_over_budget();
            let starved_before = renderer.frames_starved();
            let _ = crate::gpufx::ofx::take_missed();
            let drawn =
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| render(renderer, src)));
            broken.set(drawn.is_err());
            // A frame bigger than the whole budget is still drawn, but if the
            // card then had no room, that is the reason given.
            let over = (renderer.frames_over_budget() != over_before)
                .then(|| renderer.over_budget())
                .flatten();
            let starved = renderer.frames_starved() != starved_before;
            let fault = (renderer.faults())
                .or_else(|| starved.then(|| Fault::Starved("Not enough memory left".into())));
            let frame = match drawn {
                Err(panic) if fault.is_none() => std::panic::resume_unwind(panic),
                drawn => drawn.unwrap_or_else(|_| Err("it stopped partway".into())),
            };
            match fault {
                Some(Fault::Starved(why)) => Ok(Err(over.map_or(why, |o| o.to_string()))),
                Some(Fault::Refused(why)) => Err(format!(
                    "frame {} could not be drawn: {why}",
                    span.shown(src)
                )),
                None => match (frame, over) {
                    (Err(why), Some(over)) if why != crate::cancel::CANCELLED => {
                        Ok(Err(over.to_string()))
                    }
                    (frame, _) => {
                        frame.map(|f| crate::gpufx::ofx::take_missed().map_or(Ok(f), Err))
                    }
                },
            }
        };
        let reopened = std::cell::Cell::new(false);
        let off = lumit_core::fx::lfx::turned_off();
        let whole = |done: Result<Vec<Picture>, String>, src: usize| {
            if lumit_core::fx::lfx::turned_off() == off {
                return done;
            }
            Err(format!(
                "frame {} could not be drawn: an effect was switched off after losing the graphics device",
                span.shown(src)
            ))
        };
        let redo = |renderer: &mut crate::headless::HeadlessRenderer,
                    src: usize,
                    mut why: String|
         -> Result<Vec<Picture>, String> {
            for _ in 0..FRAME_TRIES {
                let _ = writeln!(
                    std::io::stderr(),
                    "export: drawing frame {} again ({why})",
                    span.shown(src)
                );
                if !renderer.device_lost() {
                    renderer.start_again();
                }
                if renderer.device_lost() || broken.take() {
                    *renderer = open()?;
                    renderer.keep_time(span.clock);
                    reopened.set(true);
                }
                why = match guarded(renderer, src)? {
                    Err(why) => why,
                    Ok(frame) => match finish(renderer, frame, src) {
                        Ok(_) | Err(_) if renderer.device_lost() => {
                            "the graphics device was lost".into()
                        }
                        done => return whole(done, src),
                    },
                };
            }
            Err(format!(
                "frame {} could not be drawn: {why}",
                span.shown(src)
            ))
        };
        // A frame read back from a device lost meanwhile is drawn again.
        let deliver = |renderer: &mut crate::headless::HeadlessRenderer,
                       (src, frame): (usize, Vec<Rendered>)|
         -> Result<Vec<Picture>, String> {
            match finish(renderer, frame, src) {
                Ok(_) | Err(_) if renderer.device_lost() => {
                    redo(renderer, src, "the graphics device was lost".into())
                }
                done => whole(done, src),
            }
        };
        let src_of = |n: usize| span.drawn(n);
        // The footage is decoded a couple of frames ahead, on the threads
        // playback reads with, so one frame decodes while another renders.
        // Only while that is safe: a few files a frame, frames small enough
        // that the ones in flight fit in half the decode cache, and footage
        // that turns up in time. Past any of those it stops for good, and
        // each frame decodes its own footage as it always did.
        const DECODE_AHEAD: usize = 2;
        const MOST_WANTS: usize = 8;
        const LONGEST_WAIT: std::time::Duration = std::time::Duration::from_secs(2);
        let mut ahead = Some(crate::prefetch::Prefetcher::default());
        if let Some(ahead) = &mut ahead {
            renderer.read_ahead_with(ahead);
        }
        let mut asked = std::collections::VecDeque::new();
        let mut asked_to = skip;
        let mut rendered = Ok(());
        let mut waiting: Option<(usize, Vec<Rendered>)> = None;
        // Once a frame has faulted, the card is let finish each frame before
        // the next is drawn. Slower, and the same pictures.
        let mut careful = false;
        'frames: for frame_n in 0..total {
            held::wait(cancel);
            if cancel.load(Ordering::Relaxed) {
                break;
            }
            #[cfg(not(target_arch = "wasm32"))]
            if pass.as_ref().is_some_and(|p| p.changing()) {
                break;
            }
            #[cfg(not(target_arch = "wasm32"))]
            if frame_n < skip {
                if let Some(p) = pass.as_ref() {
                    p.copy_stills(frame_n + 1)?;
                }
                if frames
                    .send((0..packs.len()).map(|_| Picture::Reuse).collect())
                    .is_err()
                {
                    break;
                }
                continue;
            }
            #[cfg(not(target_arch = "wasm32"))]
            if frame_n == skip && skip > 0 {
                if let Some(p) = pass.as_mut() {
                    p.phase(super::resume::Phase::Exporting, mixing);
                    *reused.lock().unwrap_or_else(|p| p.into_inner()) = p.reused();
                }
            }
            let src = src_of(frame_n);
            let mut stop = false;
            if let Some(prefetch) = ahead.as_mut() {
                // Only this frame's own at first, until its size is known.
                let reach = if frame_n == 0 { 0 } else { DECODE_AHEAD };
                while asked_to <= frame_n + reach && asked_to < total {
                    // A layer of a layered file is left to the render: the
                    // decode thread reads each one once and then skips it.
                    let wants: Vec<_> = renderer
                        .prefetch_wants(doc, comp_id, src_of(asked_to) as u64, quality)
                        .into_iter()
                        .filter(|w| !lumit_media::reads_own(&w.source))
                        .map(|w| crate::headless::PrefetchWant {
                            planes: w.planes.filter(|_| eight),
                            ..w
                        })
                        .collect();
                    if wants.len() > MOST_WANTS {
                        stop = true;
                        break;
                    }
                    asked.push_back(
                        wants
                            .iter()
                            .map(|w| (w.item, w.frame, w.target_width))
                            .collect::<Vec<_>>(),
                    );
                    prefetch.request(wants);
                    asked_to += 1;
                }
            }
            let owed: Vec<_> = if frame_n < asked_to {
                asked.pop_front().unwrap_or_default()
            } else {
                Vec::new()
            };
            if let Some(prefetch) = ahead.as_ref() {
                let since = web_time::Instant::now();
                let mut bytes = 0usize;
                let mut landed = prefetch.drain();
                loop {
                    for done in landed.drain(..) {
                        bytes = bytes.saturating_add(done.decoded.bytes());
                        renderer.preload_decoded(done);
                    }
                    if owed
                        .iter()
                        .all(|&(item, frame, width)| renderer.holds_decoded(item, frame, width))
                        || cancel.load(Ordering::Relaxed)
                    {
                        break;
                    }
                    // A decode that failed or was dropped sends nothing, so
                    // the wait is short, and a wait that runs out stops
                    // decoding ahead. The render below decodes what is missing.
                    if since.elapsed() > LONGEST_WAIT {
                        stop = true;
                        break;
                    }
                    landed.extend(prefetch.wait(std::time::Duration::from_millis(50)));
                }
                let in_flight = bytes.saturating_mul(DECODE_AHEAD + 1);
                stop |= in_flight > crate::decode::DEFAULT_DECODE_CACHE_BYTES / 2;
            }
            if stop {
                ahead = None;
            }
            // Footage a frame still to come asked for too is copied for this
            // one, not handed over, or that frame would wait for it in vain.
            for &(item, frame, width) in &owed {
                if asked
                    .iter()
                    .flatten()
                    .any(|&later| later == (item, frame, width))
                {
                    renderer.keep_decoded(item, frame, width);
                }
            }
            let frame = match guarded(&mut *renderer, src) {
                Ok(Ok(frame)) => frame,
                Ok(Err(why)) => {
                    careful = true;
                    // The frame before is read back first, from the device it
                    // was drawn on, as the redo may replace it.
                    if let Some(before) = waiting.take() {
                        match deliver(&mut *renderer, before) {
                            Ok(packed) => {
                                if frames.send(packed).is_err() {
                                    break;
                                }
                            }
                            Err(e) => {
                                rendered = Err(e);
                                break;
                            }
                        }
                    }
                    match redo(&mut *renderer, src, why) {
                        Ok(packed) => vec![Rendered::Bytes(packed)],
                        Err(e) => {
                            rendered = Err(e);
                            break;
                        }
                    }
                }
                Err(e) => {
                    rendered = Err(e);
                    break;
                }
            };
            if careful {
                renderer.settle_gpu();
            }
            // A frame waits a turn, so its read-back runs while the next one
            // renders. One drawn again goes at once, after the one still
            // waiting.
            let ready: Vec<_> = if matches!(frame[..], [Rendered::Bytes(_)]) {
                waiting.take().into_iter().chain([(src, frame)]).collect()
            } else {
                waiting.replace((src, frame)).into_iter().collect()
            };
            for before in ready {
                let packed = match deliver(&mut *renderer, before) {
                    Ok(packed) => packed,
                    Err(e) => {
                        rendered = Err(e);
                        break 'frames;
                    }
                };
                // Refused only when the writer has stopped, and it says why below.
                if frames.send(packed).is_err() {
                    break 'frames;
                }
            }
            if let (true, Some((wsrc, _))) = (reopened.take(), &waiting) {
                let wsrc = *wsrc;
                waiting = None;
                match redo(&mut *renderer, wsrc, "the graphics device was lost".into()) {
                    Ok(packed) => {
                        reopened.set(false);
                        waiting = Some((wsrc, vec![Rendered::Bytes(packed)]));
                    }
                    Err(e) => {
                        rendered = Err(e);
                        break;
                    }
                }
            }
        }
        if let Some(last) = waiting.filter(|_| rendered.is_ok() && !cancel.load(Ordering::Relaxed))
        {
            match deliver(&mut *renderer, last) {
                Ok(packed) => {
                    let _ = frames.send(packed);
                }
                Err(e) => rendered = Err(e),
            }
        }
        // Joined here rather than by the scope, so a writer that panicked
        // is an error like any other.
        drop(frames);
        let written = writer
            .join()
            .unwrap_or_else(|_| Err("the export's writer stopped".into()));
        #[cfg(not(target_arch = "wasm32"))]
        if let (Err(_), Some(p)) = (&rendered, pass.as_mut()) {
            p.lost = Some(drawing.get());
        }
        Ok::<_, String>((rendered, written))
    })?;
    rendered?;
    // A run that stops here leaves the tidying to the caller, which removes
    // what every file began.
    if cancel.load(Ordering::Relaxed) {
        return Ok(Vec::new());
    }
    let count = written?;
    #[cfg(not(target_arch = "wasm32"))]
    if let Some(p) = pass {
        p.written = count;
        if count == total {
            p.phase(super::resume::Phase::Finalising, false);
        }
    }
    for out in outs.iter_mut() {
        if count == total {
            out.subtitles.feed(&mut out.sink, f64::INFINITY)?;
        }
        out.sink.finish()?;
    }
    Ok(outs.iter().map(|out| out.share(total)).collect())
}

/// How many more times a frame the card could not draw is tried before the
/// export fails.
const FRAME_TRIES: usize = 2;

/// One frame packed for every file: copied for each but the last, which
/// takes it, so a single file costs no copy.
fn pack_all<T: Clone>(
    packs: &[&frame::Pack],
    px: Vec<T>,
    pack: impl Fn(&frame::Pack, Vec<T>) -> Vec<u8>,
) -> Vec<Picture> {
    let Some((last, rest)) = packs.split_last() else {
        return Vec::new();
    };
    let mut packed: Vec<Picture> = rest
        .iter()
        .map(|p| Picture::Bytes(pack(p, px.clone())))
        .collect();
    packed.push(Picture::Bytes(pack(last, px)));
    packed
}

enum Picture {
    #[cfg(not(target_arch = "wasm32"))]
    Planes(Vec<u8>),
    #[cfg(not(target_arch = "wasm32"))]
    Reuse,
    Bytes(Vec<u8>),
    #[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
    Vulkan(
        lumit_media::encode::vulkan::ExportPicture,
        Option<super::preview::Picture>,
    ),
}

enum Rendered {
    #[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
    Monitored(
        lumit_media::encode::vulkan::ExportPicture,
        lumit_gpu::PendingReadback,
    ),
    Bytes(Vec<Picture>),
    Coming(lumit_gpu::PendingReadback, &'static str, bool),
    Wide(lumit_gpu::PendingWide, BitDepth),
}

/// Where the rendered frames go: the mp4 muxer, a GIF, or the numbered stills. One
/// type so the frame loop stays single.
pub(super) enum Sink {
    Video {
        encoder: lumit_media::encode::Encoder,
        size: (u32, u32),
    },
    Images {
        encoder: lumit_media::encode::ImageSequenceEncoder,
        size: (u32, u32),
        path: PathBuf,
        still: Option<PathBuf>,
        /// Frames written so far — exactly the files a cancel removes.
        written: usize,
    },
    Gif {
        encoder: lumit_media::encode::gif::GifEncoder,
        size: (u32, u32),
    },
    Webp {
        encoder: lumit_media::encode::webp::WebpEncoder,
        size: (u32, u32),
    },
}

impl Sink {
    fn size(&self) -> (u32, u32) {
        match self {
            Sink::Video { size, .. }
            | Sink::Images { size, .. }
            | Sink::Gif { size, .. }
            | Sink::Webp { size, .. } => *size,
        }
    }

    fn write_rgba(&mut self, rgba: &[u8]) -> Result<(), String> {
        match self {
            Sink::Video { encoder, .. } => encoder.write_rgba(rgba).map_err(|e| e.to_string()),
            Sink::Gif { encoder, .. } => encoder.write_rgba(rgba).map_err(|e| e.to_string()),
            Sink::Webp { encoder, .. } => encoder.write_rgba(rgba).map_err(|e| e.to_string()),
            Sink::Images {
                encoder,
                path,
                written,
                ..
            } => {
                let file = lumit_media::encode::sequence_frame_path(path, *written + 1);
                let there = file.exists();
                encoder.write_rgba(rgba).map_err(|e| {
                    if !there {
                        let _ = std::fs::remove_file(&file);
                    }
                    e.to_string()
                })?;
                *written += 1;
                Ok(())
            }
        }
    }

    fn finish(&mut self) -> Result<(), String> {
        match self {
            Sink::Video { encoder, .. } => encoder.finish().map_err(|e| e.to_string()),
            Sink::Images {
                encoder,
                path,
                still,
                ..
            } => {
                encoder.finish().map_err(|e| e.to_string())?;
                let Some(to) = still else {
                    return Ok(());
                };
                let drawn = lumit_media::encode::sequence_frame_path(path, 1);
                lumit_ingress::files::rename(&drawn, to)
                    .map_err(|e| format!("{}: {e}", to.display()))
            }
            Sink::Gif { encoder, .. } => encoder.finish().map_err(|e| e.to_string()),
            Sink::Webp { encoder, .. } => encoder.finish().map_err(|e| e.to_string()),
        }
    }

    pub(super) fn files(&self, chosen_path: &std::path::Path) -> Vec<PathBuf> {
        match self {
            Sink::Images {
                written,
                still: None,
                ..
            } => (1..=*written)
                .map(|n| lumit_media::encode::sequence_frame_path(chosen_path, n))
                .collect(),
            _ => vec![chosen_path.to_path_buf()],
        }
    }

    pub(super) fn leave(&mut self) {
        #[cfg(not(target_arch = "wasm32"))]
        if let Sink::Video { encoder, .. } = self {
            encoder.leave();
        }
    }

    /// Remove what a cancelled or failed image export left behind. The mp4
    /// path needs nothing here — its half file is removed by the caller, which
    /// cannot know a sequence's file names; this does.
    pub(super) fn remove_written(&self) {
        if let Sink::Images { path, written, .. } = self {
            for n in 1..=*written {
                let _ = std::fs::remove_file(lumit_media::encode::sequence_frame_path(path, n));
            }
        }
    }
}
