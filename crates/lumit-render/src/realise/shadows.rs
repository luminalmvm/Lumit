use super::lighting::lighting_op;
use super::{scene, Realiser};
use crate::draw::{CompLayerDraw, DrawSource};
use lumit_gpu::fx::lighting::casters::{caster_sides, CasterPlane, Landing, FEW_CASTERS};
use lumit_gpu::fx::lighting::LightingLight;

impl Realiser<'_> {
    /// [`Self::shadow_casters`] from the pictures drawn so far in `order`,
    /// which [`models_last`] made: every layer's but the models', which cast
    /// none of these.
    #[allow(clippy::type_complexity)]
    pub(super) fn casters_so_far(
        &self,
        layers: &[CompLayerDraw],
        (order, drawn, grown): (&[usize], &[wgpu::Texture], &[(f32, f32)]),
        (width, height): (u32, u32),
        eye: [f32; 3],
    ) -> (
        Vec<lumit_gpu::fx::lighting::casters::ShadowCasters>,
        Vec<(Option<usize>, Option<usize>)>,
    ) {
        let none = self.transparent(1, 1);
        let mut textures = vec![none; layers.len()];
        let mut grows = vec![(1.0, 1.0); layers.len()];
        for ((&i, t), g) in order.iter().zip(drawn).zip(grown) {
            textures[i] = t.clone();
            grows[i] = *g;
        }
        self.shadow_casters(layers, &textures, &grows, width, height, eye)
    }

    /// Each layer's shadows: which run of 3D layers' casters it takes, and its
    /// own place among them. A 2D layer ends a run, as in After Effects, so
    /// the layers either side of one don't shade each other. The runs share
    /// the frame's budget for their squares.
    #[allow(clippy::type_complexity)]
    pub(super) fn shadow_casters(
        &self,
        layers: &[CompLayerDraw],
        textures: &[wgpu::Texture],
        grown: &[(f32, f32)],
        width: u32,
        height: u32,
        eye: [f32; 3],
    ) -> (
        Vec<lumit_gpu::fx::lighting::casters::ShadowCasters>,
        Vec<(Option<usize>, Option<usize>)>,
    ) {
        let mut plans = Vec::new();
        let mut start = 0;
        while start < layers.len() {
            let end = (start..layers.len())
                .find(|&i| !layers[i].three_d || layers[i].ends_run)
                .unwrap_or(layers.len());
            let run = start..end;
            if let Some(plan) = run_plan(
                &layers[run.clone()],
                &textures[run.clone()],
                &grown[run],
                eye,
            ) {
                plans.push((start, plan));
            }
            start = end + 1;
        }
        let share = SHADOW_BUDGET / plans.len().max(1) as u64;
        let all: usize = plans.iter().map(|(_, p)| p.kept.len()).sum();
        let room = |n: usize| {
            if all <= FEW_CASTERS {
                return share;
            }
            let each = (SHADOW_BUDGET / FEW_CASTERS as u64).min(MANY_BUDGET / all as u64);
            share.max(each * n as u64)
        };
        let frame = width.max(height).max(64).next_power_of_two();
        let mut sets = Vec::new();
        let mut each = vec![(None, None); layers.len()];
        for (start, plan) in plans {
            let casters: Vec<(&wgpu::Texture, CasterPlane)> = plan
                .kept
                .iter()
                .map(|&(i, p)| (&textures[start + i], p))
                .collect();
            let longest = casters
                .iter()
                .map(|(t, _)| t.width().max(t.height()))
                .max()
                .unwrap_or(0);
            // The picture fills three quarters of its square at most.
            let mut size = (longest.saturating_mul(4) / 3)
                .max(64)
                .next_power_of_two()
                .min(frame);
            let few = casters.len().min(FEW_CASTERS);
            let many = casters.len() > FEW_CASTERS;
            let room = if many { SHADOW_BUDGET } else { room(few) };
            while size > 64 && u64::from(size).pow(2) * 4 * 4 / 3 * few as u64 > room {
                size /= 2;
            }
            let sides = if many {
                let lands = Landing {
                    lights: &plan.lights,
                    points: &plan.points,
                    pitch: plan.pitch.min(1.0 / self.render_scale.max(1e-3)),
                    spread: plan.spread,
                };
                let room = MANY_BUDGET / all as u64 * casters.len() as u64;
                caster_sides(&casters, &lands, size, room)
            } else {
                vec![size; casters.len()]
            };
            let soft = (plan.spread, &plan.lights[..]);
            let Some(set) = self
                .fx
                .shadow_casters(&self.ctx, &casters, &sides, plan.encoded, soft)
            else {
                continue;
            };
            for (k, own) in plan.own.into_iter().enumerate() {
                each[start + k] = (Some(sets.len()), own);
            }
            sets.push(set);
        }
        (sets, each)
    }
}

/// How much video memory one frame's shadow casters may take between them,
/// shared out between the runs of 3D layers that cast.
const SHADOW_BUDGET: u64 = 96 << 20;

const MANY_BUDGET: u64 = 384 << 20;

struct RunPlan {
    kept: Vec<(usize, CasterPlane)>,
    own: Vec<Option<usize>>,
    /// Whether the comp lights the display-encoded picture.
    encoded: bool,
    /// The widest soft edge any light here gives a caster, comp pixels.
    spread: f32,
    lights: Vec<LightingLight>,
    points: Vec<[f32; 3]>,
    pitch: f32,
}

/// One run's casters and each layer's place among them: every one that can
/// shade a layer in the run. `None` when nothing in the run casts on anything.
fn run_plan(
    layers: &[CompLayerDraw],
    textures: &[wgpu::Texture],
    grown: &[(f32, f32)],
    eye: [f32; 3],
) -> Option<RunPlan> {
    use lumit_gpu::fx::lighting::{LightingShadows, DIFFUSION_SPREAD, MAX_STRETCH};
    let mut pitch = f32::INFINITY;
    let receivers: Vec<(usize, &CompLayerDraw, [[f32; 3]; 4])> = layers
        .iter()
        .zip(textures.iter().zip(grown))
        .enumerate()
        // A model isn't a plane: it casts none of these, and takes them by
        // its middle, below.
        .filter(|(_, (l, _))| l.material.accepts_shadows != LightingShadows::Off)
        .filter(|(_, (l, _))| !matches!(l.source, DrawSource::Model(_)))
        .filter_map(|(i, (l, (tex, g)))| {
            let op = lighting_op(l, (tex.width(), tex.height()), *g, eye, false)?;
            for step in [op.du, op.dv] {
                pitch = pitch.min(step.iter().map(|d| d * d).sum::<f32>().sqrt());
            }
            Some((i, l, op.corners(tex.width(), tex.height())))
        })
        .collect();
    let models: Vec<(&CompLayerDraw, [f32; 3])> = layers
        .iter()
        .filter(|l| l.material.accepts_shadows != LightingShadows::Off)
        .filter(|_| crate::model::display().takes_shadows())
        .filter_map(|l| Some((l, crate::model_layer::middle(l)?.to_array())))
        .collect();
    let mut kept: Vec<(usize, CasterPlane)> = Vec::new();
    for (i, ((l, tex), g)) in layers.iter().zip(textures).zip(grown).enumerate() {
        let model = matches!(l.source, DrawSource::Model(_)) || scene::draws_in_scene(l);
        if l.material.casts_shadows == LightingShadows::Off || l.opacity <= 0.0 || model {
            continue;
        }
        let plane = crate::build::shading::caster_plane(tex, l, *g);
        let reaches = |(r, l, corners): &(usize, &CompLayerDraw, [[f32; 3]; 4])| {
            *r != i
                && (scene::draws_in_scene(l)
                    || (l.lights.iter())
                        .any(|g| lumit_gpu::fx::lighting::may_shade(corners, g, &plane)))
        };
        if !models.is_empty() || receivers.iter().any(reaches) {
            kept.push((i, plane));
        }
    }
    if kept.is_empty() {
        return None;
    }
    let mut own = vec![None; layers.len()];
    for (k, (i, _)) in kept.iter().enumerate() {
        own[*i] = Some(k);
    }
    let mut lights: Vec<LightingLight> = Vec::new();
    for l in (receivers.iter().map(|(_, l, _)| *l))
        .chain(models.iter().map(|(l, _)| *l))
        .flat_map(|l| &l.lights)
        .filter(|g| g.shadow_darkness > 0.0)
    {
        if !lights.contains(l) {
            lights.push(*l);
        }
    }
    Some(RunPlan {
        kept,
        own,
        // The squares keep their colour the way the comp lights it.
        encoded: receivers.iter().any(|(_, l, _)| l.material.encoded),
        spread: lights
            .iter()
            .map(|g| g.shadow_diffusion * DIFFUSION_SPREAD * MAX_STRETCH)
            .fold(0.0, f32::max),
        lights,
        points: (receivers.iter().flat_map(|(_, _, c)| *c))
            .chain(models.iter().map(|(_, c)| *c))
            .collect(),
        pitch,
    })
}

pub(super) fn casts_shadows(layers: &[CompLayerDraw]) -> bool {
    use lumit_gpu::fx::lighting::LightingShadows as S;
    // A view showing the models themselves leaves them out of the shadows.
    let plain = !crate::model::display().takes_shadows();
    let mut layers = layers
        .iter()
        .filter(|l| !(plain && matches!(l.source, DrawSource::Model(_))));
    layers
        .clone()
        .any(|l| l.three_d && l.material.casts_shadows != S::Off)
        && layers.any(|l| {
            l.material.accepts_shadows != S::Off && l.lights.iter().any(|g| g.shadow_darkness > 0.0)
        })
}

/// A layer that is there only for its shadows, After Effects' Only: one that
/// casts them without being seen, or one showing only those that fall on it
/// when no light reaches it at all.
pub(super) fn shadow_only(l: &CompLayerDraw) -> bool {
    use lumit_gpu::fx::lighting::LightingShadows as S;
    // A holdout is only hidden behind its shadows, and a view showing the
    // models themselves shows them all.
    let plain = !crate::model::display().takes_shadows();
    let seen = matches!(&l.source, DrawSource::Model(m) if m.holdout || plain);
    !seen
        && (l.material.casts_shadows == S::Only
            || (l.material.accepts_shadows == S::Only && l.lights.is_empty()))
}

/// The order a segment's layers are drawn in: as they stack, but with
/// shadows the models last, so each has the casters of the 3D layers drawn
/// before it.
pub(super) fn models_last(layers: &[CompLayerDraw], shadowed: bool) -> Vec<usize> {
    let model = |i: &usize| shadowed && matches!(layers[*i].source, DrawSource::Model(_));
    let all = 0..layers.len();
    all.clone()
        .filter(|i| !model(i))
        .chain(all.filter(model))
        .collect()
}

pub(super) fn unpermute<T>(drawn: Vec<T>, order: &[usize]) -> Vec<T> {
    let mut back: Vec<Option<T>> = std::iter::repeat_with(|| None).take(drawn.len()).collect();
    for (t, &i) in drawn.into_iter().zip(order) {
        if let Some(slot) = back.get_mut(i) {
            *slot = Some(t);
        }
    }
    back.into_iter().flatten().collect()
}
