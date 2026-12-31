//! A simulation baked to disk: the state every [`KEEP_EVERY`](super::KEEP_EVERY)
//! frames, in files named by the walk, in the folder the project caches its
//! frames in, so a heavy sim opens without simulating. A baked state is only
//! ever a shortcut, like a kept one.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use lumit_core::fx::phys::emit_plan::{Births, Walk};
use lumit_core::fx::phys::timeline::Clock;
use lumit_core::fx::points::stepped::sim::{physics, Ledger};
use lumit_core::model::Document;
use lumit_core::planes::dressed;
use uuid::Uuid;

use super::{colliders, frame_on, hand_over, start_from, walk_name, Live, Source, KEEP_EVERY};
use crate::track::{AnalysisError, Progress, Requested};

const FOLDER: &str = "sim";

const MAGIC: &[u8; 8] = b"LUMSIM02";
const HEAD: usize = 8 * 7;

const MAGIC_PHYS: &[u8; 8] = b"LUMSIM02";
const HEAD_PHYS: usize = 8 + 8 + 8 + 8 + 8 + 8;

/// The most a baked state says it unpacks to: millions of particles, or smoke at
/// the finest grid there is.
const MOST: usize = 1 << 30;

/// The most one bake writes, in bytes. Past it the bake stops where it got to.
const MOST_ON_DISK: u64 = 64 << 30;

static ROOT: Mutex<Option<PathBuf>> = Mutex::new(None);

#[cfg(feature = "test-fixtures")]
pub static READS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

pub fn set_root(cache_root: Option<PathBuf>) {
    if let Ok(mut root) = ROOT.lock() {
        *root = cache_root.map(|r| r.join(FOLDER));
    }
}

pub(super) fn root() -> Option<PathBuf> {
    ROOT.lock()
        .ok()
        .and_then(|r| r.clone())
        .or_else(|| Some(lumit_project::cache_dir()?.join(FOLDER)))
}

pub(super) fn hex(name: &[u8; 32]) -> String {
    name.iter().map(|b| format!("{b:02x}")).collect()
}

fn walk_dir(root: &Path, effect: Uuid, name: &[u8; 32]) -> PathBuf {
    root.join(effect.to_string()).join(hex(name))
}

pub(super) fn baked_dir(effect: Uuid, name: &[u8; 32]) -> Option<PathBuf> {
    Some(walk_dir(&root()?, effect, name))
}

fn baked_frames(effect: Uuid, name: &[u8; 32]) -> Option<(PathBuf, Vec<i64>)> {
    let dir = walk_dir(&root()?, effect, name);
    let listed = lumit_ingress::files::list(&dir).ok()?;
    let mut frames: Vec<i64> = listed
        .iter()
        .filter_map(|(file, _)| file.strip_suffix(".sim")?.parse().ok())
        .collect();
    frames.sort_unstable();
    (!frames.is_empty()).then_some((dir, frames))
}

pub(super) struct Baked {
    pub ledger: Ledger,
    pub bytes: Vec<u8>,
}

fn pack(ledger: &Ledger, bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(HEAD + bytes.len() / 2);
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&ledger.frame.to_le_bytes());
    out.extend_from_slice(&ledger.carry.to_le_bytes());
    out.extend_from_slice(&ledger.births.to_le_bytes());
    out.extend_from_slice(&u64::from(ledger.high).to_le_bytes());
    out.extend_from_slice(&ledger.life.to_le_bytes());
    out.extend_from_slice(&ledger.turns.to_le_bytes());
    out.extend_from_slice(&lz4_flex::compress_prepend_size(bytes));
    out
}

pub(super) fn pack_phys(walk: &Walk, bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(HEAD_PHYS + bytes.len() / 2);
    out.extend_from_slice(MAGIC_PHYS);
    out.extend_from_slice(&walk.clock.frame.to_le_bytes());
    out.extend_from_slice(&walk.clock.time.to_le_bytes());
    out.extend_from_slice(&walk.births.carry.to_le_bytes());
    out.extend_from_slice(&walk.births.serial.to_le_bytes());
    out.extend_from_slice(&u64::from(walk.bound).to_le_bytes());
    out.extend_from_slice(&lz4_flex::compress_prepend_size(bytes));
    out
}

fn body(file: &[u8], magic: &[u8; 8], head: usize, most: usize) -> Option<Vec<u8>> {
    if file.get(..8)? != magic {
        return None;
    }
    let body = file.get(head..)?;
    let announced = u32::from_le_bytes(body.get(..4)?.try_into().ok()?);
    if announced as usize > most {
        return None;
    }
    lz4_flex::decompress_size_prepended(body).ok()
}

fn word(file: &[u8], at: usize) -> Option<[u8; 8]> {
    file.get(at..at + 8)?.try_into().ok()
}

/// The inverse. The size the file announces is checked before anything is
/// allocated for it, since the file's number is not this program's.
fn unpack(file: &[u8]) -> Option<Baked> {
    let bytes = body(file, MAGIC, HEAD, MOST)?;
    Some(Baked {
        ledger: Ledger {
            frame: i64::from_le_bytes(word(file, 8)?),
            carry: f64::from_le_bytes(word(file, 16)?),
            births: u64::from_le_bytes(word(file, 24)?),
            high: u64::from_le_bytes(word(file, 32)?) != 0,
            life: f64::from_le_bytes(word(file, 40)?),
            turns: f64::from_le_bytes(word(file, 48)?),
        },
        bytes,
    })
}

pub(super) fn unpack_phys(file: &[u8], most: u64) -> Option<(Walk, Vec<u8>)> {
    let bytes = body(file, MAGIC_PHYS, HEAD_PHYS, usize::try_from(most).ok()?)?;
    let walk = Walk {
        clock: Clock {
            frame: i64::from_le_bytes(word(file, 8)?),
            time: f64::from_le_bytes(word(file, 16)?),
        },
        births: Births {
            carry: f64::from_le_bytes(word(file, 24)?),
            serial: u64::from_le_bytes(word(file, 32)?),
        },
        bound: u32::try_from(u64::from_le_bytes(word(file, 40)?)).ok()?,
    };
    Some((walk, bytes))
}

fn nearest_file(effect: Uuid, name: &[u8; 32], frame: i64, after: Option<i64>) -> Option<Vec<u8>> {
    let (dir, frames) = baked_frames(effect, name)?;
    let at = frames
        .iter()
        .rev()
        .find(|f| **f <= frame && after.is_none_or(|a| **f > a))?;
    let read = lumit_ingress::files::read(&dir.join(format!("{at}.sim"))).ok()?;
    #[cfg(feature = "test-fixtures")]
    READS.fetch_add(1, Ordering::Relaxed);
    Some(read)
}

pub(super) fn nearest(
    effect: Uuid,
    name: &[u8; 32],
    frame: i64,
    after: Option<i64>,
) -> Option<Baked> {
    unpack(&nearest_file(effect, name, frame, after)?)
}

pub(super) fn nearest_phys(
    effect: Uuid,
    name: &[u8; 32],
    frame: i64,
    after: Option<i64>,
    most: u64,
) -> Option<(Walk, Vec<u8>)> {
    unpack_phys(&nearest_file(effect, name, frame, after)?, most)
}

/// The frames of the walk a layer shows from its in point to its out point, as
/// `first..end`. Under a Retime that is the furthest it reads each way.
pub(super) fn frames_shown(src: &Source<'_>) -> (i64, i64) {
    let rate = src.comp.frame_rate;
    let (from, to) = (
        rate.frame_at(src.layer.in_point),
        rate.frame_at(src.layer.out_point),
    );
    let shown = |f: i64| {
        let tc = rate.time_of_frame(f).map_or(0.0, |t| t.0.to_f64());
        let lt = tc - src.layer.start_offset.0.to_f64();
        src.layer.source_time_at(lt) / src.dt
    };
    let (mut first, mut end) = (f64::INFINITY, f64::NEG_INFINITY);
    let span = to.saturating_sub(from).max(0);
    let every = if src.layer.retime.is_some() {
        1
    } else {
        span.max(1)
    };
    let mut f = from;
    while f <= to {
        let at = shown(f);
        first = first.min(at);
        end = end.max(at);
        f += every;
    }
    if !(first.is_finite() && end.is_finite()) {
        return (0, 0);
    }
    (first.floor().max(0.0) as i64, (end.ceil() as i64).max(0))
}

#[must_use]
pub fn status(doc: &Arc<Document>, comp: Uuid, layer: Uuid, effect: Uuid) -> Option<(u32, u32)> {
    let doc = &dressed::around(doc, comp, effect);
    let c = doc.comp(comp)?;
    let l = c.layers.iter().find(|l| l.id == layer)?;
    let e = l.effects.iter().find(|e| e.id == effect)?;
    let src = Source::find(doc, comp, layer, effect, lumit_core::fx::drivers::NO_CLONE)?;
    let physical = lumit_core::fx::points::stepped::sim::wanted(e);
    let name = if e.effect.match_name == lumit_core::fx::effects::smoke::MATCH_NAME {
        lumit_core::fx::effects::smoke::definition(doc, c, l, e)
    } else if physical {
        super::phys::name_of(&src)
    } else {
        walk_name(&crate::trails::carriage(
            doc,
            c,
            l,
            e,
            lumit_core::fx::drivers::NO_CLONE,
            [0.0; 2],
        ))
    };
    let (_, frames) = baked_frames(effect, &name)?;
    let (first, end) = frames_shown(&src);
    let reached = (*frames.last()? + KEEP_EVERY).min(end);
    Some((
        u32::try_from((reached - first).max(0)).unwrap_or(u32::MAX),
        u32::try_from((end - first).max(0)).unwrap_or(u32::MAX),
    ))
}

pub fn press(doc: Arc<Document>, comp: Uuid, layer: Uuid, effect: Uuid) -> Requested {
    let doc = dressed::around(&doc, comp, effect);
    let named = |doc: &Document, wants: &dyn Fn(&lumit_core::model::EffectInstance) -> bool| {
        doc.comp(comp).is_some_and(|c| {
            c.layers
                .iter()
                .filter(|l| l.id == layer)
                .flat_map(|l| &l.effects)
                .any(|e| e.id == effect && wants(e))
        })
    };
    let smoky = named(&doc, &|e| {
        e.effect.match_name == lumit_core::fx::effects::smoke::MATCH_NAME
    });
    let physical = named(&doc, &lumit_core::fx::points::stepped::sim::wanted);
    let simulates = smoky || physical;
    if !simulates {
        return crate::track::request_bake(doc, comp, layer, effect);
    }
    let systems: Vec<Uuid> = doc
        .comp(comp)
        .and_then(|c| c.layers.iter().find(|l| l.id == layer))
        .map(|l| {
            let part_of = lumit_core::fx::effects::particulate::systems::part_of;
            l.effects
                .iter()
                .filter(|e| e.id == effect || part_of(e) == Some(effect))
                .filter_map(|e| {
                    Source::find(&doc, comp, layer, e.id, lumit_core::fx::drivers::NO_CLONE)
                })
                .filter(super::phys::bakes)
                .map(|s| s.inst.id)
                .collect()
        })
        .unwrap_or_default();
    if physical && systems.is_empty() {
        crate::track::finish(effect, Some(Progress::Failed(AnalysisError::Unreadable)));
        return Requested::Refused;
    }
    crate::track::start(effect, move |cancel| {
        let step = |step| crate::track::report(effect, step);
        let walked = if smoky {
            super::smoke::bake_walk(&doc, comp, layer, effect, cancel, &step)
        } else if physical {
            systems
                .iter()
                .try_for_each(|id| super::phys::bake_walk(&doc, comp, layer, *id, cancel, &step))
        } else {
            walk(&doc, comp, layer, effect, cancel, &step)
        };
        let outcome = match walked {
            Ok(()) => Progress::Done,
            Err(AnalysisError::Cancelled) => Progress::Cancelled,
            Err(e) => Progress::Failed(e),
        };
        crate::track::finish(effect, Some(outcome));
    })
}

/// A clean folder for `name`'s bake. One effect has one bake, so the last one goes.
pub(super) fn start_dir(effect: Uuid, name: &[u8; 32]) -> Option<PathBuf> {
    let root = root()?;
    let _ = lumit_ingress::files::remove_dir_all(&root.join(effect.to_string()));
    let dir = walk_dir(&root, effect, name);
    lumit_ingress::files::create_dir_all(&dir).ok()?;
    Some(dir)
}

#[derive(Default)]
pub(super) struct Writer {
    written: u64,
}

impl Writer {
    /// The state `bytes`, as of `ledger`, in `dir`. `true` once the bake has
    /// written all it may, which it stops at.
    pub(super) fn write(
        &mut self,
        dir: &Path,
        ledger: &Ledger,
        bytes: &[u8],
    ) -> Result<bool, AnalysisError> {
        self.put(dir, ledger.frame, &pack(ledger, bytes))
    }

    pub(super) fn write_phys(
        &mut self,
        dir: &Path,
        walk: &Walk,
        bytes: &[u8],
    ) -> Result<bool, AnalysisError> {
        self.put(dir, walk.clock.frame, &pack_phys(walk, bytes))
    }

    fn put(&mut self, dir: &Path, frame: i64, packed: &[u8]) -> Result<bool, AnalysisError> {
        let file = dir.join(format!("{frame}.sim"));
        lumit_ingress::files::write(&file, packed).map_err(|_| AnalysisError::Unreadable)?;
        self.written += packed.len() as u64;
        Ok(self.written > MOST_ON_DISK)
    }
}

/// Working buffers for a walk, with none born, reserved before they are made.
/// A card with no room lets its kept states go first, and a walk goes on after a
/// refusal, since it only slows down and never changes what it makes.
pub(super) fn fresh(fx: &lumit_gpu::fx::FxEngine, ctx: &lumit_gpu::GpuContext, cap: u32) -> Live {
    use lumit_budget::Tier;
    let bytes = lumit_gpu::fx::particulate_sim::work_bytes(cap);
    let held = ctx.ledger().reserve(Tier::Vram, bytes).ok().or_else(|| {
        super::clear_kept_on(ctx);
        ctx.ledger().reserve(Tier::Vram, bytes).ok()
    });
    let work = fx.sim_work(ctx, cap);
    fx.sim_clear(ctx, &work);
    Live {
        work: Arc::new(work),
        ledger: Ledger {
            frame: i64::MAX,
            ..Ledger::default()
        },
        between: None,
        colliders: colliders::Models::default(),
        _held: held,
    }
}

fn walk(
    doc: &Arc<Document>,
    comp: Uuid,
    layer: Uuid,
    effect: Uuid,
    cancel: &AtomicBool,
    report: &dyn Fn(Progress),
) -> Result<(), AnalysisError> {
    let src = Source::find(doc, comp, layer, effect, lumit_core::fx::drivers::NO_CLONE)
        .ok_or(AnalysisError::Unreadable)?;
    let (first, end) = frames_shown(&src);
    if end <= first {
        return Err(AnalysisError::NoFrames);
    }
    let total = (end - first) as usize;
    report(Progress::Tracking { done: 0, total });
    let _kept = super::DropAfterCard;
    let ctx = lumit_gpu::GpuContext::headless().map_err(|_| AnalysisError::Unreadable)?;
    let fx = lumit_gpu::fx::FxEngine::new(&ctx);
    let carriage = crate::trails::carriage(
        doc,
        src.comp,
        src.layer,
        src.inst,
        lumit_core::fx::drivers::NO_CLONE,
        [0.0; 2],
    );
    let name = walk_name(&carriage);
    let dir = start_dir(effect, &name).ok_or(AnalysisError::Unreadable)?;

    let start = src.inputs(0.0).ok_or(AnalysisError::Unreadable)?;
    let cap = start.rows.points().cap;
    let mut live = fresh(&fx, &ctx, cap);
    start_from(&fx, &ctx, &src, &name, &mut live, 0, 0).ok_or(AnalysisError::Unreadable)?;
    let mut now = start;
    let mut writer = Writer::default();
    let mut work = 0u64;
    while live.ledger.frame < end {
        if cancel.load(Ordering::Relaxed) {
            return Err(AnalysisError::Cancelled);
        }
        report(Progress::Tracking {
            done: (live.ledger.frame - first).max(0) as usize,
            total,
        });
        now = frame_on(&fx, &ctx, &src, &mut live, &now).ok_or(AnalysisError::Unreadable)?;
        hand_over(
            &ctx,
            &mut work,
            u64::from(cap) * u64::from(physics(&now.rows).steps),
        );
        let frame = live.ledger.frame;
        if frame % KEEP_EVERY == 0 && frame + KEEP_EVERY > first {
            let bytes = fx
                .sim_read(&ctx, &live.work)
                .ok_or(AnalysisError::Unreadable)?;
            if writer.write(&dir, &live.ledger, &bytes)? {
                break;
            }
        }
    }
    report(Progress::Tracking { done: total, total });
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn a_baked_state_reads_back() {
        let ledger = Ledger {
            frame: 16,
            carry: 0.25,
            births: 4096,
            high: true,
            life: 0.5,
            turns: 3.25,
        };
        let bytes: Vec<u8> = (0..4096u32).flat_map(|v| v.to_le_bytes()).collect();
        let file = pack(&ledger, &bytes);
        let back = unpack(&file).unwrap();
        assert_eq!(back.ledger, ledger);
        assert_eq!(back.bytes, bytes);
        assert!(unpack_phys(&file, u64::MAX).is_none());
        let mut lying = file;
        lying[HEAD..HEAD + 4].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(unpack(&lying).is_none());

        let walk = Walk {
            clock: Clock {
                frame: -6,
                time: -0.2083,
            },
            births: Births {
                carry: 0.75,
                serial: 9000,
            },
            bound: 1024,
        };
        let file = pack_phys(&walk, &bytes);
        let most = bytes.len() as u64;
        assert!(unpack_phys(&file, most - 1).is_none());
        assert_eq!(unpack_phys(&file, most), Some((walk, bytes)));
        assert!(unpack(&file).is_none());
    }
}
