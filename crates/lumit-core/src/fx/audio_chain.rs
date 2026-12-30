//! The layer's **audio insert chain**: sound in, sound out, one plugin at a
//! time (docs/impl/audio-plugins.md §2 and §3).
//!
//! # In plain terms
//!
//! An audio plugin is an entry in the layer's ordinary effect stack — "the
//! stack is the rack", there is no separate FX list. The *chain* is the
//! audio-typed subset of that stack, in stack order, and it sits **ahead of
//! Volume and Pan**: a fade must fade the processed sound, or riding the fader
//! down through a compressor would change the compression amount mid-fade and
//! audibly pump.
//!
//! This module is the part of that with no opinion about CLAP, VST3, brokers or
//! documents: given a run of interleaved stereo samples and a list of live
//! processors, it hands back the processed run. Everything it knows is
//! arithmetic and one trait call per block, so every rule here is a plain
//! deterministic test.
//!
//! # The three rules worth reading before changing anything
//!
//! **Blocks are a fact about the layer, not about the playhead.** A chain
//! always processes from its own first sample in [`AUDIO_BLOCK_FRAMES`]-frame
//! blocks, so two runs of the same input produce identical output and the
//! export is the preview's own arithmetic rather than a second opinion
//! (docs/09 §8).
//!
//! **A dying plugin costs one block.** [`AudioProcessor::process`] answering
//! `false` — a crash, a missed deadline, a plugin the user switched off — ships
//! that block **dry**: the chain's input, unchanged. In a montage the music
//! continuing slightly wrong beats a hole in it.
//!
//! **A splice gets a ramp.** A dry block spliced straight into wet sound clicks,
//! which is worse than either. So each edge of a dry stretch is crossfaded over
//! [`AUDIO_SPLICE_FRAMES`] on the wet side of the boundary — by the time the dry
//! block starts the signal is already dry, and it is already wet again by the
//! time the next processed block does. The fade is **linear**, not equal power:
//! see [`splice`] for why the note's word is the wrong law here.
//!
//! # Latency and tail
//!
//! A plugin that looks ahead answers back late. Because a chain is rendered
//! whole rather than pulled a block at a time, compensating is free: the run is
//! given the chain's summed latency in extra silent frames at the end so the
//! delayed sound actually comes out, and the caller places the processed sound
//! that many frames **earlier** so the wet lands where the dry did. A
//! lookahead limiter then just works.
//!
//! A **tail** is the other direction: what an effect keeps making after its
//! input stops, a reverb's decay or an echo's repeats
//! ([`AudioProcessor::tail`]). The run is given those frames of silence too,
//! and the caller places whatever length came back, so the decay simply runs
//! on past the clip's out point and sums with what follows, as a crossfade
//! does. Both sum across a chain.

use std::sync::Arc;

use super::params::ParamId;

/// Frames in one block — fixed at 512 (~10.7 ms at the session's 48 kHz), the
/// same control rate the Volume envelope already uses.
pub const AUDIO_BLOCK_FRAMES: usize = 512;

pub const AUDIO_CHANNELS: usize = 2;

pub const AUDIO_BLOCK_SAMPLES: usize = AUDIO_BLOCK_FRAMES * AUDIO_CHANNELS;

/// The splice ramp either side of a dry stretch: 5 ms at 48 kHz.
pub const AUDIO_SPLICE_FRAMES: usize = 240;

pub type AudioAnalysis = Arc<dyn std::any::Any + Send + Sync>;

const RING_STEP_BLOCKS: usize = 188;
pub const RING_BLOCKS: usize = RING_STEP_BLOCKS * 15;
pub const SETTLE_FRAMES: usize = 4096;
const SETTLED: f32 = 1e-6;
const RING_QUIET: f64 = 1e-5;
const RING_FALL: f64 = 0.95;

/// One live audio effect the mixer can play sound through.
///
/// Implemented by the plugin host (`lumit-aplug`'s brokered CLAP instance
/// today, VST3's the same way in AP4) and by whatever a test wants to stand in
/// its place. Nothing in this crate knows which.
///
/// **Never called with a lock held, and never from a rebuild path**: a block
/// may block on somebody else's code in somebody else's process.
pub trait AudioProcessor: Send + Sync {
    fn editor_is_open(&self) -> bool {
        false
    }

    fn process_with_sidechain(
        &self,
        input: &[f32],
        _sidechain: Option<&[f32]>,
        output: &mut [f32],
        values: &[(ParamId, f64)],
        steady: i64,
    ) -> bool {
        self.process(input, output, values, steady)
    }

    /// One block. `input` and `output` are [`AUDIO_BLOCK_SAMPLES`] of
    /// interleaved stereo, always **separate buffers** — in-place is where
    /// plugin bugs live.
    ///
    /// `values` is what every automated row holds at this block's first frame;
    /// the whole list is handed over every block rather than a diff, because a
    /// broker that has just restarted replayed only the values it was created
    /// with and a diff would leave it stale for ever.
    ///
    /// `steady` is the running frame count since the chain started.
    ///
    /// `false` means the block did not come back, and the caller ships it dry.
    /// Never a `Result`: there is exactly one thing to do about any reason, and
    /// the sentence for the badge is the host's own business.
    fn process(
        &self,
        input: &[f32],
        output: &mut [f32],
        values: &[(ParamId, f64)],
        steady: i64,
    ) -> bool;

    /// Frames of delay this effect adds. Nought for everything that answers in
    /// the moment, which is most things.
    fn latency(&self) -> u32 {
        0
    }

    /// Frames this effect keeps making **after** its input stops: a reverb's
    /// decay, an echo's repeats. Nought for everything that goes quiet with
    /// its input, which is most things.
    ///
    /// The run is given these frames of silence at its end so the tail
    /// actually comes out, and the caller places a run of whatever length came
    /// back, so a clip's reverb rings on past its out point and simply sums
    /// with whatever follows, as a crossfade does. Latency's opposite number:
    /// one moves the sound earlier, this one lets it finish.
    fn tail(&self) -> u32 {
        0
    }

    fn tail_at(&self, _values: &[(ParamId, f64)]) -> u32 {
        self.tail()
    }

    fn may_ring_on(&self) -> bool {
        false
    }

    fn wants_reopen(&self) -> bool {
        false
    }

    /// Whether this effect has to hear its whole input before its first
    /// block: one that learns from all of the sound it is given, such as a
    /// noise floor found over the whole clip. A rack holding one is baked
    /// whole from its first sample rather than streamed from the playhead,
    /// so the preview hears what the export writes.
    fn bakes_whole(&self) -> bool {
        false
    }

    fn can_prepare_analysis(&self) -> bool {
        false
    }

    fn prepared_analysis(
        &self,
        _input: &[f32],
        _cancel: &std::sync::atomic::AtomicBool,
    ) -> Option<AudioAnalysis> {
        None
    }

    fn use_analysis(&self, _analysis: &AudioAnalysis) -> bool {
        false
    }

    fn analysis_position(&self, _frame: i64) {}

    /// The whole of this link's input, once, before its first block.
    ///
    /// `input` is exactly what the blocks are about to be handed, end to end:
    /// interleaved stereo as it stands after the links ahead of this one, run
    /// on through the latency and tail frames. `values` is the same per-block
    /// list the blocks read, so `values[b]` belongs to block `b` and the last
    /// entry holds past the end.
    ///
    /// This is what lets a repair effect learn from all of its sound, a noise
    /// floor or a hum's drift or a room's decay, and still be deterministic:
    /// a chain always runs from its own first sample, so the same input is
    /// looked at the same way every time. Nothing to do for everything that
    /// answers in the moment, which is most things.
    fn look(&self, _input: &[f32], _values: &[Vec<(ParamId, f64)>]) {}

    fn place(&self, _origin: i64, _grid: Option<crate::markers::BeatGrid>) {}

    fn wind(&self, _frame: i64) {}

    /// The sentence the most recent refused block carried, where the host kept
    /// one — what the calm badge shows underneath its reason (AP5,
    /// docs/12 §2.3). `None` for a processor that has never refused a block,
    /// and for one with no words about it, which the badge draws as the reason
    /// alone.
    fn last_error(&self) -> Option<String> {
        None
    }
}

pub struct ChainLink {
    pub processor: Arc<dyn AudioProcessor>,
    /// `values[b]` is what block `b` is handed; the last entry holds past the
    /// end, exactly as a gain envelope's last control point does. A link whose
    /// rows are all static and unwired carries **one** entry, which is what
    /// makes an un-automated plugin cost no per-block work at all.
    pub values: Vec<Vec<(ParamId, f64)>>,
}

pub struct ChainOutput {
    /// Interleaved stereo, `frames + latency + tail` frames long: the input's
    /// own length, plus what the compensation asked for, plus what the chain
    /// keeps making after the input stops.
    pub samples: Vec<f32>,
    /// How many blocks came back dry — nought is the ordinary answer, and
    /// anything else is what badges the layer.
    pub dry_blocks: usize,
    /// The same count told per link, in chain order — which is what lets the
    /// badge land on the effect that refused rather than on the whole rack
    /// (AP5). Empty for an empty chain.
    pub dry_by_link: Vec<usize>,
    /// The chain's summed latency in frames. The caller places the processed
    /// sound this many frames earlier.
    pub latency: u32,
    /// The chain's summed tail in frames, already included in `samples`. Told
    /// separately because a caller that wants to know how far past its out
    /// point a clip now rings has nowhere else to read it.
    pub tail: u32,
}

/// Run `input` (interleaved stereo) through `chain`, in order.
///
/// An empty chain hands the input straight back, which is what keeps a layer
/// with no audio effect byte-identical to what it was before this module
/// existed.
#[must_use]
pub fn run_chain(chain: &[ChainLink], input: &[f32]) -> ChainOutput {
    let never = std::sync::atomic::AtomicBool::new(false);
    run_chain_until(chain, input, &never).unwrap_or_else(|| ChainOutput {
        samples: input.to_vec(),
        dry_blocks: 0,
        dry_by_link: vec![0; chain.len()],
        latency: 0,
        tail: 0,
    })
}

pub fn longest_tail(processor: &dyn AudioProcessor, values: &[Vec<(ParamId, f64)>]) -> u32 {
    let tails = values.iter().map(|rows| processor.tail_at(rows));
    tails.fold(processor.tail(), u32::max)
}

/// [`run_chain`], given up between blocks once `stop` is raised: `None` then,
/// and nothing of the run is kept. A long bake a newer edit has made stale
/// stops within a block of being asked.
#[must_use]
pub fn run_chain_until(
    chain: &[ChainLink],
    input: &[f32],
    stop: &std::sync::atomic::AtomicBool,
) -> Option<ChainOutput> {
    run_routed_until(chain, input, &[], stop)
}

#[must_use]
pub fn run_routed_until(
    chain: &[ChainLink],
    input: &[f32],
    sidechains: &[Option<&[f32]>],
    stop: &std::sync::atomic::AtomicBool,
) -> Option<ChainOutput> {
    let frames = input.len() / AUDIO_CHANNELS;
    let latency: u32 = chain
        .iter()
        .map(|link| link.processor.latency())
        .fold(0u32, u32::saturating_add);
    // Tails sum as latencies do: an echo into a reverb rings for both.
    let tail: u32 = chain
        .iter()
        .map(|link| longest_tail(link.processor.as_ref(), &link.values))
        .fold(0u32, u32::saturating_add);
    if chain.is_empty() || frames == 0 {
        return Some(ChainOutput {
            samples: input.to_vec(),
            dry_blocks: 0,
            dry_by_link: vec![0; chain.len()],
            latency: 0,
            tail: 0,
        });
    }

    // Denormals off for the whole loop, restored on the way out. A reverb
    // decaying into silence makes thousands of them and each can cost a
    // hundred times what an ordinary number does; the plugin host already
    // guards its own calls, and this is the same guard over the built-ins so
    // preview and export flush identically.
    let _denormals = Denormals::on();

    // The run past the input: what the compensation needs, plus what the chain
    // keeps making once the input stops. Then whole blocks, because a
    // processor cannot be asked for half a block and the last one is simply
    // silent past the end.
    let wanted = frames + latency as usize + tail as usize;
    let rings = chain.iter().any(|link| link.processor.may_ring_on());
    let settle = if rings {
        0
    } else {
        SETTLE_FRAMES.saturating_sub(tail as usize)
    };
    let blocks = (wanted + settle).div_ceil(AUDIO_BLOCK_FRAMES);
    let mut end = blocks;
    let padded = blocks * AUDIO_BLOCK_SAMPLES;

    let mut src = vec![0.0f32; padded];
    let head = (frames * AUDIO_CHANNELS).min(padded);
    src[..head].copy_from_slice(&input[..head]);
    let mut dst = vec![0.0f32; padded];
    let mut wet = Vec::with_capacity(blocks);
    let mut dry_blocks = 0usize;
    let mut dry_by_link = vec![0usize; chain.len()];

    for (li, link) in chain.iter().enumerate() {
        // A sample that is not a number, from a float file or a plugin
        // ahead, would stay in an effect's running state for the rest of the
        // run, so each link reads it as nought.
        for s in &mut src {
            if !s.is_finite() {
                *s = 0.0;
            }
        }
        link.processor.look(&src, &link.values);
        let sidechain = sidechains.get(li).copied().flatten();
        wet.clear();
        run_link(link, &src, sidechain, &mut dst, &mut wet, end, stop)?;
        if link.processor.may_ring_on() {
            end = ring_on(link, &mut src, sidechain, &mut dst, &mut wet, end, stop)?;
        }
        let dry = wet.iter().filter(|came_back| !**came_back).count();
        dry_blocks += dry;
        dry_by_link[li] += dry;
        splice(&mut dst, &src, &wet);
        std::mem::swap(&mut src, &mut dst);
    }

    let heard = if end > blocks {
        end * AUDIO_BLOCK_FRAMES
    } else {
        let after = &src[wanted * AUDIO_CHANNELS..];
        let sounding = after.iter().rposition(|s| settle > 0 && s.abs() > SETTLED);
        wanted + sounding.map_or(0, |i| i / AUDIO_CHANNELS + 1)
    };
    src.truncate(heard * AUDIO_CHANNELS);
    Some(ChainOutput {
        samples: src,
        dry_blocks,
        dry_by_link,
        latency,
        tail: tail.saturating_add((heard - wanted) as u32),
    })
}

fn run_link(
    link: &ChainLink,
    src: &[f32],
    sidechain: Option<&[f32]>,
    dst: &mut [f32],
    wet: &mut Vec<bool>,
    end: usize,
    stop: &std::sync::atomic::AtomicBool,
) -> Option<()> {
    for b in wet.len()..end {
        if stop.load(std::sync::atomic::Ordering::Relaxed) {
            return None;
        }
        let span = b * AUDIO_BLOCK_SAMPLES..(b + 1) * AUDIO_BLOCK_SAMPLES;
        let (from, to) = (src.get(span.clone())?, dst.get_mut(span)?);
        let values = link
            .values
            .get(b)
            .or_else(|| link.values.last())
            .map_or(&[][..], Vec::as_slice);
        let steady = (b * AUDIO_BLOCK_FRAMES) as i64;
        let mut tail = [0.0; AUDIO_BLOCK_SAMPLES];
        let key = sidechain.map(|samples| {
            let rest = samples.get(b * AUDIO_BLOCK_SAMPLES..).unwrap_or_default();
            rest.get(..AUDIO_BLOCK_SAMPLES).unwrap_or_else(|| {
                tail[..rest.len()].copy_from_slice(rest);
                &tail
            })
        });
        let came_back = link
            .processor
            .process_with_sidechain(from, key, to, values, steady);
        if !came_back {
            to.copy_from_slice(from);
        }
        wet.push(came_back);
    }
    Some(())
}

fn ring_on(
    link: &ChainLink,
    src: &mut Vec<f32>,
    sidechain: Option<&[f32]>,
    dst: &mut Vec<f32>,
    wet: &mut Vec<bool>,
    from: usize,
    stop: &std::sync::atomic::AtomicBool,
) -> Option<usize> {
    let mut end = from;
    let mut last = f64::INFINITY;
    'ring: while end < from + RING_BLOCKS {
        let next = end + RING_STEP_BLOCKS;
        src.resize(next * AUDIO_BLOCK_SAMPLES, 0.0);
        dst.resize(next * AUDIO_BLOCK_SAMPLES, 0.0);
        for b in end..next {
            run_link(link, src, sidechain, dst, wet, b + 1, stop)?;
            if wet.last() == Some(&false) {
                break 'ring;
            }
        }
        let level = level_of(dst.get(end * AUDIO_BLOCK_SAMPLES..)?);
        if level < RING_QUIET {
            break;
        }
        if level > last * RING_FALL {
            end = from;
            break;
        }
        last = level;
        end = next;
    }
    src.truncate(end * AUDIO_BLOCK_SAMPLES);
    dst.truncate(end * AUDIO_BLOCK_SAMPLES);
    wet.truncate(end);
    Some(end)
}

fn level_of(samples: &[f32]) -> f64 {
    let sum: f64 = samples.iter().map(|s| f64::from(*s).powi(2)).sum();
    (sum / samples.len().max(1) as f64).sqrt()
}

/// Crossfade the wet signal to and from the dry one across every edge of a dry
/// stretch, so a block that did not come back does not click.
///
/// The ramp lives on the **wet** side of each boundary: the tail of the last
/// processed block before a dry one, and the head of the first processed block
/// after it. Inside the dry stretch `out` already *is* `dry`, so there is
/// nothing there to blend.
///
/// **Linear, not equal power**, which is where this departs from
/// docs/impl/audio-plugins.md §3's word.
///
/// Equal power is the law for two *uncorrelated* signals — two different shots
/// across a dissolve, which is why [`crate::sequence`]'s clip crossfades use it.
/// These two are the **same sound** differently treated, and for a correlated
/// pair the sine/cosine weights sum to as much as √2 in the middle: a ramp that
/// exists to hide a click would put a 3 dB swell there instead. Worse, a plugin
/// that happens to be a passthrough would have its dry block *changed* by the
/// ramp around it, which is plainly not what "shipped dry" means. Linear
/// weights sum to one at every point, so an identical pair passes through
/// untouched and a different one moves smoothly.
fn splice(out: &mut [f32], dry: &[f32], wet: &[bool]) {
    for b in 1..wet.len() {
        if wet[b] == wet[b - 1] {
            continue;
        }
        let (first, rising) = if wet[b] {
            (b * AUDIO_BLOCK_FRAMES, true)
        } else {
            (b * AUDIO_BLOCK_FRAMES - AUDIO_SPLICE_FRAMES, false)
        };
        for i in 0..AUDIO_SPLICE_FRAMES {
            let x = if rising {
                i as f32 / AUDIO_SPLICE_FRAMES as f32
            } else {
                1.0 - i as f32 / AUDIO_SPLICE_FRAMES as f32
            };
            let (w, d) = (x, 1.0 - x);
            let at = (first + i) * AUDIO_CHANNELS;
            for c in 0..AUDIO_CHANNELS {
                let Some(slot) = out.get_mut(at + c) else {
                    continue;
                };
                let Some(&plain) = dry.get(at + c) else {
                    continue;
                };
                *slot = *slot * w + plain * d;
            }
        }
    }
}

/// Flush-to-zero and denormals-are-zero, for as long as this value lives.
///
/// A denormal is a number so close to zero the processor stops being fast
/// about it, and a reverb tail decaying into silence makes thousands of them:
/// the classic mystery CPU spike. Both plugin standards assume the host has set
/// these bits, so [`run_chain`] sets them once around its block loop and every
/// effect in the chain, built-in or hosted, runs under the same arithmetic.
/// The previous setting is restored on drop, so a thread that borrowed the
/// processing role gives it back exactly as it found it.
///
/// Here rather than in the plugin host because the built-ins need it too and
/// nothing in the engine may depend on `lumit-aplug`; the host uses this
/// one.
pub struct Denormals {
    /// The MXCSR word as it was, or `None` where this architecture has no such
    /// word to save. Only `Drop` reads it, and only on x86, so on Apple silicon
    /// it is a field nobody reads rather than a field nobody sets - which is
    /// what `-D warnings` sees.
    #[cfg_attr(
        not(any(target_arch = "x86", target_arch = "x86_64")),
        allow(dead_code)
    )]
    previous: Option<u32>,
}

impl Denormals {
    #[must_use]
    #[allow(unsafe_code)]
    pub fn on() -> Self {
        #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
        let previous = {
            /// MXCSR bit 15.
            const FLUSH_TO_ZERO: u32 = 0x8000;
            /// MXCSR bit 6.
            const DENORMALS_ARE_ZERO: u32 = 0x0040;
            let mut csr: u32 = 0;
            // SAFETY: `stmxcsr` writes four bytes to the address given, and
            // `csr` is a live `u32`. The instruction is SSE, which is baseline
            // on every target this crate builds for.
            unsafe { std::arch::asm!("stmxcsr [{}]", in(reg) &mut csr, options(nostack)) };
            let raised = csr | FLUSH_TO_ZERO | DENORMALS_ARE_ZERO;
            // SAFETY: `ldmxcsr` reads four bytes from the address given.
            unsafe { std::arch::asm!("ldmxcsr [{}]", in(reg) &raised, options(nostack)) };
            Some(csr)
        };
        #[cfg(not(any(target_arch = "x86", target_arch = "x86_64")))]
        let previous = None;

        Self { previous }
    }
}

impl Drop for Denormals {
    #[allow(unsafe_code)]
    fn drop(&mut self) {
        #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
        if let Some(csr) = self.previous {
            // SAFETY: as `Denormals::on`.
            unsafe { std::arch::asm!("ldmxcsr [{}]", in(reg) &csr, options(nostack)) };
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Mutex;

    struct Gain {
        row: ParamId,
        fail_on: Option<usize>,
        latency: u32,
        seen: AtomicUsize,
    }

    impl Gain {
        fn new(fail_on: Option<usize>) -> Self {
            Self {
                row: ParamId::new("p1"),
                fail_on,
                latency: 0,
                seen: AtomicUsize::new(0),
            }
        }
    }

    impl AudioProcessor for Gain {
        fn process(
            &self,
            input: &[f32],
            output: &mut [f32],
            values: &[(ParamId, f64)],
            steady: i64,
        ) -> bool {
            self.seen.fetch_add(1, Ordering::Relaxed);
            let block = steady as usize / AUDIO_BLOCK_FRAMES;
            if self.fail_on == Some(block) {
                return false;
            }
            let g = values
                .iter()
                .find(|(id, _)| *id == self.row)
                .map_or(1.0, |(_, v)| *v) as f32;
            for (o, i) in output.iter_mut().zip(input) {
                *o = i * g;
            }
            true
        }

        fn latency(&self) -> u32 {
            self.latency
        }
    }

    fn link(processor: Gain, values: Vec<Vec<(ParamId, f64)>>) -> ChainLink {
        ChainLink {
            processor: Arc::new(processor),
            values,
        }
    }

    #[test]
    fn each_block_is_handed_its_own_value_and_two_runs_agree() {
        let blocks = 4;
        let frames = AUDIO_BLOCK_FRAMES * blocks;
        let input = vec![1.0f32; frames * AUDIO_CHANNELS];
        let values: Vec<Vec<(ParamId, f64)>> = (0..blocks)
            .map(|b| vec![(ParamId::new("p1"), b as f64)])
            .collect();
        let first = run_chain(&[link(Gain::new(None), values.clone())], &input);
        let again = run_chain(&[link(Gain::new(None), values)], &input);
        assert_eq!(first.samples, again.samples, "the run is deterministic");
        for b in 0..blocks {
            let at = b * AUDIO_BLOCK_SAMPLES;
            assert!(
                (first.samples[at] - b as f32).abs() < 1e-6,
                "block {b} took the wrong value"
            );
        }
    }

    #[test]
    fn a_refused_block_ships_dry_with_a_ramp_either_side() {
        let blocks = 3;
        let frames = AUDIO_BLOCK_FRAMES * blocks;
        let input = vec![1.0f32; frames * AUDIO_CHANNELS];
        let out = run_chain(
            &[link(
                Gain::new(Some(1)),
                vec![vec![(ParamId::new("p1"), 2.0)]],
            )],
            &input,
        );
        assert_eq!(out.dry_blocks, 1);
        let dry_at = AUDIO_BLOCK_SAMPLES + AUDIO_SPLICE_FRAMES * AUDIO_CHANNELS;
        assert!((out.samples[dry_at] - 1.0).abs() < 1e-6, "the block is dry");
        assert!((out.samples[0] - 2.0).abs() < 1e-6);
        let edge = (AUDIO_BLOCK_FRAMES - 1) * AUDIO_CHANNELS;
        assert!(
            (out.samples[edge] - 1.0).abs() < 0.02,
            "the wet tail reaches the splice already dry, got {}",
            out.samples[edge]
        );
        let back = 2 * AUDIO_BLOCK_SAMPLES;
        assert!(
            (out.samples[back] - 1.0).abs() < 0.02,
            "the wet head starts at the dry level"
        );
        let settled = back + AUDIO_SPLICE_FRAMES * AUDIO_CHANNELS;
        assert!((out.samples[settled] - 2.0).abs() < 1e-6, "and reaches wet");
        let worst = out
            .samples
            .chunks_exact(AUDIO_CHANNELS)
            .zip(out.samples.chunks_exact(AUDIO_CHANNELS).skip(1))
            .map(|(a, b)| (b[0] - a[0]).abs())
            .fold(0.0f32, f32::max);
        assert!(worst < 0.02, "the splice clicks: worst step {worst}");
    }

    #[test]
    fn latency_buys_a_tail_and_is_summed_across_the_chain() {
        let frames = AUDIO_BLOCK_FRAMES;
        let input = vec![1.0f32; frames * AUDIO_CHANNELS];
        let mut a = Gain::new(None);
        a.latency = 100;
        let mut b = Gain::new(None);
        b.latency = 44;
        let out = run_chain(
            &[
                link(a, vec![vec![(ParamId::new("p1"), 1.0)]]),
                link(b, vec![vec![(ParamId::new("p1"), 1.0)]]),
            ],
            &input,
        );
        assert_eq!(out.latency, 144);
        assert_eq!(
            out.samples.len(),
            (frames + 144) * AUDIO_CHANNELS,
            "the run is long enough for the delayed tail to come out"
        );
    }

    #[test]
    fn a_tail_runs_the_chain_on_past_the_input() {
        struct Echo {
            held: Mutex<Vec<f32>>,
        }
        impl AudioProcessor for Echo {
            fn process(
                &self,
                input: &[f32],
                output: &mut [f32],
                _values: &[(ParamId, f64)],
                _steady: i64,
            ) -> bool {
                let Ok(mut held) = self.held.lock() else {
                    return false;
                };
                if held.is_empty() {
                    held.resize(input.len(), 0.0);
                }
                output.copy_from_slice(&held);
                held.copy_from_slice(input);
                true
            }

            fn tail(&self) -> u32 {
                AUDIO_BLOCK_FRAMES as u32
            }
        }

        let frames = AUDIO_BLOCK_FRAMES;
        let input = vec![0.5f32; frames * AUDIO_CHANNELS];
        let out = run_chain(
            &[ChainLink {
                processor: Arc::new(Echo {
                    held: Mutex::new(Vec::new()),
                }),
                values: Vec::new(),
            }],
            &input,
        );
        assert_eq!(out.tail, AUDIO_BLOCK_FRAMES as u32);
        assert_eq!(
            out.samples.len(),
            (frames + AUDIO_BLOCK_FRAMES) * AUDIO_CHANNELS,
            "the run is one block longer than the input"
        );
        assert!((out.samples[0]).abs() < 1e-6, "nothing has arrived yet");
        assert!(
            (out.samples[AUDIO_BLOCK_SAMPLES] - 0.5).abs() < 1e-6,
            "the echo lands in the block the tail bought"
        );
    }

    #[test]
    fn an_effect_that_holds_sound_back_gives_all_of_it_at_the_end() {
        use crate::fx::effects::audio::modulation::harness;
        let input = [0.5; AUDIO_BLOCK_SAMPLES * 2];
        for (name, held) in [("audio_chorus", 1000..4096), ("audio_vibrato", 1..1024)] {
            let def = crate::fx::catalogue::BUILTIN_DEFS.get(name).unwrap();
            let values = harness::values(def, &[]);
            let processor = harness::open(def, &values);
            let out = run_chain(
                &[ChainLink {
                    processor,
                    values: vec![values],
                }],
                &input,
            );
            assert!(held.contains(&out.tail), "{name}: {}", out.tail);
        }
        let gain = link(Gain::new(None), vec![vec![(ParamId::new("p1"), 1.0)]]);
        assert_eq!(run_chain(&[gain], &input).samples, input);
    }

    struct Rings {
        fall: f32,
        dies_at: usize,
        level: Mutex<f32>,
    }

    impl AudioProcessor for Rings {
        fn process(
            &self,
            input: &[f32],
            output: &mut [f32],
            _values: &[(ParamId, f64)],
            steady: i64,
        ) -> bool {
            let mut level = self.level.lock().unwrap();
            *level = (*level * self.fall).max(input[0]);
            output.fill(*level);
            (steady as usize) / AUDIO_BLOCK_FRAMES < self.dies_at
        }

        fn may_ring_on(&self) -> bool {
            true
        }
    }

    fn rung(fall: f32, dies_at: usize) -> ChainOutput {
        let rings = ChainLink {
            processor: Arc::new(Rings {
                fall,
                dies_at,
                level: Mutex::new(0.0),
            }),
            values: Vec::new(),
        };
        let after = link(Gain::new(None), vec![vec![(ParamId::new("p1"), 2.0)]]);
        run_chain(&[rings, after], &[0.5; AUDIO_BLOCK_SAMPLES * 2])
    }

    #[test]
    fn a_plugin_that_reports_no_tail_is_heard_until_it_dies_away() {
        let out = rung(0.99, usize::MAX);
        let blocks = out.samples.len() / AUDIO_BLOCK_SAMPLES;
        assert!((900..1300).contains(&blocks), "{blocks} blocks");
        assert!((out.samples[2 * AUDIO_BLOCK_SAMPLES] - 0.99).abs() < 1e-4);
        assert!(out.samples[out.samples.len() - 1] < 1e-4);
        assert_eq!(out.tail as usize, (blocks - 2) * AUDIO_BLOCK_FRAMES);
    }

    #[test]
    fn a_plugin_that_never_dies_away_or_stops_answering_ends_with_its_sound() {
        for out in [rung(1.0, usize::MAX), rung(0.99, 50)] {
            assert_eq!(out.samples.len(), 2 * AUDIO_BLOCK_SAMPLES);
            assert_eq!((out.tail, out.dry_blocks), (0, 0));
        }
    }

    #[test]
    fn a_look_is_shown_exactly_what_the_blocks_are_handed() {
        #[derive(Default)]
        struct Recorder {
            looked: Mutex<(Vec<f32>, usize)>,
            handed: Mutex<Vec<f32>>,
        }
        impl AudioProcessor for Recorder {
            fn process(
                &self,
                input: &[f32],
                output: &mut [f32],
                _values: &[(ParamId, f64)],
                _steady: i64,
            ) -> bool {
                self.handed.lock().unwrap().extend_from_slice(input);
                output.copy_from_slice(input);
                true
            }
            fn look(&self, input: &[f32], values: &[Vec<(ParamId, f64)>]) {
                *self.looked.lock().unwrap() = (input.to_vec(), values.len());
            }
        }

        let frames = AUDIO_BLOCK_FRAMES * 3 + 100;
        let input: Vec<f32> = (0..frames * AUDIO_CHANNELS)
            .map(|i| (i as f32 * 0.01).sin())
            .collect();
        let mut doubler = Gain::new(None);
        doubler.latency = 700;
        let recorder = Arc::new(Recorder::default());
        let values = vec![vec![(ParamId::new("p1"), 1.0)]; 2];
        let _ = run_chain(
            &[
                link(doubler, vec![vec![(ParamId::new("p1"), 2.0)]]),
                ChainLink {
                    processor: Arc::clone(&recorder) as Arc<dyn AudioProcessor>,
                    values,
                },
            ],
            &input,
        );
        let (looked, rows) = recorder.looked.lock().unwrap().clone();
        let handed = recorder.handed.lock().unwrap().clone();
        assert_eq!(rows, 2, "the look is handed the per-block values");
        assert!(!looked.is_empty());
        assert_eq!(looked, handed, "the look saw other samples than the blocks");
        assert!(
            (looked[10] - input[10] * 2.0).abs() < 1e-6,
            "after the doubling"
        );
    }
}
