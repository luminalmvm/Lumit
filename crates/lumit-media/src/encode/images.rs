use super::*;

const SEQUENCE_BYTES: u64 = 512 << 20;

impl ImageSequenceEncoder {
    #[must_use]
    pub fn with_alpha(
        mut self,
        path: &Path,
        format: ImageFormat,
        mode: image_alpha::ImageAlpha,
        skip: usize,
    ) -> Self {
        self.alpha = Some(image_alpha::Writer::new(path, format, mode, skip));
        self
    }

    /// Open a sequence at `path` (e.g. `shot.png` — the numbered pattern is
    /// derived beside it), sized `width`×`height`, stamped at `fps_num/fps_den`,
    /// carrying `depth` bits per channel and stating `colour`.
    // Eight plain values, each of which the caller genuinely chooses; a struct
    // to carry them would be the same eight names one indirection further away.
    #[allow(clippy::too_many_arguments)]
    pub fn open(
        path: &Path,
        format: ImageFormat,
        width: u32,
        height: u32,
        fps_num: i32,
        fps_den: i32,
        depth: BitDepth,
        colour: ColourTags,
    ) -> Result<Self, MediaError> {
        Self::open_at(
            path, format, width, height, fps_num, fps_den, depth, colour, 0,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn open_at(
        path: &Path,
        format: ImageFormat,
        width: u32,
        height: u32,
        fps_num: i32,
        fps_den: i32,
        depth: BitDepth,
        colour: ColourTags,
        skip: usize,
    ) -> Result<Self, MediaError> {
        // image2 reads every `%` in the name as a field of its own, a folder's
        // included, so the ones that are only part of the path are doubled.
        let literal = path.to_str().ok_or(MediaError::BadPath)?.replace('%', "%%");
        let pattern = sequence_pattern(Path::new(&literal));
        let cpath = CString::new(pattern.to_str().ok_or(MediaError::BadPath)?)
            .map_err(|_| MediaError::BadPath)?;
        let mut output = AVFormatContextOutput::create(&cpath).map_err(at("opening the file"))?;

        let codec = AVCodec::find_encoder(format.codec_id()).ok_or_else(|| {
            MediaError::Ffmpeg(format!(
                "no {} encoder in this FFmpeg build",
                format.label()
            ))
        })?;
        let mut ctx = AVCodecContext::new(&codec);
        let w =
            i32::try_from(width).map_err(|_| MediaError::Ffmpeg("frame width overflows".into()))?;
        let h = i32::try_from(height)
            .map_err(|_| MediaError::Ffmpeg("frame height overflows".into()))?;
        ctx.set_width(w);
        ctx.set_height(h);
        ctx.set_time_base(AVRational {
            num: fps_den,
            den: fps_num,
        });
        let pix_fmt = format.pix_fmt(depth);
        // OpenEXR is always handed interleaved 32-bit floats whatever the
        // file will store, because that is what the linear readback is;
        // the encoder's own `format` option narrows to half on the way
        // into the file.
        let src_bytes_per_px = if format == ImageFormat::Exr {
            16
        } else {
            4 * depth.bytes_per_channel()
        };
        ctx.set_pix_fmt(pix_fmt);
        set_colour_tags(&mut ctx, colour);
        // OpenEXR's own options: whether each sample is stored half or full,
        // and how the scanlines are packed down. ZIP over sixteen scanline
        // blocks is what a render farm writes and what every reader opens
        // fastest; it is lossless, so the choice costs nothing but time.
        let mut options = None;
        if let Some(pixel_type) = format.exr_pixel_type(depth) {
            let mut opts = rsmpeg::avutil::AVDictionary::new(
                &CString::new("format").map_err(|_| MediaError::BadPath)?,
                &CString::new(if pixel_type == 2 { "float" } else { "half" })
                    .map_err(|_| MediaError::BadPath)?,
                0,
            );
            opts = opts.set(
                &CString::new("compression").map_err(|_| MediaError::BadPath)?,
                &CString::new("zip16").map_err(|_| MediaError::BadPath)?,
                0,
            );
            options = Some(opts);
        }
        let frame = u64::from(width) * u64::from(height) * src_bytes_per_px as u64;
        let room = (SEQUENCE_BYTES / frame.max(1)).max(1);
        let cores = std::thread::available_parallelism().map_or(1, |n| n.get() as u64);
        // SAFETY: a plain field of a context that is ours and not yet open.
        #[allow(unsafe_code)]
        unsafe {
            (*ctx.as_mut_ptr()).thread_count = cores.min(room) as i32;
        }
        ctx.open(options).map_err(at("opening the image encoder"))?;

        {
            let mut stream = output.new_stream();
            stream.set_codecpar(ctx.extract_codecpar());
            stream.set_time_base(AVRational {
                num: fps_den,
                den: fps_num,
            });
        }
        let first = i32::try_from(skip)
            .ok()
            .and_then(|n| n.checked_add(1))
            .ok_or_else(|| MediaError::Ffmpeg("image sequence too long".into()))?;
        let mut options = dict_set(None, "start_number", &first.to_string());
        output
            .write_header(&mut options)
            .map_err(at("writing the header"))?;

        Ok(Self {
            alpha: None,
            output,
            video: ctx,
            width: w,
            height: h,
            pix_fmt,
            src_bytes_per_px,
            swap16: format.swaps_16(depth),
            next_pts: 0,
            finished: false,
        })
    }

    /// Encode one tightly-packed RGBA frame into the next numbered file. At
    /// sixteen bits the samples are little-endian `u16`s, four per pixel —
    /// what the pack stage produces, whatever byte order the file wants.
    pub fn write_rgba(&mut self, rgba: &[u8]) -> Result<(), MediaError> {
        let expect = frame_len(self.width, self.height, self.src_bytes_per_px)?;
        if rgba.len() != expect {
            return Err(MediaError::Ffmpeg(format!(
                "frame size {} != expected {expect}",
                rgba.len()
            )));
        }
        let mut frame = AVFrame::new();
        frame.set_width(self.width);
        frame.set_height(self.height);
        frame.set_format(self.pix_fmt);
        frame
            .alloc_buffer()
            .map_err(|e| MediaError::Ffmpeg(e.to_string()))?;
        if self.pix_fmt == ffi::AV_PIX_FMT_GBRAPF32LE {
            copy_planar_f32_into(&mut frame, rgba, self.width, self.height)?;
        } else {
            copy_pixels_into(
                &mut frame,
                rgba,
                self.width,
                self.height,
                self.src_bytes_per_px,
                self.swap16,
            )?;
        }
        frame.set_pts(self.next_pts);
        self.next_pts += 1;

        self.video.send_frame(Some(&frame))?;
        if let Some(writer) = &mut self.alpha {
            return writer.drain(&mut self.video);
        }
        drain_packets(&mut self.video, &mut self.output, 0, false)
    }

    /// Flush the encoder and close the muxer. Idempotent, like the mp4 finish.
    pub fn finish(&mut self) -> Result<(), MediaError> {
        if self.finished {
            return Ok(());
        }
        self.finished = true;
        self.video.send_frame(None)?;
        if let Some(writer) = &mut self.alpha {
            writer.drain(&mut self.video)?;
        } else {
            drain_packets(&mut self.video, &mut self.output, 0, true)?;
        }
        self.output
            .write_trailer()
            .map_err(at("finishing the file"))?;
        Ok(())
    }
}
