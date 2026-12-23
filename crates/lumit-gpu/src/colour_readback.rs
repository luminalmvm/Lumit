use super::*;
use rayon::prelude::*;

impl PendingReadback {
    #[must_use]
    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// The bytes, once the card has finished — `None` while it has not, so the
    /// caller simply asks again next turn.
    ///
    /// `Some(Err(_))` means the read-back failed and will not arrive: the caller
    /// drops it and the frame is re-rendered if it is wanted again, which is all
    /// a cache miss ever costs. After either answer this yields `None` for ever
    /// (the buffer is unmapped), so a caller cannot double-take.
    pub fn poll(&mut self, ctx: &GpuContext) -> Option<Result<Vec<u8>, GpuError>> {
        if self.taken {
            return None;
        }
        // Progress the queue without waiting on it: `Poll` returns whatever has
        // already completed. `Wait` here would defeat the whole point.
        ctx.device.poll(wgpu::Maintain::Poll);
        self.take_mapped()
            .map(|pixels| pixels.and_then(MappedReadback::copy))
    }

    /// The bytes, waiting for the copy but not for anything queued after it.
    pub fn wait(&mut self, ctx: &GpuContext) -> Result<Vec<u8>, GpuError> {
        crate::device::wait_here()?;
        ctx.device.poll(wgpu::Maintain::WaitForSubmissionIndex(
            self.submitted.clone(),
        ));
        if let Some(bytes) = self.poll(ctx) {
            return bytes;
        }
        // The mapping is answered on a poll after the copy, so one more that
        // waits for everything settles it.
        ctx.device.poll(wgpu::Maintain::Wait);
        self.poll(ctx)
            .unwrap_or_else(|| Err(GpuError::Readback("read-back never finished".into())))
    }

    /// The buffer back for the next read-back, once the bytes are out and
    /// while the ledger has room for it. `None` otherwise, and it goes.
    pub fn into_spare(self, ctx: &GpuContext) -> Option<SpareReadback> {
        if !self.taken {
            return None;
        }
        let charge = match self.charge {
            Some(charge) => charge,
            None => ctx
                .ledger()
                .reserve(lumit_budget::Tier::Vram, self.buffer.size())
                .ok()?,
        };
        Some(SpareReadback {
            buffer: self.buffer,
            charge,
        })
    }
}

impl ColourEngine {
    /// Read a [`Self::display16`] texture back as tight RGBA16 codes — four
    /// per pixel, `0..=65535`, which is what the export's pack stage packs.
    ///
    /// The texture holds half floats, so this quantises: one rounding, here,
    /// rather than one on the card and another later.
    pub fn readback16(&self, ctx: &GpuContext, tex: &wgpu::Texture) -> Result<Vec<u16>, GpuError> {
        crate::device::wait_here()?;
        let size = tex.size();
        let row = size.width * 8;
        let padded =
            row.div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let buffer = ctx.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("readback16"),
            size: u64::from(padded) * u64::from(size.height),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        // Hand over anything the frame batch is still holding: what is read
        // below may have been recorded into it (a no-op outside a batch).
        ctx.flush();
        let mut encoder = ctx.device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            tex.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded),
                    rows_per_image: Some(size.height),
                },
            },
            size,
        );
        ctx.submit([encoder.finish()]);

        let slice = buffer.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        ctx.device.poll(wgpu::Maintain::Wait);
        rx.recv()
            .map_err(|e| GpuError::Readback(e.to_string()))?
            .map_err(|e| GpuError::Readback(e.to_string()))?;

        let data = slice.get_mapped_range();
        let mut out = vec![0; (size.width * size.height * 4) as usize];
        out.par_chunks_mut((size.width * 4) as usize)
            .zip(data.par_chunks(padded as usize))
            .for_each(|(to, from)| {
                for (to, b) in to.iter_mut().zip(from.chunks_exact(2)) {
                    let v = crate::fx::common::f16_to_f32(u16::from_le_bytes([b[0], b[1]]));
                    *to = (v.clamp(0.0, 1.0) * 65_535.0).round() as u16;
                }
            });
        drop(data);
        buffer.unmap();
        Ok(out)
    }

    /// Read a **linear working texture** back as scene-linear floats, four per
    /// pixel — what an OpenEXR export writes (docs/06 §7.4a).
    ///
    /// Unlike [`Self::readback8`] and [`Self::readback16`] beside it, nothing
    /// here is display-encoded and nothing is clamped: the whole point of the
    /// format is to hold the scene rather than a picture of it, so a value four
    /// times white comes back as four.
    ///
    /// Reads whichever working format the texture actually is, since that
    /// follows the project's colour depth: half and full float both arrive as
    /// `f32`, and eight-bit unorm is scaled up rather than refused — a project
    /// working at eight bits can still write an EXR, it simply has nothing
    /// above white to put in it.
    pub fn readback_linear_f32(
        &self,
        ctx: &GpuContext,
        tex: &wgpu::Texture,
    ) -> Result<Vec<f32>, GpuError> {
        crate::device::wait_here()?;
        let size = tex.size();
        let bytes_per_px = match tex.format() {
            wgpu::TextureFormat::Rgba32Float => 16,
            wgpu::TextureFormat::Rgba16Float => 8,
            wgpu::TextureFormat::Rgba8Unorm | wgpu::TextureFormat::Rgba8UnormSrgb => 4,
            other => {
                return Err(GpuError::Readback(format!(
                    "cannot read {other:?} back as linear float"
                )))
            }
        };
        let row = size.width * bytes_per_px;
        let padded =
            row.div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let buffer = ctx.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("readback-linear-f32"),
            size: u64::from(padded) * u64::from(size.height),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        // Hand over anything the frame batch is still holding: what is read
        // below may have been recorded into it (a no-op outside a batch).
        ctx.flush();
        let mut encoder = ctx.device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            tex.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded),
                    rows_per_image: Some(size.height),
                },
            },
            size,
        );
        ctx.submit([encoder.finish()]);

        let slice = buffer.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        ctx.device.poll(wgpu::Maintain::Wait);
        rx.recv()
            .map_err(|e| GpuError::Readback(e.to_string()))?
            .map_err(|e| GpuError::Readback(e.to_string()))?;

        let data = slice.get_mapped_range();
        let mut out = vec![0.0; (size.width * size.height * 4) as usize];
        out.par_chunks_mut((size.width * 4) as usize)
            .zip(data.par_chunks(padded as usize))
            .for_each(|(to, from)| match bytes_per_px {
                16 => {
                    for (to, b) in to.iter_mut().zip(from.chunks_exact(4)) {
                        *to = f32::from_le_bytes([b[0], b[1], b[2], b[3]]);
                    }
                }
                8 => {
                    for (to, b) in to.iter_mut().zip(from.chunks_exact(2)) {
                        *to = crate::fx::common::f16_to_f32(u16::from_le_bytes([b[0], b[1]]));
                    }
                }
                _ => {
                    for (to, b) in to.iter_mut().zip(from) {
                        *to = f32::from(*b) / 255.0;
                    }
                }
            });
        drop(data);
        buffer.unmap();
        Ok(out)
    }
}

impl ColourEngine {
    /// Begin reading a display texture back WITHOUT waiting for it — the
    /// non-blocking sibling of [`Self::readback8`].
    ///
    /// **Why the split matters.** [`Self::readback8`] ends in
    /// `poll(Maintain::Wait)`: the calling thread sits there until the graphics
    /// card has finished. That is right for export and for tests, and quite
    /// wrong for demoting a frame out of the VRAM cache — that happens *during*
    /// a render, on the worker thread the preview is waiting on, so paying a
    /// full read-back there would make every eviction a stutter. This encodes
    /// the copy, submits it, and returns; the copy runs on the card alongside
    /// the next composite and the caller collects the bytes a loop turn or two
    /// later ([`PendingReadback::poll`]).
    pub fn start_readback8(&self, ctx: &GpuContext, tex: &wgpu::Texture) -> PendingReadback {
        self.start_readback8_into(ctx, tex, None)
    }

    /// [`Self::start_readback8`] into a buffer an earlier one gave back, when
    /// it is the right size. An export reads back every frame at one size, and
    /// a new 33 MB buffer each time was part of what a 4K frame cost.
    pub fn start_readback8_into(
        &self,
        ctx: &GpuContext,
        tex: &wgpu::Texture,
        spare: Option<SpareReadback>,
    ) -> PendingReadback {
        let size = tex.size();
        let row = size.width * 4;
        let padded =
            row.div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let bytes = u64::from(padded) * u64::from(size.height);
        let (buffer, charge) = readback_buffer(ctx, bytes, spare);
        // Hand over anything the frame batch is still holding: what is
        // read below may have been recorded into it, and a command that has
        // not been submitted has not run. A no-op outside a batch.
        ctx.flush();
        let mut encoder = ctx.device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            tex.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded),
                    rows_per_image: Some(size.height),
                },
            },
            size,
        );
        let submitted = ctx.submit([encoder.finish()]);
        let (tx, rx) = std::sync::mpsc::channel();
        buffer
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |r| _ = tx.send(r));
        PendingReadback {
            buffer,
            width: size.width,
            height: size.height,
            padded,
            done: rx,
            taken: false,
            submitted,
            charge,
        }
    }

    /// Read a display texture back as tight RGBA8 bytes (tests, export).
    pub fn readback8(&self, ctx: &GpuContext, tex: &wgpu::Texture) -> Result<Vec<u8>, GpuError> {
        crate::readback::read8(ctx, tex, wgpu::Origin3d::ZERO, tex.size())
    }
}

pub(crate) fn readback_buffer(
    ctx: &GpuContext,
    size: u64,
    spare: Option<SpareReadback>,
) -> (wgpu::Buffer, Option<lumit_budget::Reservation>) {
    match spare {
        Some(s) if s.buffer.size() == size => (s.buffer, Some(s.charge)),
        _ => (
            ctx.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("readback-async"),
                size,
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            }),
            None,
        ),
    }
}
