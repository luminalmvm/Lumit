//! Bounded ingress: one budget every reader of untrusted input shares.
//!
//! # In plain terms
//!
//! A project file, an imported EXR, a colour config, a roto sidecar — every one
//! of them is a stranger's bytes. None of them is *trusted*, and none of them
//! is *hostile* either; they are simply data, and the only honest stance is
//! that the numbers inside decide how much work Lumit does. A header that says
//! "this picture is 4 billion pixels wide" will be believed by any reader that
//! does not check, and the check has to happen before the allocation, not after.
//!
//! Fixing that one parser at a time does not scale and does not stay fixed: the
//! next parser arrives without the lesson. So instead of a limit per reader,
//! this crate holds **one budget type** that readers carry through their work
//! and spend as they go. When the budget runs out the read fails with a typed
//! error naming which ceiling it hit, the caller shows a calm sentence, and the
//! application is still running — which is the whole point (docs/14 §4, §5).
//!
//! A budget spends four separate things, because untrusted input has four
//! separate ways to be expensive:
//!
//! | Meter | What it stops |
//! |---|---|
//! | **bytes** | allocations — decoded pixels, decompressed payloads, strings |
//! | **items** | counts — array entries, records, nodes, channels |
//! | **depth** | recursion — nested YAML/JSON that would overflow the stack |
//! | **work** | time — loop iterations that are cheap each and ruinous in bulk |
//!
//! Bytes and items are the two that catch most things. Depth is what keeps a
//! recursive-descent parser from ending the process: a stack overflow is not a
//! catchable error in Rust, so the only defence is never to recurse that far.
//! Work is for the readers whose cost is not an allocation at all — a run-length
//! payload that decodes to nothing but takes a year doing it.
//!
//! # Using it
//!
//! ```
//! use lumit_ingress::{Budget, Limits};
//!
//! # fn demo() -> Result<(), lumit_ingress::IngressError> {
//! let mut budget = Budget::new(Limits::PROJECT_FILE);
//!
//! // Before allocating, say how big it is going to be.
//! let pixels = lumit_ingress::checked_area(1920, 1080)?;
//! budget.take_bytes(pixels.saturating_mul(4))?;
//! let frame = vec![0u8; 1920 * 1080 * 4];
//!
//! // Before recursing, go through `nested` so the depth is counted.
//! budget.nested(|budget| budget.take_items(1))?;
//! # let _ = frame;
//! # Ok(())
//! # }
//! # demo().unwrap();
//! ```
//!
//! # Thread role
//!
//! Plain data, `Send` and `Sync`, holding no locks and doing no IO except the
//! two capped file readers below. A [`Budget`] is threaded by `&mut` through
//! one reader's work; sharing one across threads is deliberately not offered,
//! because two readers racing on one meter would make a refusal depend on
//! scheduling, and refusals that depend on scheduling are not reproducible
//! (docs/14 §3).

#![forbid(unsafe_code)]

pub mod files;
pub mod names;

use std::io::Read;
use std::path::{Path, PathBuf};

/// Why a bounded read stopped. Never a panic (docs/14 §4).
///
/// Every variant names the ceiling it hit and the number that hit it, because
/// "the file is too big" is not an actionable sentence and "this project's
/// media index claims 9,000,000 entries, and the limit is 1,000,000" is.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum IngressError {
    #[error("this file would need {needed} bytes of memory, and the limit is {limit}")]
    Bytes { needed: u64, limit: u64 },

    #[error("this file holds more items than Lumit reads ({needed}, limit {limit})")]
    Items { needed: u64, limit: u64 },

    /// A picture wider or taller than the reader will take. Its own variant
    /// rather than [`Self::Bytes`] because the number is pixels on a side, and
    /// a sentence about "bytes of memory" for it names the wrong fault.
    #[error("this picture is {needed} pixels on a side, and Lumit reads up to {limit}")]
    Dimension { needed: u64, limit: u64 },

    /// The nesting ceiling. Hit before the stack is, which is the point.
    #[error("this file nests deeper than Lumit reads (limit {limit})")]
    Depth { limit: u32 },

    #[error("reading this file would take more work than Lumit allows (limit {limit})")]
    Work { limit: u64 },

    /// Arithmetic on sizes taken from the file did not fit. A header claiming
    /// 65535 × 65535 × 32 channels overflows before it allocates, and this is
    /// what that overflow becomes instead of a wrap or a panic.
    #[error("the sizes in this file do not make sense together")]
    Overflow,

    #[error("{path} is larger than Lumit reads ({size} bytes, limit {limit})")]
    FileTooLarge {
        path: PathBuf,
        size: u64,
        limit: u64,
    },

    /// The file could not be read at all. Kept as a string because the caller
    /// wraps this in its own crate's error and prints it, and `std::io::Error`
    /// is neither `Clone` nor `PartialEq`.
    #[error("{path} could not be read: {reason}")]
    Io { path: PathBuf, reason: String },
}

impl IngressError {
    /// The stable id this refusal crosses the bridge under
    /// (docs/17 "Display text crosses the bridge in English").
    ///
    /// The wrapping crate's own error carries this through, so a frontend
    /// sentence can be written once for "too big" rather than once per parser.
    #[must_use]
    pub fn key(&self) -> &'static str {
        match self {
            IngressError::Bytes { .. } => "ingress_bytes",
            IngressError::Items { .. } => "ingress_items",
            IngressError::Dimension { .. } => "ingress_dimension",
            IngressError::Depth { .. } => "ingress_depth",
            IngressError::Work { .. } => "ingress_work",
            IngressError::Overflow => "ingress_overflow",
            IngressError::FileTooLarge { .. } => "ingress_file_too_large",
            IngressError::Io { .. } => "ingress_io",
        }
    }
}

pub type Result<T> = std::result::Result<T, IngressError>;

/// The four ceilings a [`Budget`] enforces.
///
/// The named constants below are the ones Lumit's own readers use. They are
/// deliberately generous — an honest file should never meet one — and the
/// reasoning for each sits beside it, because a limit whose number nobody can
/// justify is a limit somebody will raise the first time it fires.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    pub bytes: u64,
    pub items: u64,
    pub depth: u32,
    pub work: u64,
}

impl Limits {
    /// A project file's structured contents: the `.lum` container's JSON, its
    /// journal, its presets and collections.
    ///
    /// 512 MiB is past any real project — the pixels live in the media files,
    /// not in here — and a million items is more layers, keyframes and
    /// properties than a timeline can hold and still be edited.
    pub const PROJECT_FILE: Limits = Limits {
        bytes: 512 << 20,
        items: 1_000_000,
        depth: 64,
        work: 64_000_000,
    };

    /// A colour config and the tables it points at.
    ///
    /// The largest configs in circulation (ACES Studio) are a few megabytes of
    /// YAML; 64 MiB leaves room for one that ships its tables inline. The depth
    /// is low because OCIO's grammar is flat — a transform group inside a
    /// colour space inside the config is three, and sixteen is already absurd.
    pub const COLOUR_CONFIG: Limits = Limits {
        bytes: 64 << 20,
        items: 2_000_000,
        depth: 32,
        work: 16_000_000,
    };

    /// One imported picture: an EXR, a still, a sidecar's decoded matte.
    ///
    /// Sized for the **reader's peak**, not the raster: a 16K RGBA float frame
    /// is 2.1 GiB, and the EXR reader holds the decoder's own copy of it and
    /// the interleaved result at once, so it is charged twice. 5 GiB admits
    /// that frame — the largest single raster this application has any
    /// business decoding in one piece — with a little to spare, and refuses
    /// anything a step larger.
    pub const IMAGE: Limits = Limits {
        bytes: 5 << 30,
        items: 4096,
        depth: 8,
        work: 1 << 32,
    };

    /// A 3D model with its geometry and pictures. A heavy scene with every
    /// picture at 4K decodes to a few gigabytes; 6 GiB admits it and stops a
    /// file that claims a mesh larger than any graphics card holds.
    pub const MODEL: Limits = Limits {
        bytes: if usize::BITS > 32 { 6 << 30 } else { 2 << 30 },
        items: 1_000_000,
        depth: 64,
        work: 1 << 32,
    };

    pub const SIDECAR: Limits = Limits {
        bytes: 1 << 30,
        items: 1_000_000,
        depth: 16,
        work: 1 << 30,
    };

    /// A budget that refuses nothing, for tests and for readers whose input is
    /// Lumit's own freshly written bytes rather than a stranger's.
    pub const UNLIMITED: Limits = Limits {
        bytes: u64::MAX,
        items: u64::MAX,
        depth: u32::MAX,
        work: u64::MAX,
    };
}

/// A running tally of what one read has spent, and what it has left.
///
/// Threaded by `&mut` through a reader's call tree. Spending is monotonic:
/// nothing is ever given back except the depth a [`Budget::nested`] scope
/// borrowed, which is returned when the scope ends.
#[derive(Debug, Clone)]
pub struct Budget {
    limits: Limits,
    bytes: u64,
    items: u64,
    work: u64,
    depth: u32,
}

impl Budget {
    #[must_use]
    pub fn new(limits: Limits) -> Self {
        Budget {
            limits,
            bytes: 0,
            items: 0,
            work: 0,
            depth: 0,
        }
    }

    #[must_use]
    pub fn unlimited() -> Self {
        Budget::new(Limits::UNLIMITED)
    }

    #[must_use]
    pub fn limits(&self) -> Limits {
        self.limits
    }

    #[must_use]
    pub fn spent_bytes(&self) -> u64 {
        self.bytes
    }

    #[must_use]
    pub fn spent_items(&self) -> u64 {
        self.items
    }

    #[must_use]
    pub fn spent_work(&self) -> u64 {
        self.work
    }

    #[must_use]
    pub fn depth(&self) -> u32 {
        self.depth
    }

    /// Whether `extra` further levels would fit, without entering them.
    ///
    /// For the reader that is about to graft a subtree it already holds — a
    /// YAML alias expanding somewhere deeper than it was declared — where the
    /// depth arrives all at once rather than one recursive call at a time.
    pub fn check_depth(&self, extra: u32) -> Result<()> {
        let total = self
            .depth
            .checked_add(extra)
            .ok_or(IngressError::Overflow)?;
        if total > self.limits.depth {
            return Err(IngressError::Depth {
                limit: self.limits.depth,
            });
        }
        Ok(())
    }

    #[must_use]
    pub fn bytes_remaining(&self) -> u64 {
        self.limits.bytes.saturating_sub(self.bytes)
    }

    /// Charge `n` bytes of allocation. Call this **before** the allocation,
    /// with the number the file asked for — charging afterwards is charging
    /// after the machine has already swapped itself to death.
    pub fn take_bytes(&mut self, n: u64) -> Result<()> {
        let next = self.bytes.checked_add(n).ok_or(IngressError::Overflow)?;
        if next > self.limits.bytes {
            return Err(IngressError::Bytes {
                needed: next,
                limit: self.limits.bytes,
            });
        }
        self.bytes = next;
        Ok(())
    }

    pub fn take_items(&mut self, n: u64) -> Result<()> {
        let next = self.items.checked_add(n).ok_or(IngressError::Overflow)?;
        if next > self.limits.items {
            return Err(IngressError::Items {
                needed: next,
                limit: self.limits.items,
            });
        }
        self.items = next;
        Ok(())
    }

    pub fn take_work(&mut self, n: u64) -> Result<()> {
        let next = self.work.checked_add(n).ok_or(IngressError::Overflow)?;
        if next > self.limits.work {
            return Err(IngressError::Work {
                limit: self.limits.work,
            });
        }
        self.work = next;
        Ok(())
    }

    /// Charge one item and one level of nesting for the duration of `f`.
    ///
    /// This is how a recursive reader stays off the stack's limit: every
    /// recursive call goes through here, so the depth is counted whether the
    /// author remembered to count it or not, and it is given back when the
    /// scope ends whether `f` succeeded or not.
    ///
    /// Generic over the closure's error so a parser keeps returning its own
    /// crate's error type rather than having to translate at every call.
    ///
    /// ```
    /// # use lumit_ingress::{Budget, Limits, IngressError};
    /// let mut budget = Budget::new(Limits { depth: 2, ..Limits::UNLIMITED });
    /// let deep = budget.nested(|b| b.nested(|b| b.nested(|_| Ok::<_, IngressError>(()))));
    /// assert!(matches!(deep, Err(IngressError::Depth { .. })));
    /// // The scopes that unwound gave their depth back.
    /// assert!(budget.nested(|_| Ok::<_, IngressError>(())).is_ok());
    /// ```
    pub fn nested<T, E>(
        &mut self,
        f: impl FnOnce(&mut Self) -> std::result::Result<T, E>,
    ) -> std::result::Result<T, E>
    where
        E: From<IngressError>,
    {
        if self.depth >= self.limits.depth {
            return Err(IngressError::Depth {
                limit: self.limits.depth,
            }
            .into());
        }
        self.take_items(1)?;
        self.depth = self.depth.saturating_add(1);
        let out = f(self);
        self.depth = self.depth.saturating_sub(1);
        out
    }

    /// Charge the bytes a `Vec<T>` of `count` elements will occupy, then build
    /// it with that capacity reserved.
    ///
    /// The pairing is the point: a reader that says `Vec::with_capacity(n)` with
    /// an `n` out of a file has already lost, and a reader that calls this has
    /// the check and the allocation in one place where neither can be forgotten.
    pub fn vec_with_capacity<T>(&mut self, count: usize) -> Result<Vec<T>> {
        let bytes = u64::try_from(count)
            .map_err(|_| IngressError::Overflow)?
            .checked_mul(
                u64::try_from(std::mem::size_of::<T>()).map_err(|_| IngressError::Overflow)?,
            )
            .ok_or(IngressError::Overflow)?;
        self.take_bytes(bytes)?;
        Ok(Vec::with_capacity(count))
    }
}

/// `width × height`, refusing rather than wrapping.
///
/// The one multiplication every image reader does, and the one every image
/// reader gets wrong: `65_536 * 65_536` fits in a `u64` but not in a 32-bit
/// `usize`, and `u32::MAX * u32::MAX` fits in neither.
pub fn checked_area(width: u64, height: u64) -> Result<u64> {
    width.checked_mul(height).ok_or(IngressError::Overflow)
}

/// `width × height × channels × bytes_per_sample`, refusing rather than wrapping.
///
/// What a raster actually costs, worked out in `u64` so the answer is the true
/// one even on a machine where it could not be allocated.
pub fn checked_raster_bytes(
    width: u64,
    height: u64,
    channels: u64,
    bytes_per_sample: u64,
) -> Result<u64> {
    checked_area(width, height)?
        .checked_mul(channels)
        .and_then(|n| n.checked_mul(bytes_per_sample))
        .ok_or(IngressError::Overflow)
}

/// A `u64` count out of a file, as a `usize` this machine can index with.
///
/// Refuses instead of truncating: on a 32-bit target a count of 5 billion is
/// not 705 million, it is a file this machine cannot read.
pub fn checked_usize(n: u64) -> Result<usize> {
    usize::try_from(n).map_err(|_| IngressError::Overflow)
}

/// Read a whole file, refusing one longer than `limit` without reading it all.
///
/// `std::fs::read` sizes its buffer from the file's own metadata and then reads
/// until end of file, which is two separate ways to be told how much memory to
/// use by whoever wrote the path. This checks the metadata first *and* stops
/// reading at the ceiling, so a file that lies about its length — a pipe, a
/// `/proc` entry, a file being appended to while it is read — is refused rather
/// than believed.
pub fn read_capped(path: &Path, limit: u64) -> Result<Vec<u8>> {
    let io = |e: std::io::Error| IngressError::Io {
        path: path.to_path_buf(),
        reason: e.to_string(),
    };
    let file = files::open(path).map_err(io)?;
    // The declared length is a hint for sizing, never a promise about content.
    let declared = files::len(path).map_err(io)?;
    if declared > limit {
        return Err(IngressError::FileTooLarge {
            path: path.to_path_buf(),
            size: declared,
            limit,
        });
    }
    // One byte past the ceiling, so a file that grew between the metadata read
    // and here is caught by having produced it rather than by being trusted.
    let ceiling = limit.saturating_add(1);
    let mut buf = Vec::with_capacity(checked_usize(declared.min(limit))?);
    file.take(ceiling).read_to_end(&mut buf).map_err(io)?;
    if u64::try_from(buf.len()).map_err(|_| IngressError::Overflow)? > limit {
        return Err(IngressError::FileTooLarge {
            path: path.to_path_buf(),
            size: ceiling,
            limit,
        });
    }
    Ok(buf)
}

/// [`read_capped`], as text.
///
/// Invalid UTF-8 is an IO-shaped refusal rather than a separate variant: for
/// every caller here the answer is the same sentence, "that file could not be
/// read".
pub fn read_to_string_capped(path: &Path, limit: u64) -> Result<String> {
    let bytes = read_capped(path, limit)?;
    String::from_utf8(bytes).map_err(|_| IngressError::Io {
        path: path.to_path_buf(),
        reason: "the file is not valid UTF-8 text".to_string(),
    })
}

#[must_use]
pub fn unescape(uri: &str) -> String {
    let bytes = uri.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = bytes
            .get(i + 1..i + 3)
            .and_then(|h| std::str::from_utf8(h).ok())
            .and_then(|h| u8::from_str_radix(h, 16).ok());
        match (bytes[i], hex) {
            (b'%', Some(b)) => {
                out.push(b);
                i += 3;
            }
            (b, _) => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8(out).unwrap_or_else(|_| uri.to_string())
}

const DEEPEST_XML: u32 = 256;

pub fn check_xml_depth(text: &str) -> Result<()> {
    let mut depth = 0u32;
    let mut left = text;
    while let Some(at) = left.find('<') {
        left = &left[at..];
        let hidden = [("<!--", "-->"), ("<![CDATA[", "]]>"), ("<?", "?>")];
        let within = |(start, end)| Some((left.strip_prefix(start)?, end));
        if let Some((inside, end)) = hidden.into_iter().find_map(within) {
            left = inside.split_once(end).map_or("", |(_, rest)| rest);
            continue;
        }
        let mut quote = None;
        let end = left.bytes().position(|b| {
            match quote {
                Some(open) if open == b => quote = None,
                None if b == b'"' || b == b'\'' => quote = Some(b),
                _ => {}
            }
            b == b'>' && quote.is_none()
        });
        let (tag, rest) = left.split_at(end.unwrap_or(left.len()));
        if tag.starts_with("</") {
            depth = depth.saturating_sub(1);
        } else if !tag.ends_with('/') {
            depth += 1;
            if depth > DEEPEST_XML {
                return Err(IngressError::Depth { limit: DEEPEST_XML });
            }
        }
        left = rest;
    }
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn bytes_refuse_past_the_ceiling_and_name_both_numbers() {
        let mut b = Budget::new(Limits {
            bytes: 100,
            ..Limits::UNLIMITED
        });
        b.take_bytes(60).unwrap();
        let err = b.take_bytes(60).unwrap_err();
        assert_eq!(
            err,
            IngressError::Bytes {
                needed: 120,
                limit: 100
            }
        );
        assert_eq!(b.spent_bytes(), 60);
        assert_eq!(b.bytes_remaining(), 40);
    }

    #[test]
    fn nesting_costs_an_item_so_a_wide_shallow_bomb_is_caught_too() {
        let mut b = Budget::new(Limits {
            items: 4,
            ..Limits::UNLIMITED
        });
        for _ in 0..4 {
            b.nested(|_| Ok::<_, IngressError>(())).unwrap();
        }
        assert!(matches!(
            b.nested(|_| Ok::<_, IngressError>(())),
            Err(IngressError::Items { .. })
        ));
    }

    #[test]
    fn vec_with_capacity_charges_the_element_size_not_the_count() {
        let mut b = Budget::new(Limits {
            bytes: 64,
            ..Limits::UNLIMITED
        });
        let v = b.vec_with_capacity::<f32>(16).unwrap();
        assert!(v.capacity() >= 16);
        assert_eq!(b.spent_bytes(), 64);
        assert!(b.vec_with_capacity::<f32>(1).is_err());
    }

    #[test]
    fn a_file_longer_than_the_ceiling_is_refused() {
        let dir = std::env::temp_dir().join("lumit-ingress-cap-test");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("big.bin");
        std::fs::write(&path, vec![7u8; 4096]).unwrap();

        assert!(matches!(
            read_capped(&path, 100),
            Err(IngressError::FileTooLarge {
                size: 4096,
                limit: 100,
                ..
            })
        ));
        assert_eq!(read_capped(&path, 4096).unwrap().len(), 4096);
        assert!(matches!(
            read_capped(&path, 4095),
            Err(IngressError::FileTooLarge { .. })
        ));
        std::fs::remove_file(&path).ok();
    }
}
