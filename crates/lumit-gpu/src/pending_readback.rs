use crate::{GpuContext, GpuError, MappedReadback, PendingReadback};
use std::sync::mpsc::{RecvTimeoutError, TryRecvError};

const LONGEST_ANSWER: std::time::Duration = std::time::Duration::from_secs(10);

impl PendingReadback {
    pub fn take_mapped(&mut self, ctx: &GpuContext) -> Option<Result<MappedReadback, GpuError>> {
        if self.taken {
            return None;
        }
        match self.done.try_recv() {
            Err(TryRecvError::Empty) => None,
            answer => Some(self.took(ctx, answer.ok())),
        }
    }

    pub(crate) fn answered(&mut self, ctx: &GpuContext) -> Result<MappedReadback, GpuError> {
        ctx.readable()?;
        match self.done.recv_timeout(LONGEST_ANSWER) {
            Err(RecvTimeoutError::Timeout) => {
                Err(GpuError::Readback("read-back never finished".into()))
            }
            answer => self.took(ctx, answer.ok()),
        }
    }

    fn took(
        &mut self,
        ctx: &GpuContext,
        answer: Option<Result<(), wgpu::BufferAsyncError>>,
    ) -> Result<MappedReadback, GpuError> {
        self.taken = true;
        answer
            .ok_or_else(|| GpuError::Readback("mapping abandoned".into()))?
            .map_err(|e| GpuError::Readback(e.to_string()))?;
        ctx.readable()?;
        Ok(MappedReadback {
            buffer: self.buffer.clone(),
            width: self.width,
            height: self.height,
            padded: self.padded,
        })
    }
}

impl MappedReadback {
    pub fn copy(self) -> Result<Vec<u8>, GpuError> {
        let data = self.buffer.slice(..).get_mapped_range();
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
