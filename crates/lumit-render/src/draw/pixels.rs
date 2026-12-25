use lumit_core::shape::surface::{Image, Spans};
use std::sync::{Arc, LazyLock, OnceLock};

#[derive(Clone)]
pub(crate) enum Raster {
    Bytes(Arc<Vec<u8>>),
    Spans(Arc<Spans>),
}

impl From<Image> for Raster {
    fn from(image: Image) -> Self {
        match image {
            Image::Pixels(v) => Self::Bytes(Arc::new(v)),
            Image::Spans(s) => Self::Spans(Arc::new(s)),
        }
    }
}

impl Raster {
    pub(crate) fn size(&self) -> usize {
        match self {
            Self::Bytes(b) => b.len(),
            Self::Spans(s) => std::mem::size_of_val(s.runs()),
        }
    }

    pub(crate) fn bytes(&self) -> Arc<Vec<u8>> {
        match self {
            Self::Bytes(b) => Arc::clone(b),
            Self::Spans(s) => Arc::new(s.expand()),
        }
    }
}

type MakePixels = Box<dyn FnOnce() -> Raster + Send + Sync>;

pub struct PicturePixels(PictureData, [u32; 2]);

enum PictureData {
    Ready(Arc<Vec<u8>>),
    Generated {
        key: u128,
        raster: LazyLock<Raster, MakePixels>,
        expanded: OnceLock<Arc<Vec<u8>>>,
    },
}

impl Default for PicturePixels {
    fn default() -> Self {
        Self(PictureData::Ready(Arc::default()), [0; 2])
    }
}

impl PicturePixels {
    pub(crate) fn same_raster(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (PictureData::Ready(a), PictureData::Ready(b)) => {
                Arc::ptr_eq(a, b) || (a.len() <= 16 && a == b)
            }
            (PictureData::Generated { key: a, .. }, PictureData::Generated { key: b, .. }) => {
                a == b
            }
            _ => false,
        }
    }

    pub(crate) fn prepare(&self) {
        if let PictureData::Generated { raster, .. } = &self.0 {
            LazyLock::force(raster);
        }
    }
    pub(crate) fn generated(key: u128, make: MakePixels) -> Self {
        Self(
            PictureData::Generated {
                key,
                raster: LazyLock::new(make),
                expanded: OnceLock::new(),
            },
            [0; 2],
        )
    }
    pub(crate) fn name(&self) -> Option<u128> {
        match &self.0 {
            PictureData::Ready(_) => None,
            PictureData::Generated { key, .. } => Some(*key),
        }
    }
    pub(crate) fn spans(&self) -> Option<&[[u32; 4]]> {
        if let PictureData::Generated { raster, .. } = &self.0 {
            if let Raster::Spans(s) = LazyLock::force(raster) {
                return Some(s.runs());
            }
        }
        None
    }
    pub(crate) fn into_bytes(self) -> Arc<Vec<u8>> {
        match self.0 {
            PictureData::Ready(bytes) => bytes,
            PictureData::Generated {
                raster, expanded, ..
            } => expanded.into_inner().unwrap_or_else(|| raster.bytes()),
        }
    }
}

impl From<Arc<Vec<u8>>> for PicturePixels {
    fn from(bytes: Arc<Vec<u8>>) -> Self {
        Self(PictureData::Ready(bytes), [0; 2])
    }
}

impl std::ops::Deref for PicturePixels {
    type Target = Arc<Vec<u8>>;
    fn deref(&self) -> &Self::Target {
        match &self.0 {
            PictureData::Ready(bytes) => bytes,
            PictureData::Generated {
                raster, expanded, ..
            } => match LazyLock::force(raster) {
                Raster::Bytes(b) => b,
                Raster::Spans(s) => expanded.get_or_init(|| Arc::new(s.expand())),
            },
        }
    }
}

impl PicturePixels {
    pub(crate) fn with_margin(self, margin: [u32; 2]) -> Self {
        Self(self.0, margin)
    }
    pub(crate) fn margin(&self) -> [u32; 2] {
        self.1
    }
    pub(crate) fn dimensions(&self, (w, h): (u32, u32)) -> (u32, u32) {
        (w + 2 * self.1[0], h + 2 * self.1[1])
    }
}
