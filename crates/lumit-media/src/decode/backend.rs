use std::sync::atomic::{AtomicU64, AtomicU8, Ordering};
use std::sync::OnceLock;
use web_time::Instant;

#[repr(u8)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Decoder {
    #[default]
    Automatic,
    Vulkan,
    Nvdec,
    Direct3d11,
    Vaapi,
    VideoToolbox,
    Software,
}

const ORDER: &[Decoder] = &[
    #[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
    Decoder::Vulkan,
    #[cfg(any(windows, target_os = "linux"))]
    Decoder::Nvdec,
    #[cfg(windows)]
    Decoder::Direct3d11,
    #[cfg(target_os = "linux")]
    Decoder::Vaapi,
    #[cfg(target_os = "macos")]
    Decoder::VideoToolbox,
    Decoder::Software,
];

static PREFERENCE: AtomicU8 = AtomicU8::new(0);
static LAST_FRAME: [AtomicU64; Decoder::Software as usize + 1] =
    [const { AtomicU64::new(0) }; Decoder::Software as usize + 1];

fn now_ms() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    1 + START.get_or_init(Instant::now).elapsed().as_millis() as u64
}

pub fn preference() -> Decoder {
    let code = PREFERENCE.load(Ordering::Relaxed);
    ORDER
        .iter()
        .copied()
        .find(|&d| d as u8 == code)
        .unwrap_or_default()
}

pub fn select(mode: Decoder) {
    if PREFERENCE.swap(mode as u8, Ordering::Relaxed) != mode as u8 {
        for last in &LAST_FRAME {
            last.store(0, Ordering::Relaxed);
        }
    }
}

impl Decoder {
    pub fn available(self, vendor: Option<u32>) -> bool {
        match self {
            Self::Automatic => true,
            Self::Nvdec if vendor.is_some_and(|id| id != 0x10de) => false,
            _ => ORDER.contains(&self),
        }
    }

    pub fn allows(self, decoder: Self) -> bool {
        self == Self::Automatic || self == decoder || decoder == Self::Software
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn candidates(self, after: Self) -> impl Iterator<Item = Self> {
        ORDER
            .iter()
            .copied()
            .filter(move |&d| (d as u8) > after as u8 && self.allows(d))
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn record(self) {
        LAST_FRAME[self as usize].store(now_ms(), Ordering::Relaxed);
    }

    pub fn active(self) -> bool {
        let last = LAST_FRAME[self as usize].load(Ordering::Relaxed);
        last != 0 && now_ms().saturating_sub(last) < 1500
    }
}
