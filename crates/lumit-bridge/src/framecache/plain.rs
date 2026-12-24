use super::HeldFrame;
use std::sync::{Arc, Mutex, Weak};

type Last = (Weak<Vec<u8>>, Arc<Vec<u8>>);

static LAST: Mutex<Option<Last>> = Mutex::new(None);

pub(super) fn of(held: &HeldFrame) -> Option<Arc<Vec<u8>>> {
    if lumit_cache::pack::is_plain(&held.bytes, held.width, held.height)
        && !lumit_cache::pack::is_whole(&held.bytes, held.width, held.height)
    {
        return Some(held.bytes.clone());
    }
    let mut last = LAST.lock().unwrap_or_else(|p| p.into_inner());
    if let Some((packed, plain)) = &*last {
        if packed
            .upgrade()
            .is_some_and(|p| Arc::ptr_eq(&p, &held.bytes))
        {
            return Some(plain.clone());
        }
    }
    let plain = Arc::new(lumit_cache::pack::unpack(
        &held.bytes,
        held.width,
        held.height,
    )?);
    *last = Some((Arc::downgrade(&held.bytes), plain.clone()));
    Some(plain)
}

pub(super) fn rgba(held: &HeldFrame) -> Option<Vec<u8>> {
    let mut bytes = of(held)?.as_ref().clone();
    if held.bgra {
        for px in bytes.chunks_exact_mut(4) {
            px.swap(0, 2);
        }
    }
    Some(bytes)
}

pub(super) fn forget() {
    *LAST.lock().unwrap_or_else(|p| p.into_inner()) = None;
}
