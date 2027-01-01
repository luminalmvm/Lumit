use super::planes::{f32_to_i16, f32_to_i32, plane_f32_mut, plane_i16_mut, plane_i32_mut};
use super::{at, drain_packets, AudioCodec, AudioSettings, AudioTrack};
use crate::MediaError;
use rsmpeg::avcodec::{AVCodec, AVCodecContext};
use rsmpeg::avformat::AVFormatContextOutput;
use rsmpeg::avutil::{AVChannelLayout, AVFrame, AVRational};
use rsmpeg::ffi;

pub(super) fn open_audio(
    output: &mut AVFormatContextOutput,
    a: &AudioSettings,
    global_header: bool,
) -> Result<AudioTrack, MediaError> {
    let codec = if a.codec == AudioCodec::Opus {
        AVCodec::find_encoder_by_name(c"libopus")
    } else {
        AVCodec::find_encoder(a.codec.codec_id())
    }
    .ok_or_else(|| MediaError::Ffmpeg(format!("no {} encoder linked", a.codec.label())))?;
    let mut ctx = AVCodecContext::new(&codec);
    let rate =
        i32::try_from(a.rate).map_err(|_| MediaError::Ffmpeg("audio rate overflows".into()))?;
    ctx.set_sample_rate(rate);
    let channels = i32::from(a.channels.clamp(1, 2));
    ctx.set_ch_layout(AVChannelLayout::from_nb_channels(channels).into_inner());
    ctx.set_sample_fmt(a.codec.sample_fmt());
    if a.codec.has_bit_rate() {
        ctx.set_bit_rate(a.codec.within_reach(a.bit_rate, channels));
    }
    ctx.set_time_base(AVRational { num: 1, den: rate });
    if a.codec == AudioCodec::FlacS24 {
        // SAFETY: a plain field of a context that is ours and not yet open.
        #[allow(unsafe_code)]
        unsafe {
            (*ctx.as_mut_ptr()).bits_per_raw_sample = 24;
        }
    }
    if global_header {
        ctx.set_flags(ctx.flags | ffi::AV_CODEC_FLAG_GLOBAL_HEADER as i32);
    }
    ctx.open(None).map_err(at("opening the audio encoder"))?;
    let frame_size = usize::try_from(ctx.frame_size).unwrap_or(0);
    let frame_size = if frame_size == 0 { 1024 } else { frame_size };

    let stream_index = {
        let mut stream = output.new_stream();
        stream.set_codecpar(ctx.extract_codecpar());
        stream.set_time_base(AVRational { num: 1, den: rate });
        usize::try_from(stream.index).unwrap_or(1)
    };

    Ok(AudioTrack {
        ctx,
        codec: a.codec,
        stream_index,
        rate: a.rate,
        channels: channels as usize,
        frame_size,
        short_last_frame: codec.capabilities as u32
            & (ffi::AV_CODEC_CAP_SMALL_LAST_FRAME | ffi::AV_CODEC_CAP_VARIABLE_FRAME_SIZE)
            != 0,
        pending: Vec::new(),
        next_pts: 0,
    })
}

pub(super) fn pump_audio(
    track: &mut AudioTrack,
    output: &mut AVFormatContextOutput,
    at_eof: bool,
) -> Result<(), MediaError> {
    let chunk = track.frame_size * track.channels;
    if at_eof && !track.short_last_frame {
        let partial = track.pending.len() % chunk;
        if partial != 0 && !track.codec.is_pcm() {
            track
                .pending
                .resize(track.pending.len() + (chunk - partial), 0.0);
        }
    }
    let pending = std::mem::take(&mut track.pending);
    let mut consumed = 0;
    while pending.len() - consumed >= chunk {
        encode_audio_frame(track, output, &pending[consumed..consumed + chunk])?;
        consumed += chunk;
    }
    if at_eof && consumed < pending.len() {
        encode_audio_frame(track, output, &pending[consumed..])?;
        consumed = pending.len();
    }
    track.pending = pending;
    track.pending.drain(..consumed);
    Ok(())
}

fn encode_audio_frame(
    track: &mut AudioTrack,
    output: &mut AVFormatContextOutput,
    interleaved: &[f32],
) -> Result<(), MediaError> {
    let chans = track.channels;
    let n = interleaved.len() / chans;
    let mut frame = AVFrame::new();
    frame.set_format(track.codec.sample_fmt());
    frame.set_ch_layout(
        AVChannelLayout::from_nb_channels(i32::try_from(chans).unwrap_or(2)).into_inner(),
    );
    frame.set_sample_rate(
        i32::try_from(track.rate).map_err(|_| MediaError::Ffmpeg("audio rate overflows".into()))?,
    );
    frame.set_nb_samples(
        i32::try_from(n).map_err(|_| MediaError::Ffmpeg("audio frame size overflows".into()))?,
    );
    frame
        .alloc_buffer()
        .map_err(|e| MediaError::Ffmpeg(e.to_string()))?;
    match track.codec {
        AudioCodec::Aac | AudioCodec::Mp3 => {
            for ch in 0..chans {
                let plane = plane_f32_mut(frame.data[ch], n)?;
                for (dst, src) in plane
                    .iter_mut()
                    .zip(interleaved.iter().skip(ch).step_by(chans))
                {
                    *dst = *src;
                }
            }
        }
        AudioCodec::PcmS16 | AudioCodec::FlacS16 => {
            let out = plane_i16_mut(frame.data[0], n * chans)?;
            for (dst, src) in out.iter_mut().zip(interleaved.iter()) {
                *dst = f32_to_i16(*src);
            }
        }
        AudioCodec::PcmS24 | AudioCodec::FlacS24 => {
            let out = plane_i32_mut(frame.data[0], n * chans)?;
            for (dst, src) in out.iter_mut().zip(interleaved.iter()) {
                *dst = f32_to_i32(*src);
            }
        }
        AudioCodec::Opus | AudioCodec::PcmF32 => {
            let out = plane_f32_mut(frame.data[0], n * chans)?;
            out.copy_from_slice(&interleaved[..n * chans]);
        }
    }
    frame.set_pts(track.next_pts);
    track.next_pts += i64::try_from(n).unwrap_or(0);
    track.ctx.send_frame(Some(&frame))?;
    drain_packets(&mut track.ctx, output, track.stream_index, false)
}
