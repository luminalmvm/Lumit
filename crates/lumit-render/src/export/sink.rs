use super::*;
use lumit_media::encode::{ahead::Ahead, VideoSettings};

pub(super) fn pick(
    spec: &ExportSpec,
    alone: bool,
    comp: &lumit_core::model::Composition,
    path: &std::path::Path,
    out_fps: f64,
) -> Option<Ahead> {
    let settings = video_settings(spec, comp, out_fps)?;
    if alone
        && cfg!(all(
            feature = "desktop-vulkan",
            any(windows, target_os = "linux")
        ))
        && on_the_card(spec, comp, &settings)
    {
        return None;
    }
    Ahead::start(path, settings)
}

fn on_the_card(
    spec: &ExportSpec,
    comp: &lumit_core::model::Composition,
    settings: &VideoSettings,
) -> bool {
    use lumit_media::encode::VideoCodec;
    matches!(settings.codec, VideoCodec::H264 | VideoCodec::Hevc)
        && spec.depth == BitDepth::Eight
        && spec.channels == Channels::Rgb
        && spec.colour_space == ColourSpace::SrgbRec709
        && spec.crop == Crop::default()
        && (settings.width, settings.height) == (comp.width, comp.height)
}

fn video_settings(
    spec: &ExportSpec,
    comp: &lumit_core::model::Composition,
    out_fps: f64,
) -> Option<VideoSettings> {
    let ExportFormat::Video(codec) = spec.format else {
        return None;
    };
    let (fps_num, fps_den) = fps_rational(out_fps);
    let delivered = frame::delivered(spec, comp);
    // Encoded frame dimensions must be even for 4:2:0 H.264/HEVC.
    let (width, height) = if codec.any_size() {
        delivered
    } else {
        ((delivered.0 & !1).max(2), (delivered.1 & !1).max(2))
    };
    let (bit_rate, max_rate) = match spec.resolved_bitrate((width, height), out_fps) {
        Some((target, peak)) => (Some(target), peak),
        None => (None, None),
    };
    Some(VideoSettings {
        codec,
        width,
        height,
        fps_num,
        fps_den,
        bit_rate,
        max_rate,
        cbr: spec.rate_control == RateControl::Cbr,
        colour: spec.colour_space.tags(),
        depth: spec.depth,
    })
}

#[allow(clippy::too_many_arguments)]
pub(super) fn open(
    spec: &ExportSpec,
    comp: &lumit_core::model::Composition,
    out_path: &std::path::Path,
    out_fps: f64,
    has_audio: bool,
    subtitles: &captions::Embedded,
    picked: Option<Ahead>,
    tx: &Sender<ExportEvent>,
    opened: &AtomicBool,
    skip: usize,
    #[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))] renderer: Option<
        &crate::headless::HeadlessRenderer,
    >,
) -> Result<write::Sink, String> {
    use write::Sink;
    let rate = spec.audio_rate;
    let (out_num, out_den) = fps_rational(out_fps);

    let delivered = frame::delivered(spec, comp);
    let sink = match spec.format {
        ExportFormat::Video(_) => {
            let settings = video_settings(spec, comp, out_fps).ok_or("not a video export")?;
            let audio_settings = has_audio.then(|| lumit_media::encode::AudioSettings {
                rate,
                bit_rate: spec.audio_bit_rate,
                codec: spec.format.audio_codec(spec.audio_depth),
                channels: spec.audio_layout.channels(),
            });
            opened.store(true, Ordering::Relaxed);
            let languages = subtitles.languages();
            #[cfg(target_arch = "wasm32")]
            let metadata = spec.metadata.clone();
            #[cfg(not(target_arch = "wasm32"))]
            let metadata = crate::export_alpha::metadata(spec);
            let ordinary = || {
                lumit_media::encode::Encoder::open_picked(
                    out_path,
                    &settings,
                    picked,
                    audio_settings.as_ref(),
                    &languages,
                    &metadata,
                )
            };
            #[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
            let encoder = match renderer
                .filter(|_| on_the_card(spec, comp, &settings))
                .and_then(|r| r.encoder_device())
            {
                Some(device) => lumit_media::encode::Encoder::open_vulkan(
                    out_path,
                    &settings,
                    audio_settings.as_ref(),
                    &languages,
                    &metadata,
                    &device,
                ),
                None => ordinary(),
            };
            #[cfg(not(all(feature = "desktop-vulkan", any(windows, target_os = "linux"))))]
            let encoder = ordinary();
            let encoder = encoder.map_err(|e| e.to_string())?;
            let _ = tx.send(ExportEvent::Encoder(encoder.encoder_label()));
            Sink::Video {
                encoder,
                size: (settings.width, settings.height),
            }
        }
        ExportFormat::Images(format) | ExportFormat::Still(format) => {
            let (tw, th) = (delivered.0.max(1), delivered.1.max(1));
            let still = matches!(spec.format, ExportFormat::Still(_));
            let path = if still {
                opened.store(true, Ordering::Relaxed);
                out_path.with_file_name(format!(".{}.{}", Uuid::now_v7(), format.extension()))
            } else {
                out_path.to_path_buf()
            };
            #[cfg(target_arch = "wasm32")]
            let open_sequence = lumit_media::encode::ImageSequenceEncoder::open;
            #[cfg(not(target_arch = "wasm32"))]
            let open_sequence = lumit_media::encode::ImageSequenceEncoder::open_at;
            let encoder = open_sequence(
                &path,
                format,
                tw,
                th,
                out_num,
                out_den,
                spec.depth,
                spec.colour_space.tags(),
                #[cfg(not(target_arch = "wasm32"))]
                skip,
            )
            .map_err(|e| e.to_string())?;
            #[cfg(not(target_arch = "wasm32"))]
            let encoder = match crate::export_alpha::written(spec) {
                Some(mode) => encoder.with_alpha(&path, format, mode, skip),
                None => encoder,
            };
            let _ = tx.send(ExportEvent::Encoder(format.label()));
            Sink::Images {
                path,
                still: still.then(|| out_path.to_path_buf()),
                encoder,
                size: (tw, th),
                written: skip,
            }
        }
        ExportFormat::Gif => {
            let (tw, th) = (delivered.0.max(1), delivered.1.max(1));
            opened.store(true, Ordering::Relaxed);
            let encoder = lumit_media::encode::gif::GifEncoder::open(
                out_path, tw, th, out_num, out_den, spec.gif,
            )
            .map_err(|e| e.to_string())?;
            let _ = tx.send(ExportEvent::Encoder("GIF"));
            Sink::Gif {
                encoder,
                size: (tw, th),
            }
        }
        ExportFormat::Webp { lossless } => {
            let (tw, th) = (delivered.0.max(1), delivered.1.max(1));
            opened.store(true, Ordering::Relaxed);
            let encoder = lumit_media::encode::webp::WebpEncoder::open(
                out_path, tw, th, out_num, out_den, lossless,
            )
            .map_err(|e| e.to_string())?;
            let _ = tx.send(ExportEvent::Encoder("WebP"));
            Sink::Webp {
                encoder,
                size: (tw, th),
            }
        }
        ExportFormat::Audio(_) | ExportFormat::Stems(_) | ExportFormat::Captions(_) => {
            return Err("audio-only export took the picture path".into())
        }
    };
    Ok(sink)
}
