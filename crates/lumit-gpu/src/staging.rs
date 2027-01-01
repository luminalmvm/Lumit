use crate::GpuContext;

const CHUNK: u64 = 32 << 20;
const STAGING: u64 = 256 << 20;
const COPY_EACH: u64 = 1 << 20;

fn apart(run: impl FnOnce() + Send) {
    static POOL: std::sync::OnceLock<Option<rayon::ThreadPool>> = std::sync::OnceLock::new();
    let pool = POOL.get_or_init(|| {
        let build = rayon::ThreadPoolBuilder::new().num_threads(4);
        let named = build.thread_name(|_| "lumit-upload".into());
        named.build().ok().filter(|_| !cfg!(target_arch = "wasm32"))
    });
    match pool {
        Some(pool) => pool.install(run),
        None => run(),
    }
}

pub(crate) struct Chunk {
    buffer: wgpu::Buffer,
    used: u64,
    _held: lumit_budget::Reservation,
}

#[derive(Default)]
pub(crate) struct Ring {
    spare: Vec<Chunk>,
    bytes: u64,
}

#[derive(Default)]
pub(crate) struct Staged {
    written: Vec<Chunk>,
    sent: Vec<Chunk>,
}

impl GpuContext {
    pub(crate) fn write_staged(&self, texture: &wgpu::Texture, data: &[u8], bytes_per_row: u32) {
        if self.stage(texture, data, bytes_per_row) {
            return;
        }
        self.queue.write_texture(
            texture.as_image_copy(),
            data,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(bytes_per_row),
                rows_per_image: Some(texture.height()),
            },
            texture.size(),
        );
    }

    fn stage(&self, texture: &wgpu::Texture, data: &[u8], bytes_per_row: u32) -> bool {
        let whole = u64::from(bytes_per_row) * u64::from(texture.height());
        let row = bytes_per_row as usize;
        data.len() as u64 == whole
            && self.stage_rows(texture, bytes_per_row, |y, to| {
                if let Some(from) = data.get(y * row..(y + 1) * row) {
                    to.copy_from_slice(from);
                }
            })
    }

    pub(crate) fn stage_rows(
        &self,
        texture: &wgpu::Texture,
        bytes_per_row: u32,
        write: impl Fn(usize, &mut [u8]) + Sync,
    ) -> bool {
        let rows = texture.height();
        let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let padded = bytes_per_row.div_ceil(align) * align;
        let need = u64::from(padded) * u64::from(rows);
        let whole = u64::from(bytes_per_row) * u64::from(rows);
        if need == 0 || need > STAGING / 2 || self.recording() || self.device_lost() {
            return false;
        }
        let Some((buffer, at)) = self.staging_room(need) else {
            return false;
        };
        {
            use rayon::prelude::*;
            let mut view = buffer.slice(at..at + need).get_mapped_range_mut();
            let (padded, row) = (padded as usize, bytes_per_row as usize);
            let line = |(y, to): (usize, &mut [u8])| {
                if let Some(to) = to.get_mut(..row) {
                    write(y, to);
                }
            };
            if whole < 2 * COPY_EACH {
                view.chunks_exact_mut(padded).enumerate().for_each(line);
            } else {
                let view = &mut *view;
                apart(|| {
                    view.par_chunks_exact_mut(padded)
                        .enumerate()
                        .with_min_len((COPY_EACH as usize).div_ceil(row))
                        .for_each(line);
                });
            }
        }
        self.encoder("upload").copy_buffer_to_texture(
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: at,
                    bytes_per_row: Some(padded),
                    rows_per_image: Some(rows),
                },
            },
            texture.as_image_copy(),
            texture.size(),
        );
        true
    }

    pub(crate) fn staging_room(&self, need: u64) -> Option<(wgpu::Buffer, u64)> {
        {
            let mut staged = self.staged.try_borrow_mut().ok()?;
            if let Some(chunk) = staged.written.last_mut() {
                let at = chunk
                    .used
                    .next_multiple_of(u64::from(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT));
                if at + need <= chunk.buffer.size() {
                    chunk.used = at + need;
                    return Some((chunk.buffer.clone(), at));
                }
            }
        }
        let mut chunk = match self.spare_chunk(need) {
            Some(chunk) => chunk,
            None => {
                self.flush_paced();
                self.spare_chunk(need)?
            }
        };
        chunk.used = need;
        let buffer = chunk.buffer.clone();
        self.staged.try_borrow_mut().ok()?.written.push(chunk);
        Some((buffer, 0))
    }

    fn spare_chunk(&self, need: u64) -> Option<Chunk> {
        let size = need.max(CHUNK);
        {
            let mut ring = self.staging.lock().ok()?;
            if let Some(i) = ring.spare.iter().position(|c| c.buffer.size() >= need) {
                return Some(ring.spare.swap_remove(i));
            }
            while ring.bytes + size > STAGING {
                let small = ring.spare.pop()?;
                ring.bytes = ring.bytes.saturating_sub(small.buffer.size());
            }
            ring.bytes += size;
        }
        let held = self.ledger.try_reserve(lumit_budget::Tier::Ram, size);
        let chunk = held.map(|held| Chunk {
            buffer: self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("upload-staging"),
                size,
                usage: wgpu::BufferUsages::MAP_WRITE | wgpu::BufferUsages::COPY_SRC,
                mapped_at_creation: true,
            }),
            used: 0,
            _held: held,
        });
        if chunk.is_none() {
            if let Ok(mut ring) = self.staging.lock() {
                ring.bytes = ring.bytes.saturating_sub(size);
            }
        }
        chunk
    }

    pub(crate) fn unmap_staging(&self) {
        let Ok(mut staged) = self.staged.try_borrow_mut() else {
            return;
        };
        let written = std::mem::take(&mut staged.written);
        for chunk in &written {
            chunk.buffer.unmap();
        }
        staged.sent.extend(written);
    }

    pub(crate) fn return_staging(&self) {
        if !self.frame.try_borrow().is_ok_and(|f| f.is_none()) {
            return;
        }
        let Ok(mut staged) = self.staged.try_borrow_mut() else {
            return;
        };
        for mut chunk in std::mem::take(&mut staged.sent) {
            chunk.used = 0;
            let ring = std::sync::Arc::clone(&self.staging);
            let buffer = chunk.buffer.clone();
            buffer
                .slice(..)
                .map_async(wgpu::MapMode::Write, move |done| {
                    if let Ok(mut ring) = ring.lock() {
                        match done {
                            Ok(()) => ring.spare.push(chunk),
                            Err(_) => ring.bytes = ring.bytes.saturating_sub(chunk.buffer.size()),
                        }
                    }
                });
        }
    }

    pub(crate) fn let_go_of_staging(&self) {
        if self.ledger.pressure(lumit_budget::Tier::Ram) == lumit_budget::Pressure::Easy {
            return;
        }
        self.drop_spare_staging();
    }

    fn drop_spare_staging(&self) {
        let spare = self.staging.lock().map(|mut ring| {
            let spare = std::mem::take(&mut ring.spare);
            let bytes: u64 = spare.iter().map(|c| c.buffer.size()).sum();
            ring.bytes = ring.bytes.saturating_sub(bytes);
            spare
        });
        drop(spare);
    }

    pub fn rest(&self) {
        self.settle();
        self.drop_spare_staging();
        #[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
        self.release_empty_blocks();
    }
}
