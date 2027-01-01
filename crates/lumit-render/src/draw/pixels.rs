use lumit_core::shape::surface::{Image, Spans};
use std::sync::{Arc, OnceLock, Weak};

#[derive(Clone)]
pub(crate) enum Raster {
    Bytes(Arc<Vec<u8>>),
    Spans(Arc<Spans>),
}

pub(crate) enum WeakRaster {
    Bytes(Weak<Vec<u8>>),
    Spans(Weak<Spans>),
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

    pub(crate) fn address(&self) -> u128 {
        match self {
            Self::Bytes(b) => Arc::as_ptr(b) as usize as u128,
            Self::Spans(s) => Arc::as_ptr(s) as usize as u128,
        }
    }

    pub(crate) fn downgrade(&self) -> WeakRaster {
        match self {
            Self::Bytes(b) => WeakRaster::Bytes(Arc::downgrade(b)),
            Self::Spans(s) => WeakRaster::Spans(Arc::downgrade(s)),
        }
    }
}

impl WeakRaster {
    pub(crate) fn address(&self) -> u128 {
        match self {
            Self::Bytes(b) => b.as_ptr() as usize as u128,
            Self::Spans(s) => s.as_ptr() as usize as u128,
        }
    }

    pub(crate) fn upgrade(&self) -> Option<Raster> {
        match self {
            Self::Bytes(b) => b.upgrade().map(Raster::Bytes),
            Self::Spans(s) => s.upgrade().map(Raster::Spans),
        }
    }

    pub(crate) fn is(&self, raster: &Raster) -> bool {
        match (self, raster) {
            (Self::Bytes(held), Raster::Bytes(b)) => std::ptr::eq(held.as_ptr(), Arc::as_ptr(b)),
            (Self::Spans(held), Raster::Spans(s)) => std::ptr::eq(held.as_ptr(), Arc::as_ptr(s)),
            _ => false,
        }
    }

    pub(crate) fn alive(&self) -> bool {
        match self {
            Self::Bytes(b) => b.strong_count() > 0,
            Self::Spans(s) => s.strong_count() > 0,
        }
    }
}

type MakePixels = Box<dyn Fn() -> Raster + Send + Sync>;

#[derive(Clone)]
pub struct PicturePixels(Arc<Later>, [u32; 2]);

pub(crate) struct Later {
    raster: OnceLock<Raster>,
    expanded: OnceLock<Arc<Vec<u8>>>,
    name: Option<u128>,
    make: Option<MakePixels>,
}

impl Later {
    fn made(&self) -> Raster {
        let empty = || Raster::Bytes(Arc::default());
        self.make.as_ref().map_or_else(empty, |make| make())
    }
}

impl Default for PicturePixels {
    fn default() -> Self {
        Arc::new(Vec::new()).into()
    }
}

impl PicturePixels {
    pub(crate) fn generated(name: u128, ready: Option<Raster>, make: MakePixels) -> Self {
        let later = Later {
            raster: ready.map_or_else(OnceLock::new, OnceLock::from),
            expanded: OnceLock::new(),
            name: Some(name),
            make: Some(make),
        };
        Self(Arc::new(later), [0; 2])
    }

    pub(crate) fn same_raster(&self, other: &Self) -> bool {
        if Arc::ptr_eq(&self.0, &other.0) {
            return true;
        }
        match (self.0.name, other.0.name) {
            (None, None) => Arc::ptr_eq(self, other) || (self.len() <= 16 && **self == **other),
            (a, b) => a == b,
        }
    }

    pub(crate) fn raster(&self) -> &Raster {
        self.0.raster.get_or_init(|| self.0.made())
    }

    pub(crate) fn made(&self) -> Option<&Raster> {
        self.0.raster.get()
    }

    pub(crate) fn transient(&self) -> Raster {
        self.made().map_or_else(|| self.0.made(), Raster::clone)
    }

    pub(crate) fn name(&self) -> Option<u128> {
        self.0.name
    }

    pub(crate) fn into_bytes(self) -> Arc<Vec<u8>> {
        Arc::clone(&self)
    }

    pub(crate) fn downgrade(&self) -> Weak<Later> {
        Arc::downgrade(&self.0)
    }

    pub(crate) fn upgrade(held: &Weak<Later>) -> Option<Self> {
        held.upgrade().map(|later| Self(later, [0; 2]))
    }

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

impl From<Arc<Vec<u8>>> for PicturePixels {
    fn from(bytes: Arc<Vec<u8>>) -> Self {
        let later = Later {
            raster: Raster::Bytes(bytes).into(),
            expanded: OnceLock::new(),
            name: None,
            make: None,
        };
        Self(Arc::new(later), [0; 2])
    }
}

impl std::ops::Deref for PicturePixels {
    type Target = Arc<Vec<u8>>;
    fn deref(&self) -> &Self::Target {
        match self.raster() {
            Raster::Bytes(b) => b,
            spans @ Raster::Spans(_) => self.0.expanded.get_or_init(|| spans.bytes()),
        }
    }
}
