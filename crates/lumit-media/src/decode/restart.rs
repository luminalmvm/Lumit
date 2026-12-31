use super::hw::{device_type, HwKind};
use super::{open_codec_ctx, VideoDecoder};
use crate::MediaError;
use rsmpeg::avcodec::AVPacket;
use rsmpeg::avutil::{AVBufferRef, AVHWDeviceContext};
use rsmpeg::ffi;

impl VideoDecoder {
    pub(super) fn reopen(
        &mut self,
        kind: Option<HwKind>,
        single_frame: bool,
    ) -> Result<(), MediaError> {
        let (par, codec) = self
            .input
            .streams()
            .iter()
            .find(|s| s.index == self.stream_index)
            .map(|s| (s.codecpar().clone(), crate::alpha::decoder(s)))
            .ok_or(MediaError::NoStreams)?;
        let codec = codec.ok_or_else(|| MediaError::Ffmpeg("no decoder for codec".into()))?;
        (self.decoder, self.device) = open_codec_ctx(&codec, &par, kind, single_frame)?;
        self.next_sequential = None;
        self.last = None;
        self.reference_packet = None;
        self.spare.clear();
        self.hardware = false;
        Ok(())
    }

    pub(super) fn restart_on(&mut self, packet: &AVPacket) -> Result<(), MediaError> {
        if !std::mem::take(&mut self.damage.jumped)
            || self.decoder.codec_id != ffi::AV_CODEC_ID_H264
            || device_type(&self.decoder) != Some(ffi::AV_HWDEVICE_TYPE_VULKAN)
        {
            return Ok(());
        }
        let (par, codec) = (self.input.streams().iter())
            .find(|s| s.index == self.stream_index)
            .map(|s| (s.codecpar().clone(), crate::alpha::decoder(s)))
            .ok_or(MediaError::NoStreams)?;
        // SAFETY: both pointers hold as many bytes as their sizes say for as
        // long as `par` and `packet` live, and neither is read when null.
        #[allow(unsafe_code)]
        let whole = unsafe {
            clears_references(
                bytes(par.extradata, par.extradata_size),
                bytes(packet.data, packet.size),
            )
        };
        if whole {
            return Ok(());
        }
        let codec = codec.ok_or_else(|| MediaError::Ffmpeg("no decoder for codec".into()))?;
        let mut device = AVHWDeviceContext::alloc(ffi::AV_HWDEVICE_TYPE_VULKAN);
        // SAFETY: the open decoder holds a device, which `device_type` just read,
        // and the new reference is owned here alone.
        #[allow(unsafe_code)]
        let held = unsafe {
            std::ptr::NonNull::new(ffi::av_buffer_ref(self.decoder.hw_device_ctx))
                .map(|held| AVBufferRef::from_raw(held))
        };
        *device = held.ok_or_else(|| MediaError::Ffmpeg("no memory for a decoder".into()))?;
        let kind = if self.keep_surface {
            HwKind::Vulkan(&device)
        } else {
            HwKind::Readback(Some(&device))
        };
        (self.decoder, self.device) = open_codec_ctx(&codec, &par, Some(kind), false)?;
        Ok(())
    }
}

#[allow(unsafe_code)]
unsafe fn bytes<'a>(data: *const u8, size: i32) -> &'a [u8] {
    match usize::try_from(size) {
        Ok(size) if !data.is_null() => unsafe { std::slice::from_raw_parts(data, size) },
        _ => &[],
    }
}

fn clears_references(header: &[u8], packet: &[u8]) -> bool {
    let instant = |unit: Option<&u8>| unit.is_some_and(|byte| byte & 0x1f == 5);
    let (Some(1), Some(sizes)) = (header.first(), header.get(4)) else {
        return (packet.windows(4)).any(|at| at[..3] == [0, 0, 1] && instant(at.last()));
    };
    let wide = usize::from(sizes & 3) + 1;
    let mut rest = packet;
    while let Some((size, unit)) = rest.split_at_checked(wide) {
        if instant(unit.first()) {
            return true;
        }
        let size = size
            .iter()
            .fold(0, |sum, byte| sum << 8 | usize::from(*byte));
        rest = unit.get(size..).unwrap_or_default();
    }
    false
}

#[cfg(test)]
mod tests {
    use super::clears_references;

    #[test]
    fn only_a_full_keyframe_clears_the_references() {
        let sized = [1, 100, 0, 31, 0xff];
        let (full, open) = ([0, 0, 0, 2, 0x65, 9], [0, 0, 0, 2, 0x41, 9]);
        let notes = [0, 0, 0, 3, 0x06, 5, 5];
        assert!(clears_references(&sized, &[&notes[..], &full].concat()));
        assert!(!clears_references(&sized, &[&notes[..], &open].concat()));
        assert!(!clears_references(&sized, &[0, 0, 0, 200, 0x41]));
        let marked = |unit| [0, 0, 0, 1, 0x06, 5, 0, 0, 1, unit, 9];
        assert!(clears_references(&[], &marked(0x65)));
        assert!(!clears_references(&[], &marked(0x41)));
    }
}
