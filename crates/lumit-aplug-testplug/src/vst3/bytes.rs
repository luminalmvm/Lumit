//! Reading and writing a host's stream, and filling its fixed-size text.

use std::ffi::{c_char, c_void};

use vst3::ComRef;
use vst3::Steinberg::Vst::TChar;
use vst3::Steinberg::{kInvalidArgument, kResultOk, tresult, IBStream, IBStreamTrait};

pub(super) fn read_all(stream: &ComRef<'_, IBStream>) -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut chunk = [0u8; 256];
    loop {
        let mut got = 0i32;
        // SAFETY: the stream's own function, with a buffer writable for its own
        // length and a live count.
        let ok = unsafe {
            stream.read(
                chunk.as_mut_ptr().cast::<c_void>(),
                i32::try_from(chunk.len()).unwrap_or(0),
                &mut got,
            )
        };
        if ok != kResultOk || got <= 0 {
            return bytes;
        }
        let Some(read) = chunk.get(..got as usize) else {
            return bytes;
        };
        bytes.extend_from_slice(read);
    }
}

pub(super) fn write_all(stream: &ComRef<'_, IBStream>, bytes: &[u8]) -> tresult {
    let mut sent = 0usize;
    while sent < bytes.len() {
        let Some(rest) = bytes.get(sent..) else {
            return kInvalidArgument;
        };
        let mut wrote = 0i32;
        // SAFETY: the stream's own function, with a live slice and a live count.
        let ok = unsafe {
            stream.write(
                rest.as_ptr().cast::<c_void>().cast_mut(),
                i32::try_from(rest.len()).unwrap_or(i32::MAX),
                &mut wrote,
            )
        };
        if ok != kResultOk || wrote <= 0 {
            return kInvalidArgument;
        }
        sent = sent.saturating_add(wrote as usize);
    }
    kResultOk
}

pub(super) fn trim(text: &'static [u8]) -> &'static [u8] {
    text.strip_suffix(b"\0").unwrap_or(text)
}

pub(super) fn fill(dst: &mut [c_char], text: &[u8]) {
    for (slot, byte) in dst.iter_mut().zip(text.iter()) {
        *slot = *byte as c_char;
    }
    let cut = text.len().min(dst.len().saturating_sub(1));
    if let Some(slot) = dst.get_mut(cut) {
        *slot = 0;
    }
}

pub(super) fn wide(dst: &mut [TChar], text: &str) {
    let mut written = 0;
    for (slot, unit) in dst.iter_mut().zip(text.encode_utf16()) {
        *slot = unit;
        written += 1;
    }
    if let Some(slot) = dst.get_mut(written.min(dst.len().saturating_sub(1))) {
        *slot = 0;
    }
}
