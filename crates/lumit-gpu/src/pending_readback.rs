use crate::{GpuContext, GpuError, MappedReadback, PendingReadback};

impl PendingReadback {
    pub fn take_mapped(&mut self, ctx: &GpuContext) -> Option<Result<MappedReadback, GpuError>> {
        if self.taken {
            return None;
        }
        match self.done.try_recv() {
            Ok(Ok(())) => {}
            Ok(Err(e)) => {
                self.taken = true;
                return Some(Err(GpuError::Readback(e.to_string())));
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => return None,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.taken = true;
                return Some(Err(GpuError::Readback("mapping abandoned".into())));
            }
        }
        self.taken = true;
        if let Err(e) = ctx.readable() {
            return Some(Err(e));
        }
        Some(Ok(MappedReadback {
            buffer: self.buffer.clone(),
            width: self.width,
            height: self.height,
            padded: self.padded,
        }))
    }
}

impl MappedReadback {
    pub fn copy(self) -> Result<Vec<u8>, GpuError> {
        let data = self.buffer.slice(..).get_mapped_range();
        if self.padded == 0 {
            let used = data.get(12..16).and_then(|b| b.try_into().ok());
            return used
                .and_then(|b| {
                    lumit_cache::pack::packed_bytes(self.width, self.height, u32::from_le_bytes(b))
                })
                .and_then(|end| data.get(..end))
                .map(<[u8]>::to_vec)
                .ok_or_else(|| GpuError::Readback("short packed read-back".into()));
        }
        let row = self.width as usize * 4;
        let height = self.height as usize;
        let padded = self.padded as usize;
        if row == padded {
            return data
                .get(..row * height)
                .map(<[u8]>::to_vec)
                .ok_or_else(|| GpuError::Readback("short read-back buffer".into()));
        }
        let mut out = Vec::with_capacity(row * height);
        for r in 0..height {
            let start = r * padded;
            let bytes = data
                .get(start..start + row)
                .ok_or_else(|| GpuError::Readback("short read-back buffer".into()))?;
            out.extend_from_slice(bytes);
        }
        Ok(out)
    }
}

impl Drop for MappedReadback {
    fn drop(&mut self) {
        self.buffer.unmap();
    }
}
