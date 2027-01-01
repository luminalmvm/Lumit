use lumit_core::anim::Property;
use lumit_core::fx::registry::installed::Definition;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use uuid::Uuid;

use super::jobs::{AudioChain, AudioJob, Carrier, ClipFade, ExpressionScope};

/// Open the chain and play `samples` (interleaved stereo, the job's placed
/// span) through it — the **one** function the live plan and the export both
/// call, which is what makes preview == export a fact about the code rather
/// than an argument about it.
///
/// `start_frame` is where the span lands on the mixed timeline, and is what the
/// per-block parameter values are read at. `offline` says this is an export: no
/// deadline, and the plugin may take its slower, better path.
///
/// `None` when the layer's stack holds nothing the catalogue will open as
/// audio, which is the ordinary answer and the one that leaves the decoded
/// buffer untouched. Otherwise the processed span and the chain's summed
/// latency, in frames — the caller places the sound that many frames **earlier**
/// so the wet lands where the dry did.
///
/// The span that comes back may be **longer** than the one that went in: a
/// chain with a tail (a reverb's decay, an echo's repeats) runs on past its
/// input, and the caller places the whole of what it is given, so the decay
/// simply sums with whatever follows.
///
#[must_use]
pub fn chain_bake(
    chain: &AudioChain,
    samples: &[f32],
    start_frame: i64,
    rate: u32,
    offline: bool,
) -> Option<(Vec<f32>, u32)> {
    chain_bake_until(
        chain,
        samples,
        start_frame,
        rate,
        offline,
        &AtomicBool::new(false),
    )
}

/// [`chain_bake`], given up between blocks once `cancel` is raised: `None`
/// then, the same answer as a chain that opened nothing, so a caller that
/// can raise it checks the flag before keeping the answer.
#[must_use]
pub fn chain_bake_until(
    chain: &AudioChain,
    samples: &[f32],
    start_frame: i64,
    rate: u32,
    offline: bool,
    cancel: &AtomicBool,
) -> Option<(Vec<f32>, u32)> {
    routed_until(chain, samples, &[], start_frame, rate, offline, cancel)
}

pub(super) fn routed_until(
    chain: &AudioChain,
    samples: &[f32],
    sidechains: &[lumit_audio::rack::RackSidechain],
    start_frame: i64,
    rate: u32,
    offline: bool,
    cancel: &AtomicBool,
) -> Option<(Vec<f32>, u32)> {
    use lumit_core::fx::audio_chain::{AUDIO_BLOCK_FRAMES, RING_BLOCKS, SETTLE_FRAMES};

    let frames = samples.len() / 2;
    if frames == 0 {
        return None;
    }
    // Open first, bake second. Opening answers the question "are you audio?",
    // and only once every link has answered is the chain's summed latency —
    // and therefore how many blocks the run is — known. Baking a whole
    // envelope for a blur that turns out not to be a plugin would be work for
    // nothing, so opening is handed one time point rather than the envelope.
    let opened = open_links(chain, start_frame, rate, offline, false);
    if opened.is_empty() {
        return None;
    }
    let mut latency = 0usize;
    let starts: Vec<i64> = opened
        .iter()
        .map(|(_, _, processor)| {
            let at = start_frame - latency as i64;
            latency += processor.latency() as usize;
            at
        })
        .collect();
    // The tail belongs in the block count too: `run_chain` runs the extra
    // frames, and a row automated past the input's end still wants a value for
    // every one of them.
    let heard = (frames + latency).div_ceil(AUDIO_BLOCK_FRAMES);
    let tail = opened
        .iter()
        .zip(&starts)
        .map(|((instance, def, processor), at)| {
            let values = bake_values(chain, instance, def, *at, heard, rate);
            lumit_core::fx::audio_chain::longest_tail(processor.as_ref(), &values) as usize
        })
        .sum::<usize>();
    let ring = opened.iter().any(|(_, _, p)| p.may_ring_on());
    let ring = if ring { RING_BLOCKS } else { 0 };
    let blocks = (frames + latency + tail + SETTLE_FRAMES).div_ceil(AUDIO_BLOCK_FRAMES) + ring;
    let ids: Vec<Uuid> = opened.iter().map(|(instance, _, _)| instance.id).collect();
    let links: Vec<lumit_core::fx::audio_chain::ChainLink> = opened
        .into_iter()
        .zip(&starts)
        .map(
            |((instance, def, processor), at)| lumit_core::fx::audio_chain::ChainLink {
                values: bake_values(chain, instance, &def, *at, blocks, rate),
                processor,
            },
        )
        .collect();
    let inputs: Vec<_> = ids
        .iter()
        .map(|id| {
            sidechains
                .iter()
                .find(|s| s.effect == id.as_u128())
                .map(|s| s.samples.as_slice())
        })
        .collect();
    let out = lumit_core::fx::audio_chain::run_routed_until(&links, samples, &inputs, cancel)?;
    // The badge, per link (AP5, docs/12 §2.3): a link that shipped any block
    // dry files the host's own sentence against *its* instance — the same
    // table an OFX frame files into, read by the same `badge_of` — and a link
    // whose every block came back takes any stale badge off. Filed here, on
    // the bake, because this is the one place that knows which link refused.
    for ((id, dry), link) in ids.iter().zip(&out.dry_by_link).zip(&links) {
        file_badge(*id, link.processor.as_ref(), *dry > 0);
    }
    Some((out.samples, out.latency))
}

const NOT_OPENED: &str = "The plugin would not open.";

pub(super) type Opened<'a> = (
    &'a lumit_core::model::EffectInstance,
    Definition,
    Arc<dyn lumit_core::fx::audio_chain::AudioProcessor>,
);

/// Open every switched-on effect of `chain` that the catalogue opens as
/// audio, in order, each with its rows' values at `start_frame`: the one way
/// a bake and a node's rack stream open a chain.
pub(super) fn open_links(
    chain: &AudioChain,
    start_frame: i64,
    rate: u32,
    offline: bool,
    live: bool,
) -> Vec<Opened<'_>> {
    let mut opened = Vec::new();
    let mut at = start_frame;
    for instance in chain.effects.iter().filter(|e| e.enabled) {
        let Some(def) = Definition::get(&instance.effect.match_name) else {
            continue;
        };
        let first = rows_of(instance, &def)
            .map_or_else(Vec::new, |rows| rows.at(chain, instance.id, at, rate));
        let processor = match &def {
            Definition::Plugin(plugin) => {
                let (layout, sidechain) = chain.rack_settings(instance.id);
                let context = lumit_core::fx::registry::AudioOpenContext {
                    offline,
                    layout,
                    sidechain,
                    live_effect: live.then(|| lumit_core::fx::registry::AudioInstance {
                        document: chain.doc.id.as_u128(),
                        effect: instance.id.as_u128(),
                    }),
                };
                plugin.open_audio_routed(instance.plugin_state_bytes(), &first, rate, context)
            }
            Definition::Fixed(fixed) => {
                crate::voice::open_audio(instance, *fixed, &first, rate, offline)
            }
        };
        if let Some(processor) = processor {
            place(chain, processor.as_ref(), at, rate);
            wind(chain, processor.as_ref(), at, rate);
            at -= i64::from(processor.latency());
            if crate::gpufx::ofx::error_of(instance.id).as_deref() == Some(NOT_OPENED) {
                crate::gpufx::ofx::note(instance.id, None);
            }
            opened.push((instance, def, processor));
        } else if lumit_core::fx::builtins::audio_plugin_id(&instance.effect.match_name).is_some() {
            let off = matches!(&def, Definition::Plugin(plugin) if plugin.switched_off());
            crate::gpufx::ofx::note(instance.id, (!off).then(|| NOT_OPENED.to_owned()));
        }
    }
    opened
}

pub(super) fn place(
    chain: &AudioChain,
    processor: &dyn lumit_core::fx::audio_chain::AudioProcessor,
    origin: i64,
    rate: u32,
) {
    let base = (chain.base_s * f64::from(rate)).round() as i64;
    processor.place(origin.saturating_sub(base), chain.beat_grid());
}

pub(super) fn wind(
    chain: &AudioChain,
    processor: &dyn lumit_core::fx::audio_chain::AudioProcessor,
    at: i64,
    rate: u32,
) {
    let clock = (chain.clock_s * f64::from(rate)).round() as i64;
    processor.wind(at.saturating_sub(clock));
}

pub(super) fn file_badge(
    id: Uuid,
    processor: &dyn lumit_core::fx::audio_chain::AudioProcessor,
    refused: bool,
) {
    let sentence = refused.then(|| processor.last_error().unwrap_or_default());
    crate::gpufx::ofx::note(id, sentence);
}

/// Run a job's **two** chains over its placed span: the clip's own rack
/// first, then the row's on what came out of it
/// (docs/impl/audio-timeline.md §4).
///
/// The one function both mixers call, for the same reason [`chain_bake`] is:
/// the order of the racks and the sum of their latencies are facts about the
/// code rather than something the preview and the export each decide. `None`
/// when neither chain opens anything as audio, which leaves the decoded buffer
/// exactly as it was.
///
/// The row's chain is read at `start_frame` less the clip chain's latency,
/// because that is where the sound it is handed now begins; the returned
/// latency is the two summed, and the caller places the run that many frames
/// earlier.
///
/// `cancel` stops either bake between blocks, with `None` (see
/// [`chain_bake_until`]).
#[must_use]
pub fn job_bake(
    job: &AudioJob,
    samples: &[f32],
    start_frame: i64,
    rate: u32,
    offline: bool,
    cancel: &AtomicBool,
) -> Option<(Vec<f32>, u32)> {
    let clip = job
        .clip_chain
        .as_ref()
        .and_then(|chain| chain_bake_until(chain, samples, start_frame, rate, offline, cancel));
    let (dry, head): (&[f32], u32) = match &clip {
        Some((wet, latency)) => (wet, *latency),
        None => (samples, 0),
    };
    let layer = job.chain.as_ref().and_then(|chain| {
        chain_bake_until(
            chain,
            dry,
            start_frame - i64::from(head),
            rate,
            offline,
            cancel,
        )
    });
    match layer {
        Some((wet, latency)) => Some((wet, latency.saturating_add(head))),
        None => clip,
    }
}

/// What one effect instance's rows hold at each block start. An instance
/// with nothing animated and nothing wired bakes **one** entry, which the
/// chain then holds past the end: an un-automated plugin costs no per-block
/// work at all.
fn bake_values(
    chain: &AudioChain,
    instance: &lumit_core::model::EffectInstance,
    def: &Definition,
    start_frame: i64,
    blocks: usize,
    rate: u32,
) -> Vec<Vec<(lumit_core::fx::params::ParamId, f64)>> {
    use lumit_core::fx::audio_chain::AUDIO_BLOCK_FRAMES;
    let Some(rows) = rows_of(instance, def) else {
        return Vec::new();
    };
    let n = if rows.moves(chain, instance.id) {
        blocks.max(1)
    } else {
        1
    };
    (0..n)
        .map(|block| {
            rows.at(
                chain,
                instance.id,
                start_frame + (block * AUDIO_BLOCK_FRAMES) as i64,
                rate,
            )
        })
        .collect()
}

struct Row<'a> {
    id: lumit_core::fx::params::ParamId,
    property: std::borrow::Cow<'a, lumit_core::anim::Property>,
    hard: (Option<f64>, Option<f64>),
}

pub(super) struct Rows<'a>(Vec<Row<'a>>);

pub(super) fn rows_of<'a>(
    instance: &'a lumit_core::model::EffectInstance,
    def: &Definition,
) -> Option<Rows<'a>> {
    use lumit_core::fx::{params::ParamId, resolved::hard_range};
    use lumit_core::model::EffectValue;

    let rows: Vec<Row<'_>> = def
        .params()
        .enumerate()
        .filter_map(|(index, row)| {
            let held = instance
                .params
                .get(index)
                .filter(|param| param.id == row.id)
                .or_else(|| instance.params.iter().find(|param| param.id == row.id))?;
            let property = match &held.value {
                EffectValue::Float(property) => std::borrow::Cow::Borrowed(property),
                EffectValue::Bool(on) => std::borrow::Cow::Owned(
                    lumit_core::anim::Property::fixed(f64::from(u8::from(*on))),
                ),
                EffectValue::Choice(index) => {
                    std::borrow::Cow::Owned(lumit_core::anim::Property::fixed(f64::from(*index)))
                }
                _ => return None,
            };
            Some(Row {
                id: ParamId::new(row.id),
                property,
                hard: hard_range(&row.kind),
            })
        })
        .collect();
    (!rows.is_empty()).then_some(Rows(rows))
}

fn wired(chain: &AudioChain, id: Uuid) -> bool {
    use lumit_core::graph::{InputRef, NodeRef};
    let node = NodeRef::Effect(id);
    chain
        .graph
        .edges
        .iter()
        .any(|edge| matches!(&edge.to, InputRef::Param { node: target, .. } if *target == node))
}

impl Rows<'_> {
    pub(super) fn moves(&self, chain: &AudioChain, id: Uuid) -> bool {
        wired(chain, id) || self.0.iter().any(|row| row.property.moves())
    }

    /// What every row holds at timeline frame `frame`, for effect `id` of
    /// `chain`.
    ///
    /// A row reads its own keyframes unless a wire feeds it, in which case it
    /// reads the wire — the same substitution the picture's resolve makes,
    /// held to the same declared hard range, so a plugin parameter is driven
    /// like everything else. A driver hears the mix before any rack.
    pub(super) fn at(
        &self,
        chain: &AudioChain,
        id: Uuid,
        frame: i64,
        rate: u32,
    ) -> Vec<(lumit_core::fx::params::ParamId, f64)> {
        let node = lumit_core::graph::NodeRef::Effect(id);
        let t = frame as f64 / f64::from(rate);
        let lt = t - chain.offset_s;
        let context = self.moves(chain, id).then(|| {
            Arc::new(lumit_core::expression::ExpressionContext {
                document: Arc::clone(&chain.doc),
                comp: Some(chain.comp),
                layer: Some(chain.layer),
                comp_time: t - chain.base_s,
                current_depth: 0,
                inputs: None,
            })
        });
        let drivers = context
            .as_ref()
            .filter(|_| wired(chain, id))
            .map(|context| {
                let context = Arc::clone(context);
                let tap = chain.tap(t - chain.base_s);
                let tap = tap
                    .as_ref()
                    .map(|t| t as &dyn lumit_core::fx::registry::AudioTap);
                lumit_core::fx::drivers::resolve_drivers(&chain.graph, lt, context, tap)
            })
            .unwrap_or_default();
        self.0
            .iter()
            .map(|row| {
                let value = drivers
                    .param(node, row.id)
                    .map(|v| f64::from(v.as_f32()))
                    .unwrap_or_else(|| match &context {
                        Some(context) => {
                            let context = Arc::clone(context);
                            row.property.value_at_with_context(lt, context)
                        }
                        None => row.property.value_at(lt),
                    });
                // `max`/`min` rather than `clamp`, which panics on a
                // reversed pair (14-ENGINEERING-RULES §4).
                let value = value
                    .max(row.hard.0.unwrap_or(f64::NEG_INFINITY))
                    .min(row.hard.1.unwrap_or(f64::INFINITY));
                (row.id, value)
            })
            .collect()
    }
}

/// Bake one job's **Volume and Pan** — its own properties times every
/// carrier's — for its placed span: `([left, right] constant gain,
/// envelope)`. All-static chains are exactly their constant product
/// (envelope None); any animated link bakes the whole chain to a ~10 ms
/// control-rate curve, each property sampled in its own layer time
/// (`lt = comp time − its offset`).
///
/// **One stage for both**. A balance is a pair of per-channel gains,
/// so it multiplies into the Volume's gain rather than needing a stage of its
/// own — which is also what makes a Precomp layer's balance compose with the
/// balances inside it, channel by channel.
pub fn volume_bake(
    job: &AudioJob,
    start_frame: i64,
    len: usize,
    rate: u32,
) -> ([f32; 2], Option<lumit_audio::mix::GainEnvelope>) {
    gain_bake(Some(job), &job.carriers, start_frame, len, rate)
}

/// The gain law itself: `own`'s Volume, Pan and fade where a job's own sound
/// is being placed, times `carriers`.
///
/// The bus stage splits one job's chain of gains in two, the carriers inside
/// the bus riding into the sum and the ones outside riding on what the rack
/// gives back, so both halves are asked for here rather than each doing its
/// own arithmetic. `None` for `own` is a summed bus, whose own Volume and Pan were
/// spent on the sources inside it.
pub(super) fn gain_bake(
    own: Option<&AudioJob>,
    carriers: &[Carrier],
    start_frame: i64,
    len: usize,
    rate: u32,
) -> ([f32; 2], Option<lumit_audio::mix::GainEnvelope>) {
    type Held = (Option<(u64, f32)>, Option<(u64, [f32; 2])>);
    let memo: std::cell::RefCell<Vec<Held>> =
        std::cell::RefCell::new(vec![(None, None); carriers.len() + 1]);
    let level = |i: usize, db: f64, pan: f64| {
        let mut memo = memo.borrow_mut();
        let Some(m) = memo.get_mut(i) else {
            return (
                lumit_audio::mix::db_to_gain(db),
                lumit_audio::mix::pan_gains(pan),
            );
        };
        let g = match m.0 {
            Some((bits, g)) if bits == db.to_bits() => g,
            _ => {
                let g = lumit_audio::mix::db_to_gain(db);
                m.0 = Some((db.to_bits(), g));
                g
            }
        };
        let lr = match m.1 {
            Some((bits, lr)) if bits == pan.to_bits() => lr,
            _ => {
                let lr = lumit_audio::mix::pan_gains(pan);
                m.1 = Some((pan.to_bits(), lr));
                lr
            }
        };
        (g, lr)
    };
    let gain_with = |t: f64, ramped: bool| {
        let mut g = 1.0;
        let mut lr = [1.0f32, 1.0];
        if let Some(job) = own {
            // A wired Volume overrides its keyframes, exactly as a wired effect
            // parameter does; a broken or bypassed chain answers `None`
            // and the keyframes come back.
            let volume_db = job
                .driven
                .as_ref()
                .and_then(|d| d.db_at(t))
                .unwrap_or_else(|| read(&job.volume, t - job.offset_s, t, job.scope.as_deref()));
            let pan = read(&job.pan, t - job.offset_s, t, job.scope.as_deref());
            (g, lr) = level(0, volume_db, pan);
            // A clip's own crossfade ramps multiply in too: they are the
            // join's, not the layer's, and they ride on whatever the Volume is
            // doing.
            if let Some(fade) = &job.fade {
                g *= fade.gain_or_level(t, ramped);
            }
        }
        for (k, c) in carriers.iter().enumerate() {
            let volume = c
                .driven
                .as_ref()
                .and_then(|d| d.db_at(t))
                .unwrap_or_else(|| read(&c.volume, t - c.offset_s, t, c.scope.as_deref()));
            let pan = read(&c.pan, t - c.offset_s, t, c.scope.as_deref());
            let (cg, cp) = level(k + 1, volume, pan);
            g *= cg;
            if let Some(fade) = &c.fade {
                g *= fade.gain_or_level(t, ramped);
            }
            lr[0] *= cp[0];
            lr[1] *= cp[1];
        }
        [lr[0] * g, lr[1] * g]
    };
    let gain_at = |t: f64| gain_with(t, true);
    let animated = own.is_some_and(|job| {
        moves(&job.volume)
            || moves(&job.pan)
            || job.fade.as_ref().is_some_and(ClipFade::is_active)
            // A driven Volume follows the sound, which moves whether or not any
            // keyframe does — always an envelope, never a constant.
            || job.driven.is_some()
    }) || carriers.iter().any(|c| {
        moves(&c.volume)
            || moves(&c.pan)
            || c.fade.as_ref().is_some_and(ClipFade::is_active)
            || c.driven.is_some()
    });
    if !animated {
        return (gain_at(0.0), None);
    }
    let stride = gain_stride(rate);
    let n = len / stride as usize + 2;
    let time = |idx: i64| (start_frame + idx) as f64 / f64::from(rate);
    let points: Vec<[f32; 2]> = (0..n)
        .map(|p| gain_at(time(p as i64 * i64::from(stride))))
        .collect();
    let fades: Vec<&ClipFade> = own
        .and_then(|job| job.fade.as_ref())
        .into_iter()
        .chain(carriers.iter().filter_map(|c| c.fade.as_ref()))
        .collect();
    let mut exact = Vec::new();
    for (from, to) in ramp_spans(&fades, start_frame, len, stride, rate) {
        let flat: Vec<[f32; 2]> = (from / stride as usize..=to / stride as usize)
            .map(|p| gain_with(time(p as i64 * i64::from(stride)), false))
            .collect();
        let gains = (from..to)
            .map(|idx| {
                let t = time(idx as i64);
                let ramp: f64 = fades.iter().map(|f| f.ramp_at(t)).product();
                let p = (idx - from) / stride as usize;
                let a = flat.get(p).copied().unwrap_or([1.0, 1.0]);
                let b = flat.get(p + 1).copied().unwrap_or(a);
                let frac = (idx % stride as usize) as f32 / stride as f32;
                [0, 1].map(|c| ((a[c] + (b[c] - a[c]) * frac) as f64 * ramp) as f32)
            })
            .collect();
        exact.push(lumit_audio::mix::ExactRun { from, gains });
    }
    (
        [1.0, 1.0],
        Some(lumit_audio::mix::GainEnvelope {
            stride,
            phase: 0,
            points,
            exact,
        }),
    )
}

pub(super) fn gain_stride(rate: u32) -> u32 {
    (rate / 100).max(1)
}

fn ramp_spans(
    fades: &[&ClipFade],
    start_frame: i64,
    len: usize,
    stride: u32,
    rate: u32,
) -> Vec<(usize, usize)> {
    let stride = i64::from(stride);
    let end = (len as i64 + stride - 1) / stride * stride;
    let mut spans: Vec<(usize, usize)> = fades
        .iter()
        .flat_map(|f| f.ramps())
        .filter(|(a, b)| b > a)
        .filter_map(|(a, b)| {
            let at = |s: f64| (s * f64::from(rate)).floor() as i64 - start_frame;
            let from = (at(a).div_euclid(stride) * stride).clamp(0, end);
            let to = ((at(b) + 1).div_euclid(stride) * stride + stride).clamp(0, end);
            (to > from).then_some((from as usize, to as usize))
        })
        .collect();
    spans.sort_unstable();
    let mut merged: Vec<(usize, usize)> = Vec::with_capacity(spans.len());
    for (from, to) in spans {
        match merged.last_mut() {
            Some(last) if from <= last.1 => last.1 = last.1.max(to),
            _ => merged.push((from, to)),
        }
    }
    merged
}

pub(crate) fn moves(property: &Property) -> bool {
    property.moves()
}

/// `property` at layer time `lt`. An expression is worked out in its layer's
/// scope at mixed-timeline time `t`, with the context a picture row's
/// expression gets, so `time` and the layer and comp it reads are its own.
pub(super) fn read(property: &Property, lt: f64, t: f64, scope: Option<&ExpressionScope>) -> f64 {
    let Some(scope) = scope.filter(|_| property.animation.has_expression()) else {
        return property.value_at(lt);
    };
    let context = Arc::new(lumit_core::expression::ExpressionContext {
        document: Arc::clone(&scope.doc),
        comp: Some(scope.comp),
        layer: Some(scope.layer),
        comp_time: t - scope.base_s,
        current_depth: 0,
        inputs: None,
    });
    property.value_at_with_context(lt, context)
}
