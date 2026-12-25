use super::*;

#[allow(clippy::too_many_arguments)]
pub(super) fn open(
    spec: &ExportSpec,
    comp: &lumit_core::model::Composition,
    out_path: &std::path::Path,
    out_fps: f64,
    has_audio: bool,
    subtitles: &captions::Embedded,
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
        ExportFormat::Video(codec) => {
            let (tw, th) = (delivered.0 & !1, delivered.1 & !1);
            let (tw, th) = (tw.max(2), th.max(2));
            let audio_settings = has_audio.then(|| lumit_media::encode::AudioSettings {
                rate,
                bit_rate: spec.audio_bit_rate,
                codec: spec.format.audio_codec(spec.audio_depth),
                channels: spec.audio_layout.channels(),
            });
            let (bit_rate, max_rate) = match spec.resolved_bitrate((tw, th), out_fps) {
                Some((target, peak)) => (Some(target), peak),
                None => (None, None),
            };
            opened.store(true, Ordering::Relaxed);
            let settings = lumit_media::encode::VideoSettings {
                codec,
                width: tw,
                height: th,
                fps_num: out_num,
                fps_den: out_den,
                bit_rate,
                max_rate,
                cbr: spec.rate_control == RateControl::Cbr,
                colour: spec.colour_space.tags(),
                depth: spec.depth,
            };
            let languages = subtitles.languages();
            let ordinary = || {
                lumit_media::encode::Encoder::open_with_subtitles(
                    out_path,
                    Some(&settings),
                    audio_settings.as_ref(),
                    &languages,
                    &spec.metadata,
                )
            };
            #[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
            let encoder = match renderer.and_then(|r| r.encoder_device()).filter(|_| {
                matches!(
                    codec,
                    lumit_media::encode::VideoCodec::H264 | lumit_media::encode::VideoCodec::Hevc
                ) && spec.depth == BitDepth::Eight
                    && spec.channels == Channels::Rgb
                    && spec.colour_space == ColourSpace::SrgbRec709
                    && spec.crop == Crop::default()
                    && (tw, th) == (comp.width, comp.height)
            }) {
                Some(device) => lumit_media::encode::Encoder::open_vulkan(
                    out_path,
                    &settings,
                    audio_settings.as_ref(),
                    &languages,
                    &spec.metadata,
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
                size: (tw, th),
            }
        }
        ExportFormat::Images(format) => {
            let (tw, th) = (delivered.0.max(1), delivered.1.max(1));
            #[cfg(target_arch = "wasm32")]
            let open_sequence = lumit_media::encode::ImageSequenceEncoder::open;
            #[cfg(not(target_arch = "wasm32"))]
            let open_sequence = lumit_media::encode::ImageSequenceEncoder::open_at;
            let encoder = open_sequence(
                out_path,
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
            let _ = tx.send(ExportEvent::Encoder(format.label()));
            Sink::Images {
                path: out_path.to_path_buf(),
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
        ExportFormat::Audio(_) => return Err("audio-only export took the picture path".into()),
    };
    Ok(sink)
}
