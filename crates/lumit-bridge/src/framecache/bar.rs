use std::sync::Mutex;

/// Build a strip byte from a storage state (`0`..=`4`) and a preview
/// divisor (`1`..=`4`, or `0` for nothing held). The one place the two
/// nibbles are put together — see the module docs for what they mean.
pub(crate) const fn pack(storage: u8, divisor: u8) -> u8 {
    (divisor << 4) | (storage & 0x0F)
}

/// The storage state out of a strip byte. Its twin — the divisor — is
/// `byte >> 4`.
///
/// Test-only: the strip crosses whole and the bar's painter splits it, so
/// neither half has a reader in Rust. It stays because the split is what
/// the packing is proved against.
#[cfg(test)]
pub(crate) const fn storage_of(byte: u8) -> u8 {
    byte & 0x0F
}

/// What the bar last asked to draw: composition, frame count and preview
/// scale in thousandths.
static WANTED: Mutex<Option<(uuid::Uuid, u64, u16)>> = Mutex::new(None);
/// The strips the worker has published, newest first. A handful of slots
/// rather than one: the interface may draw a bar for more than one
/// composition or scale in a session (a comp switch, a Viewer resize), and a
/// single slot would make the two knock each other out — each paint would
/// find the other's strip and read blank.
static PUBLISHED: Mutex<Vec<(uuid::Uuid, u16, Vec<u8>)>> = Mutex::new(Vec::new());

/// How many strips are kept. Four is two compositions at two scales; a
/// 4000-frame strip is 4 kB, so the whole store is measured in kilobytes.
const SLOTS: usize = 4;

pub(crate) fn want(comp: uuid::Uuid, frames: u64, scale_q: u16) {
    let mut guard = WANTED.lock().unwrap_or_else(|p| p.into_inner());
    *guard = Some((comp, frames, scale_q));
}

pub(crate) fn wanted() -> Option<(uuid::Uuid, u64, u16)> {
    let guard = WANTED.lock().unwrap_or_else(|p| p.into_inner());
    *guard
}

pub(crate) fn publish(comp: uuid::Uuid, scale_q: u16, tiers: Vec<u8>) {
    let mut guard = PUBLISHED.lock().unwrap_or_else(|p| p.into_inner());
    guard.retain(|(held, scale, _)| !(*held == comp && *scale == scale_q));
    guard.insert(0, (comp, scale_q, tiers));
    guard.truncate(SLOTS);
}

/// The **storage states** for `comp` at `scale_q` — the low nibble of each
/// strip byte, `0`..=`4` — padded or trimmed to `frames`.
///
/// All zeros when the worker has not published this composition at this
/// scale yet — the honest answer, and one the next worker turn corrects.
///
/// Test-only since both nibbles crossed the seam: the bar reads
/// [`read_packed`] and splits them itself, so nothing in the shipped
/// library still asks for the storage half alone. It stays because it is
/// what the masking is proved against.
#[cfg(test)]
pub(crate) fn read(comp: uuid::Uuid, frames: u64, scale_q: u16) -> Vec<u8> {
    let mut out = read_packed(comp, frames, scale_q);
    for byte in &mut out {
        *byte = storage_of(*byte);
    }
    out
}

/// The whole strip for `comp` at `scale_q`, both nibbles per frame (see the
/// module docs), padded or trimmed to `frames`.
pub(crate) fn read_packed(comp: uuid::Uuid, frames: u64, scale_q: u16) -> Vec<u8> {
    want(comp, frames, scale_q);
    let frames = frames as usize;
    let guard = PUBLISHED.lock().unwrap_or_else(|p| p.into_inner());
    let mut out = vec![0u8; frames];
    if let Some((_, _, tiers)) = guard
        .iter()
        .find(|(held, scale, _)| *held == comp && *scale == scale_q)
    {
        let n = tiers.len().min(frames);
        out[..n].copy_from_slice(&tiers[..n]);
    }
    out
}

/// Forget every published strip — after a Clear cache, so the bar does not
/// keep drawing frames that have just been thrown away until the worker's
/// next turn.
pub(crate) fn invalidate() {
    let mut guard = PUBLISHED.lock().unwrap_or_else(|p| p.into_inner());
    guard.clear();
}
