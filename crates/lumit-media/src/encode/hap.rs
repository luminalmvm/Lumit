use super::VideoCodec;
#[cfg(not(target_arch = "wasm32"))]
use super::VideoSettings;
use std::ffi::CStr;

#[cfg(not(target_arch = "wasm32"))]
const ONE_CHUNK: u64 = 1920 * 1088;

impl VideoCodec {
    pub(super) fn hap_format(self) -> Option<&'static CStr> {
        match self {
            VideoCodec::Hap => Some(c"hap"),
            VideoCodec::HapAlpha => Some(c"hap_alpha"),
            VideoCodec::HapQ => Some(c"hap_q"),
            _ => None,
        }
    }

    pub fn any_size(self) -> bool {
        self.hap_format().is_some()
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl VideoSettings {
    pub(super) fn coded_size(&self) -> (u32, u32) {
        if self.codec == VideoCodec::CineForm {
            let coded = self.width.checked_next_multiple_of(16);
            return (coded.unwrap_or(self.width), self.height);
        }
        if !self.codec.any_size() {
            return (self.width, self.height);
        }
        let coded = |side: u32| side.checked_next_multiple_of(4).unwrap_or(side);
        (coded(self.width), coded(self.height))
    }

    pub(super) fn hap_chunks(&self) -> &'static CStr {
        if u64::from(self.width) * u64::from(self.height) > ONE_CHUNK {
            c"4"
        } else {
            c"1"
        }
    }
}
