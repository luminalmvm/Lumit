use super::*;

impl Encoder {
    /// Open a container: video per `video`, audio per `audio`, container
    /// metadata per `metadata`. The video encoder is the first ladder rung
    /// that survives a 16-frame test encode (docs/impl/media-io.md §7) —
    /// hardware that fails at runtime falls through to the next rung, never
    /// to an error, and software is always last so opening only fails when
    /// even that is missing from the FFmpeg build.
    ///
    /// **Either stream may be absent, but not both.** `video: None` is the
    /// audio-only export (an `.m4a` or a `.wav` of the comp's mix); `audio:
    /// None` is a silent film. Nothing at all would be an empty file, which
    /// is a caller bug and answers a typed error.
    pub fn open(
        path: &Path,
        video: Option<&VideoSettings>,
        audio: Option<&AudioSettings>,
        metadata: &Metadata,
    ) -> Result<Self, MediaError> {
        Self::open_with_sound(path, video, audio, 0, metadata)
    }

    /// The FFmpeg name of the video encoder actually in use (e.g.
    /// "h264_nvenc"); the audio codec's own name on an audio-only export.
    pub fn encoder_name(&self) -> &'static str {
        match (&self.video, &self.audio) {
            (Some(v), _) => v.encoder,
            (None, Some(a)) => match a.codec {
                AudioCodec::Aac => "aac",
                AudioCodec::PcmS16 => "pcm_s16le",
                AudioCodec::PcmS24 => "pcm_s24le",
                AudioCodec::PcmF32 => "pcm_f32le",
                AudioCodec::Opus => "libopus",
            },
            (None, None) => "",
        }
    }

    pub fn encoder_label(&self) -> &'static str {
        match (&self.video, &self.audio) {
            (Some(v), _) => encoder_label(v.encoder),
            (None, Some(a)) => a.codec.label(),
            (None, None) => "",
        }
    }

    pub fn has_video(&self) -> bool {
        self.video.is_some()
    }

    /// Encode one tightly-packed RGBA frame (sRGB-encoded display output), at
    /// the depth the settings named.
    pub fn write_rgba(&mut self, rgba: &[u8]) -> Result<(), MediaError> {
        let Self { output, video, .. } = self;
        let Some(track) = video.as_mut() else {
            return Err(MediaError::Ffmpeg(
                "this export was opened without a video stream".into(),
            ));
        };
        let expect = frame_len(track.width, track.height, track.src_bytes_per_px)?;
        if rgba.len() != expect {
            return Err(MediaError::Ffmpeg(format!(
                "frame size {} != expected {expect}",
                rgba.len()
            )));
        }
        let dst = match &mut track.input {
            VideoInput::Cpu {
                source: src,
                sws,
                encode_pix_fmt,
            } => {
                src.make_writable()?;
                copy_pixels_into(
                    src,
                    rgba,
                    track.width,
                    track.height,
                    track.src_bytes_per_px,
                    false,
                )?;

                let mut dst = AVFrame::new();
                dst.set_width(src.width);
                dst.set_height(src.height);
                dst.set_format(*encode_pix_fmt);
                dst.alloc_buffer()
                    .map_err(|e| MediaError::Ffmpeg(e.to_string()))?;
                // SAFETY: both frames were allocated above at the size and formats
                // the context was built for, and nothing else is using any of them.
                #[allow(unsafe_code)]
                let scaled = unsafe {
                    ffi::sws_scale_frame(sws.as_mut_ptr(), dst.as_mut_ptr(), src.as_ptr())
                };
                if scaled < 0 {
                    return Err(MediaError::Ffmpeg(format!("swscale failed ({scaled})")));
                }
                crate::vaapi::to_device(&mut track.ctx, dst)?
            }
            #[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
            VideoInput::Vulkan(graph) => {
                // A renderer recovered onto another device can still finish
                // the file on the original encoder using its ordinary pixels.
                let mut src = AVFrame::new();
                src.set_width(track.width);
                src.set_height(track.height);
                src.set_format(ffi::AV_PIX_FMT_RGB0);
                src.alloc_buffer()?;
                copy_pixels_into(&mut src, rgba, track.width, track.height, 4, false)?;
                let mut image = graph.rgb()?.allocate_raw()?;
                image.hwframe_transfer_data(&src)?;
                for yuv in graph.process(Some(image))? {
                    write_video_frame(track, output, yuv)?;
                }
                return Ok(());
            }
        };
        write_video_frame(track, output, dst)
    }

    /// Queue interleaved f32 samples for the audio track — L R L R … at
    /// stereo, one plain run at mono, always at the settings' channel count.
    /// Whole AAC frames are encoded immediately; a trailing partial frame
    /// waits for more samples (or for [`Self::finish`], which pads it with
    /// silence — at most one AAC frame, ~21 ms, of quiet tail).
    pub fn write_audio(&mut self, interleaved: &[f32]) -> Result<(), MediaError> {
        let Self { output, audio, .. } = self;
        let Some(track) = audio.as_mut() else {
            return Err(MediaError::Ffmpeg(
                "this export was opened without an audio stream".into(),
            ));
        };
        track.pending.extend_from_slice(interleaved);
        pump_audio(track, output, false)
    }

    /// As [`Self::write_audio`], for the audio stream at place `stream`
    /// counted from nought: the first, or one of those
    /// [`Self::open_with_sound`] added after it.
    pub fn write_audio_stream(
        &mut self,
        stream: usize,
        interleaved: &[f32],
    ) -> Result<(), MediaError> {
        let Some(after_first) = stream.checked_sub(1) else {
            return self.write_audio(interleaved);
        };
        let Self {
            output, more_audio, ..
        } = self;
        let Some(track) = more_audio.get_mut(after_first) else {
            return Err(MediaError::Ffmpeg(
                "this file was opened without that audio stream".into(),
            ));
        };
        track.pending.extend_from_slice(interleaved);
        pump_audio(track, output, false)
    }

    /// Flush both encoders and write the container trailer. Must be called
    /// exactly once; calling again is a no-op.
    pub fn finish(&mut self) -> Result<(), MediaError> {
        if self.finished {
            return Ok(());
        }
        self.finished = true;
        let Self {
            output,
            video,
            audio,
            more_audio,
            ..
        } = self;
        if let Some(track) = video.as_mut() {
            #[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
            if let VideoInput::Vulkan(graph) = &mut track.input {
                for yuv in graph.process(None)? {
                    write_video_frame(track, output, yuv)?;
                }
            }
            track.ctx.send_frame(None)?;
            drain_packets(&mut track.ctx, output, 0, true)?;
        }
        for track in audio.iter_mut().chain(more_audio) {
            pump_audio(track, output, true)?;
            track.ctx.send_frame(None)?;
            drain_packets(&mut track.ctx, output, track.stream_index, true)?;
        }
        let failed = |e| MediaError::Ffmpeg(format!("finishing the file: {e}"));
        if let Some(path) = &self.indexed_last {
            let frames = self.video.as_ref().map_or(0, |v| v.next_pts.max(0) as u64);
            let sounds = 1 + self.more_audio.len() as u64;
            super::front::room_for_index(path, frames * (1 + 2 * sounds)).map_err(failed)?;
        }
        self.closed = true;
        self.output
            .write_trailer()
            .map_err(at("finishing the file"))?;
        if let Some(path) = &self.indexed_last {
            super::front::index_first(path).map_err(failed)?;
        }
        Ok(())
    }
}
