use half::slice::HalfFloatSliceExt;
use lumit_gpu::fx::common::{read_working_frames, upload_linear_f16};
use std::collections::BTreeMap;
use std::sync::Mutex;

use lumit_core::fx::{params::Params, registry::EffectDef};
use lumit_gpu::fx::FxEngine;
use lumit_gpu::GpuContext;
use uuid::Uuid;

use super::{AuxKind, AuxSlot, GpuEffect};

type Tex = wgpu::Texture;

/// The ops whose plugin did not render this session, and why (docs/12 §2.3).
///
/// A plugin that crashed, missed its deadline or has been disabled renders its
/// input unchanged, and the layer wears a calm badge rather than the comp
/// stopping. This is where the badge's text comes from: the bridge reads it, the
/// Effect Controls row shows it. Keyed by the effect instance, so it is the row
/// that failed that is marked and not the effect everywhere it appears.
static ERRORED: Mutex<BTreeMap<Uuid, String>> = Mutex::new(BTreeMap::new());

/// Every op that failed, and why — newest wins for a given instance.
///
/// Empty on a session with no plugins, and on a session whose plugins all
/// worked, which is what the frontend draws nothing for.
#[must_use]
pub fn errored_ops() -> Vec<(Uuid, String)> {
    ERRORED
        .lock()
        .map(|table| {
            table
                .iter()
                .map(|(id, why)| (*id, why.clone()))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default()
}

/// Why this one op's last frame was a placeholder, if it was.
///
/// The single-instance question, beside the whole-table one: the panel asks it
/// once per effect card it draws, and cloning the table for each of those would
/// be a copy per card per rebuild.
#[must_use]
pub fn error_of(instance: Uuid) -> Option<String> {
    ERRORED.lock().ok()?.get(&instance).cloned()
}

pub fn clear_errored(instance: Uuid) {
    if let Ok(mut table) = ERRORED.lock() {
        table.remove(&instance);
    }
}

const SWITCHED_OFF: &str = "plugin_disabled";

thread_local! {
    static MISSED: std::cell::RefCell<(u64, Option<String>)> =
        const { std::cell::RefCell::new((0, None)) };
}

fn miss(plugin: &str, why: &str) {
    if why == SWITCHED_OFF {
        return;
    }
    MISSED.with(|m| {
        let mut m = m.borrow_mut();
        m.0 += 1;
        m.1 = Some(format!("{plugin}: {why}"));
    });
}

#[must_use]
pub fn missed() -> u64 {
    MISSED.with(|m| m.borrow().0)
}

pub(crate) fn take_missed() -> Option<String> {
    MISSED.with(|m| m.borrow_mut().1.take())
}

/// Run one definition's own CPU render and file whatever it says about it.
///
/// This is the pass below, minus the transfers: the picture and its neighbours
/// go to the definition as plain floats and the badge comes back. It is a
/// function rather than three lines inside [`PluginPass::run`] because the
/// failure path (a plugin that died, hung or was switched off) has to be
/// provable without a graphics card, and the seam that turns "the plugin
/// failed" into "the layer wears a badge" is exactly these two calls in this
/// order (docs/impl/ofx-host.md §5 item 4).
#[allow(clippy::too_many_arguments)]
pub fn apply_and_note(
    def: &'static dyn EffectDef,
    instance: Uuid,
    lt: f64,
    rgba: &mut [f32],
    w: u32,
    h: u32,
    p: Params<'_>,
    neighbours: &[(i32, &[f32])],
) {
    def.apply_cpu_temporal(instance, lt, rgba, w, h, p, neighbours);
    match def.last_error() {
        // Stopped part way, so the frame is the input and is not kept.
        Some(why) if why == lumit_core::fx::registry::STOPPED => crate::cancel::cut_short(),
        error => {
            if let Some(why) = &error {
                miss(def.schema().label, why);
            }
            note(instance, error);
        }
    }
}

/// Record, or clear, one op's failure.
///
/// Public because the **audio** chain files into the same table (AP5): a plugin
/// whose block shipped dry is the same kind of news as a plugin whose frame
/// did, `badge_of` reads one table, and a second table would be a second answer
/// to "did this instance do its own work".
pub fn note(instance: Uuid, error: Option<String>) {
    let Ok(mut table) = ERRORED.lock() else {
        return;
    };
    match error {
        Some(why) => {
            table.insert(instance, why);
        }
        None => {
            table.remove(&instance);
        }
    }
}

struct PluginPass(&'static dyn EffectDef);

impl GpuEffect for PluginPass {
    fn match_name(&self) -> &'static str {
        self.0.schema().match_name
    }

    fn aux(&self) -> AuxKind {
        if self.0.schema().traits.temporal.iter().any(|&v| v != 0) {
            AuxKind::Neighbours
        } else {
            AuxKind::None
        }
    }

    fn run(
        &self,
        _fx: &FxEngine,
        ctx: &GpuContext,
        tex: &Tex,
        w: u32,
        h: u32,
        p: Params<'_>,
        aux: AuxSlot<'_>,
    ) -> Tex {
        let (instance, lt) = aux.op();
        #[cfg(all(windows, feature = "desktop-vulkan"))]
        if let Some(output) = shared(
            ctx,
            self.0,
            tex,
            None,
            aux.neighbours(),
            (w, h),
            lumit_core::fx::registry::working::Operation::Filter {
                instance,
                local: lt,
                params: p,
            },
        ) {
            return output;
        }
        let render = || {
            let (mut textures, offsets): (Vec<_>, Vec<_>) = aux
                .neighbours()
                .iter()
                .filter(|(_, t)| t.width() == w && t.height() == h)
                .map(|(i, t)| (t, *i))
                .unzip();
            textures.push(tex);
            let mut frames =
                read_working_frames(ctx, &textures, w, h).map_err(|e| e.to_string())?;
            let pixels = frames.pop().ok_or("missing source")?;
            self.0
                .apply_working(lumit_core::fx::registry::working::Frame {
                    instance,
                    local: lt,
                    size: (w, h),
                    params: p,
                    pixels,
                    neighbours: offsets.into_iter().zip(frames).collect(),
                })
        };
        finish(
            ctx,
            tex,
            (self.0.schema().label, instance),
            (w, h),
            render(),
        )
    }
}

/// Register one run-time effect: its GPU pass here, and the definition itself
/// in `lumit-core`'s catalogue.
///
/// **One call, both tables, in that order.** They are joined by a `match_name`
/// string and nothing checks the join at compile time
/// (docs/impl/effect-registry.md §5, "two registries, one truth"); a caller that
/// did one and forgot the other would leave either an effect the render cannot
/// draw or a pass no effect names. The pass goes first, so that at no moment is
/// there a catalogue entry whose pass has not arrived.
///
/// `false` — and neither table touched — when the name is already known, which
/// is what makes a rescan idempotent. The pass is leaked for the same reason the
/// definition is: both are discovered while the program runs and then live as
/// long as the session.
pub fn register(def: &'static dyn EffectDef) -> bool {
    let name = def.schema().match_name;
    if super::gpu_effect(name).is_some()
        || lumit_core::fx::catalogue::BUILTIN_DEFS.get(name).is_some()
    {
        return false;
    }
    super::register_gpu_effect(Box::leak(Box::new(PluginPass(def))))
        && lumit_core::fx::catalogue::BUILTIN_DEFS.register(def)
}

pub(crate) fn transition(
    ctx: &GpuContext,
    pair: &crate::draw::TransitionDraw,
    from: Tex,
    to: Tex,
) -> Tex {
    use lumit_core::sequence::transition::edge;
    let (w, h) = pair.size;
    let Some(plugin) = edge::plugin(&pair.effect.effect.match_name) else {
        return from;
    };
    #[cfg(all(windows, feature = "desktop-vulkan"))]
    if let Some(def) = lumit_core::fx::builtins::def(&pair.effect.effect.match_name) {
        if let Some(output) = shared(
            ctx,
            def,
            &from,
            Some(&to),
            &[],
            pair.size,
            lumit_core::fx::registry::working::Operation::Transition {
                effect: &pair.effect,
                local: pair.local,
                frame: pair.frame,
                progress: pair.progress,
            },
        ) {
            return output;
        }
    }
    let render = || {
        let mut planes = read_working_frames(ctx, &[&from, &to], w, h)
            .map_err(|e| e.to_string())?
            .into_iter();
        plugin.render_pair(edge::Pair {
            effect: &pair.effect,
            local: pair.local,
            frame: pair.frame,
            progress: pair.progress,
            size: pair.size,
            from: planes.next().ok_or("missing first input")?,
            to: planes.next().ok_or("missing second input")?,
        })
    };
    let label = lumit_core::fx::builtins::def(&pair.effect.effect.match_name)
        .map_or("Transition", |def| def.schema().label);
    finish(ctx, &from, (label, pair.effect.id), pair.size, render())
}

fn finish(
    ctx: &GpuContext,
    source: &Tex,
    (label, instance): (&str, Uuid),
    (w, h): (u32, u32),
    result: Result<Vec<half::f16>, String>,
) -> Tex {
    let failed = |why: String| {
        miss(label, &why);
        note(instance, Some(why));
    };
    match result {
        Ok(pixels) if pixels.len() == (w as usize) * (h as usize) * 4 => {
            note(instance, None);
            return upload_linear_f16(ctx, pixels.reinterpret_cast(), w, h);
        }
        Ok(_) => failed("unexpected plugin output size".to_owned()),
        Err(why) if why == lumit_core::fx::registry::STOPPED => crate::cancel::cut_short(),
        Err(why) => failed(why),
    }
    source.clone()
}

#[cfg(all(windows, feature = "desktop-vulkan"))]
fn shared(
    ctx: &GpuContext,
    def: &dyn EffectDef,
    source: &Tex,
    target: Option<&Tex>,
    neighbours: &[(i32, Tex)],
    size: (u32, u32),
    job: lumit_core::fx::registry::working::Operation<'_>,
) -> Option<Tex> {
    use lumit_core::fx::registry::working::Operation;
    let pass = def.device_pass()?;
    let instance = match &job {
        Operation::Filter { instance, .. } => *instance,
        Operation::Transition { effect, .. } => effect.id,
    };
    let mut inputs = vec![source];
    inputs.extend(target);
    let mut offsets = Vec::with_capacity(neighbours.len());
    for (offset, tex) in neighbours {
        offsets.push(*offset);
        inputs.push(tex);
    }
    let result = lumit_gpu::fx::common::shared::exchange(
        ctx,
        &inputs,
        size,
        |handle, allocation, stride, uuid| {
            pass.render_shared(
                job,
                &lumit_core::fx::registry::working::Shared {
                    handle,
                    allocation,
                    stride,
                    size,
                    uuid,
                    offsets,
                },
            )
        },
    );
    match result {
        Ok(None) => return None,
        Ok(Some(output)) => {
            note(instance, None);
            return Some(output);
        }
        Err(why) if why == lumit_core::fx::registry::STOPPED => crate::cancel::cut_short(),
        Err(why) => {
            miss(def.schema().label, &why);
            note(instance, Some(why));
        }
    }
    Some(source.clone())
}
