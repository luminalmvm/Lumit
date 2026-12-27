//! A strip's or a bus's rack as a stream: its audio effects run a block at a
//! time on the node's whole sum, ahead of the playhead on the rack thread
//! and in order from frame 0 in an export ([`lumit_audio::rack`]).
//!
//! The effects open exactly as a bake opens them ([`super::bake::open_links`])
//! and each block hands every link its rows' values at that block, read by
//! the same function a bake reads them with, so a rack streamed and a rack
//! baked are handed the same numbers. A link that refuses a block ships it
//! dry with a short ramp at the splice, and its badge is filed as a bake
//! files it.
//!
//! Opened and run on the rack thread or an export's thread, never the
//! callback. A block may wait on a plugin in another process.

use lumit_audio::rack::{RackOpener, RackSidechain, RackStream};
use lumit_core::fx::audio_chain::{AudioProcessor, Denormals, AUDIO_SPLICE_FRAMES};
use lumit_core::fx::params::ParamId;
use lumit_core::fx::registry::installed::Definition;
use lumit_core::model::EffectInstance;
use std::any::Any;
use std::sync::Arc;
use uuid::Uuid;

use super::analysis::ResultSlot;
use super::bake::{file_badge, open_links, place, rows_of, wind};
use super::jobs::AudioChain;
use super::rack_preview::RackPreview;

const SHORT_MEMORY: [&str; 10] = [
    "audio_gain",
    "audio_stereo_width",
    "audio_eq",
    "audio_graphic_eq",
    "audio_compressor",
    "audio_gate",
    "audio_limiter",
    "audio_tremolo",
    "audio_phaser",
    "audio_wah",
];

pub(crate) fn sounds(effects: &[EffectInstance]) -> bool {
    effects.iter().filter(|e| e.enabled).any(audio_effect)
}

fn audio_effect(e: &EffectInstance) -> bool {
    lumit_core::fx::builtins::is_audio_effect(&e.effect.match_name)
}

pub struct NodeRack {
    chain: Arc<AudioChain>,
    identity: u64,
    prepared: Option<(Uuid, i64, ResultSlot)>,
    preview: Option<Arc<RackPreview>>,
}

pub(super) enum ClipProcessing {
    Stream,
    Prepare(Uuid, Arc<dyn AudioProcessor>),
    Bake,
}

impl NodeRack {
    /// The rack of `chain`. `stamp` is whatever else the effects' sound
    /// depends on that the chain does not carry (the caller's
    /// [`super::live::RackBakes`] stamp), so a change there opens the
    /// stream afresh.
    #[must_use]
    pub fn new(chain: Arc<AudioChain>, stamp: u64) -> Self {
        let mut h = blake3::Hasher::new();
        h.update(&stamp.to_le_bytes());
        h.update(&crate::voice::stamp().to_le_bytes());
        if let Some(routes) = chain.layer_audio_routes() {
            h.update(&[u8::from(routes.layout.is_stereo())]);
            for sidechain in &routes.sidechains {
                h.update(sidechain.effect.as_bytes());
                h.update(sidechain.source.as_bytes());
            }
        }
        for e in chain.effects.iter().filter(|e| audio_effect(e)) {
            h.update(e.id.as_bytes());
            h.update(e.effect.match_name.as_bytes());
            h.update(&[u8::from(e.enabled)]);
            if let Some(state) = e.plugin_state_bytes() {
                h.update(&(state.len() as u64).to_le_bytes());
                h.update(&state);
            }
        }
        let mut first = [0u8; 8];
        first.copy_from_slice(&h.finalize().as_bytes()[..8]);
        Self {
            chain,
            identity: u64::from_le_bytes(first),
            prepared: None,
            preview: None,
        }
    }

    pub(super) fn with_preview(mut self, preview: Option<Arc<RackPreview>>) -> Self {
        self.preview = preview;
        self
    }

    /// Whether one of its built-in effects has to hear its whole input
    /// before its first block, so the rack cannot stream from the playhead.
    /// Only built-ins are asked, which costs nothing to open: no hosted
    /// plugin learns from its whole input.
    #[must_use]
    pub fn bakes_whole(&self, rate: u32) -> bool {
        self.chain.effects.iter().filter(|e| e.enabled).any(|e| {
            if lumit_core::fx::builtins::audio_plugin_id(&e.effect.match_name).is_some() {
                return false;
            }
            let Some(def) = lumit_core::fx::catalogue::BUILTIN_DEFS.get(&e.effect.match_name)
            else {
                return false;
            };
            let first = rows_of(e, &Definition::Fixed(def))
                .map_or_else(Vec::new, |r| r.at(&self.chain, e.id, 0, rate));
            crate::voice::open_audio(e, def, &first, rate, true).is_some_and(|p| p.bakes_whole())
        })
    }

    #[must_use]
    pub fn chain(&self) -> &Arc<AudioChain> {
        &self.chain
    }

    pub(super) fn clip_processing(
        &self,
        rate: u32,
        offline: bool,
        can_prepare: bool,
    ) -> ClipProcessing {
        let mut processing = ClipProcessing::Stream;
        let effects = self
            .chain
            .effects
            .iter()
            .filter(|effect| effect.enabled && audio_effect(effect));
        for (index, instance) in effects.enumerate() {
            if lumit_core::fx::builtins::audio_plugin_id(&instance.effect.match_name).is_some() {
                continue;
            }
            let Some(def) =
                lumit_core::fx::catalogue::BUILTIN_DEFS.get(&instance.effect.match_name)
            else {
                continue;
            };
            let values = rows_of(instance, &Definition::Fixed(def))
                .map_or_else(Vec::new, |rows| rows.at(&self.chain, instance.id, 0, rate));
            let Some(processor) = crate::voice::open_audio(instance, def, &values, rate, offline)
            else {
                continue;
            };
            if processor.bakes_whole() {
                if index != 0 || !can_prepare || !processor.can_prepare_analysis() {
                    return ClipProcessing::Bake;
                }
                processing = ClipProcessing::Prepare(instance.id, processor);
            }
        }
        processing
    }

    pub(super) fn with_analysis(mut self, id: Uuid, start: i64, result: ResultSlot) -> Self {
        self.identity ^= u64::MAX;
        self.prepared = Some((id, start, result));
        self
    }
}

impl NodeRack {
    fn open_stream(&self, rate: u32, offline: bool, live: bool) -> Option<Box<dyn RackStream>> {
        let links: Vec<Link> = open_links(&self.chain, 0, rate, offline, live)
            .into_iter()
            .map(|(instance, def, processor)| {
                let name = instance.effect.match_name.as_str();
                let quick = lumit_core::fx::builtins::audio_plugin_id(name).is_none()
                    && name != lumit_core::fx::effects::audio::voice::MATCH_NAME;
                (
                    instance,
                    def,
                    processor,
                    quick,
                    quick && SHORT_MEMORY.contains(&name),
                )
            })
            .map(|(instance, def, processor, quick, rewinds)| Link {
                id: instance.id,
                def,
                processor,
                quick,
                rewinds,
                held: None,
                wet: true,
                last: [0.0; 2],
                refused: false,
                filed: None,
            })
            .collect();
        if links.is_empty() {
            return None;
        }
        let mut stream = NodeStream {
            chain: Arc::clone(&self.chain),
            links,
            rate,
            offline,
            steady: 0,
            src: Vec::new(),
            dst: Vec::new(),
            prepared: self
                .prepared
                .clone()
                .map(|(id, start, slot)| (id, start, slot, false)),
            preview: if live { self.preview.clone() } else { None },
            overrides: Vec::new(),
            values: Vec::new(),
        };
        stream.hold_values();
        Some(Box::new(stream))
    }
}

impl RackOpener for NodeRack {
    fn identity(&self) -> u64 {
        self.identity
    }

    fn open(&self, rate: u32, offline: bool) -> Option<Box<dyn RackStream>> {
        self.open_stream(rate, offline, false)
    }

    fn open_live(&self, rate: u32) -> Option<Box<dyn RackStream>> {
        self.open_stream(rate, false, true)
    }

    fn update(&self, stream: &mut dyn RackStream) -> bool {
        let Some(stream) = stream.as_any_mut().downcast_mut::<NodeStream>() else {
            return false;
        };
        stream.chain = Arc::clone(&self.chain);
        if stream.preview.is_some() {
            stream.preview = self.preview.clone();
        }
        stream.hold_values();
        true
    }
}

struct Link {
    id: Uuid,
    def: Definition,
    processor: Arc<dyn AudioProcessor>,
    quick: bool,
    rewinds: bool,
    held: Option<Vec<(ParamId, f64)>>,
    /// Whether the last block came back, and its last frame: where a splice
    /// into a dry block ramps from.
    wet: bool,
    last: [f32; 2],
    refused: bool,
    filed: Option<bool>,
}

struct NodeStream {
    /// Where the rows' values are read: handed afresh by every
    /// [`RackOpener::update`].
    chain: Arc<AudioChain>,
    links: Vec<Link>,
    rate: u32,
    offline: bool,
    steady: i64,
    src: Vec<f32>,
    dst: Vec<f32>,
    prepared: Option<(Uuid, i64, ResultSlot, bool)>,
    preview: Option<Arc<RackPreview>>,
    overrides: Vec<(ParamId, f64)>,
    values: Vec<(ParamId, f64)>,
}

impl NodeStream {
    fn hold_values(&mut self) {
        for link in &mut self.links {
            let instance = self.chain.effects.iter().find(|e| e.id == link.id);
            link.held = instance.and_then(|instance| {
                let rows = rows_of(instance, &link.def);
                match rows {
                    Some(rows) if rows.moves(&self.chain, link.id) => None,
                    Some(rows) => Some(rows.at(&self.chain, link.id, 0, self.rate)),
                    None => Some(Vec::new()),
                }
            });
        }
    }
}

impl RackStream for NodeStream {
    fn has_live_controls(&self) -> bool {
        self.preview
            .as_ref()
            .is_some_and(|preview| preview.active())
            || self
                .links
                .iter()
                .any(|link| link.processor.editor_is_open())
    }

    fn latency(&self) -> u32 {
        self.links
            .iter()
            .map(|l| l.processor.latency())
            .fold(0u32, u32::saturating_add)
    }

    fn tail(&self) -> u32 {
        let rings = |l: &Link| self.offline && l.processor.may_ring_on();
        self.links
            .iter()
            .map(|l| {
                let ring = if rings(l) { self.rate } else { 0 };
                l.processor.tail().max(ring)
            })
            .fold(0u32, u32::saturating_add)
    }

    fn process(&mut self, input: &[f32], output: &mut [f32], at: i64) -> bool {
        self.process_routed(input, &[], output, at)
    }

    fn process_routed(
        &mut self,
        input: &[f32],
        sidechains: &[RackSidechain],
        output: &mut [f32],
        mut at: i64,
    ) -> bool {
        let _denormals = Denormals::on();
        let n = input.len().min(output.len()) / 2 * 2;
        let NodeStream {
            chain,
            links,
            rate,
            steady,
            src,
            dst,
            prepared,
            preview,
            overrides,
            values: scratch,
            offline: _,
        } = self;
        if let Some((id, start, slot, installed)) = prepared {
            let Some(result) = slot.get() else {
                return false;
            };
            if let Some(link) = links.iter_mut().find(|link| link.id == *id) {
                if !*installed {
                    if let Some(analysis) = result {
                        link.processor.use_analysis(analysis);
                    }
                    link.wet = false;
                    *installed = true;
                }
                link.processor.analysis_position(at.saturating_sub(*start));
            }
        }
        src.clear();
        src.extend_from_slice(&input[..n]);
        dst.clear();
        dst.resize(n, 0.0);
        for link in links.iter_mut() {
            // A sample that is not a number would stay in an effect's state
            // for the rest of the run, so each link reads it as nought.
            for s in src.iter_mut() {
                if !s.is_finite() {
                    *s = 0.0;
                }
            }
            let values = match &link.held {
                Some(values) => std::borrow::Cow::Borrowed(values),
                None => std::borrow::Cow::Owned(
                    chain
                        .effects
                        .iter()
                        .find(|e| e.id == link.id)
                        .and_then(|e| rows_of(e, &link.def))
                        .map_or_else(Vec::new, |rows| rows.at(chain, link.id, at, *rate)),
                ),
            };
            place(chain, link.processor.as_ref(), at - *steady, *rate);
            wind(chain, link.processor.as_ref(), at, *rate);
            let mut effective = values.as_ref();
            if let Some(preview) = preview {
                preview.values(link.id, overrides);
                if !overrides.is_empty() {
                    scratch.clear();
                    scratch.extend_from_slice(effective);
                    for (id, value) in overrides.iter() {
                        if let Some((_, current)) = scratch.iter_mut().find(|row| row.0 == *id) {
                            *current = *value;
                        }
                    }
                    effective = scratch;
                }
            }
            let sidechain = sidechains
                .iter()
                .find(|tap| tap.effect == link.id.as_u128())
                .map(|tap| tap.samples.as_slice());
            let wet = link
                .processor
                .process_with_sidechain(src, sidechain, dst, effective, *steady);
            if wet {
                if !link.wet {
                    // Out of a dry stretch: ramp the wet sound in over the
                    // head of this block, as a bake does.
                    splice_in(dst, src);
                }
            } else {
                dst.copy_from_slice(src);
                if link.wet && *steady > 0 {
                    // Into one: ramp from where the wet sound stopped, since
                    // the block it would have faded over has gone out.
                    let last = link.last;
                    for (i, f) in dst
                        .chunks_exact_mut(2)
                        .take(AUDIO_SPLICE_FRAMES)
                        .enumerate()
                    {
                        let x = i as f32 / AUDIO_SPLICE_FRAMES as f32;
                        f[0] = last[0] * (1.0 - x) + f[0] * x;
                        f[1] = last[1] * (1.0 - x) + f[1] * x;
                    }
                }
            }
            link.wet = wet;
            link.refused = !wet;
            if let [.., l, r] = dst.as_slice() {
                link.last = [*l, *r];
            }
            if link.filed != Some(link.refused) {
                file_badge(link.id, link.processor.as_ref(), link.refused);
                link.filed = Some(link.refused);
            }
            at -= i64::from(link.processor.latency());
            std::mem::swap(src, dst);
        }
        output[..n].copy_from_slice(&src[..n]);
        *steady += (n / 2) as i64;
        true
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }

    fn wants_reopen(&self) -> bool {
        self.links.iter().any(|l| l.processor.wants_reopen())
    }

    fn quick(&self) -> bool {
        self.links.iter().all(|l| l.quick)
    }

    fn rewinds(&self) -> bool {
        self.links
            .iter()
            .all(|l| l.rewinds && l.processor.tail() == 0 && l.processor.latency() == 0)
    }

    fn rewind(&mut self, frames: usize) {
        self.steady = self.steady.saturating_sub(frames as i64).max(0);
    }
}

fn splice_in(out: &mut [f32], dry: &[f32]) {
    for (i, (o, d)) in out
        .chunks_exact_mut(2)
        .zip(dry.chunks_exact(2))
        .take(AUDIO_SPLICE_FRAMES)
        .enumerate()
    {
        let w = i as f32 / AUDIO_SPLICE_FRAMES as f32;
        o[0] = o[0] * w + d[0] * (1.0 - w);
        o[1] = o[1] * w + d[1] * (1.0 - w);
    }
}
