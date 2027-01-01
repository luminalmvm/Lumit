use std::sync::Arc;

use lumit_core::fx::effects::particulate::systems::part_of;
use lumit_core::fx::phys::emit_plan::{self, Walk};
use lumit_core::fx::phys::living::Living;
use lumit_core::fx::phys::timeline::Timing;
use lumit_core::model::EffectInstance;
use lumit_gpu::fx::phys_sim::PhysWork;
use lumit_gpu::GpuContext;

use super::phys::{self, Live};
use super::phys_kept;
use super::{Source, KEEP_EVERY, SAY_WALKING_AFTER_MS};

pub(super) struct Joint<'a> {
    members: Vec<Source<'a>>,
    names: Vec<[u8; 32]>,
    air: [u8; 32],
    me: usize,
}

pub(super) fn of<'a>(src: &Source<'a>) -> Option<Joint<'a>> {
    let heads: Vec<_> = src.layer.effects.iter().filter_map(part_of).collect();
    let group = part_of(src.inst).or_else(|| heads.contains(&src.inst.id).then_some(src.inst.id));
    let ours = |e: &EffectInstance| match group {
        Some(h) => e.id == h || part_of(e) == Some(h),
        None => part_of(e).is_none() && !heads.contains(&e.id),
    };
    let stack: Vec<Source<'a>> = src
        .layer
        .effects
        .iter()
        .filter(|e| e.enabled && e.effect.match_name == "particulate" && ours(e))
        .map(|inst| Source {
            doc: src.doc,
            comp: src.comp,
            layer: src.layer,
            inst,
            clone: src.clone,
            dt: src.dt,
        })
        .collect();
    let firsts: Vec<_> = stack
        .iter()
        .map(|s| phys::settings_at(s, 0))
        .collect::<Option<_>>()?;
    let owner = firsts.iter().enumerate().position(|(i, s)| {
        s.atmos_model != 0 && (group.is_none() || i == 0 || s.atmos_shared != 0)
    })?;
    let members: Vec<Source<'a>> = stack
        .into_iter()
        .zip(&firsts)
        .enumerate()
        .filter(|(i, (_, s))| *i == owner || (*i > owner && s.atmos_shared != 0))
        .map(|(_, (m, _))| m)
        .collect();
    let mapped = firsts.iter().any(super::maps::wanted);
    let me = members.iter().position(|m| m.inst.id == src.inst.id)?;
    if members.len() < 2 || mapped {
        return None;
    }
    let own: Vec<[u8; 32]> = members.iter().map(phys::name_of).collect();
    let mut h = blake3::Hasher::new_derive_key("lumit physical joint 1");
    for name in &own {
        h.update(name);
    }
    let air = *h.finalize().as_bytes();
    let names = own
        .iter()
        .map(|name| {
            let mut h = blake3::Hasher::new_derive_key("lumit physical joint member 1");
            h.update(&air);
            h.update(name);
            *h.finalize().as_bytes()
        })
        .collect();
    Some(Joint {
        members,
        names,
        air,
        me,
    })
}

impl Joint<'_> {
    pub(super) fn me(&self) -> ([u8; 32], [u8; 32]) {
        let name = self.names.get(self.me).copied().unwrap_or(self.air);
        (name, self.air)
    }
}

pub(super) fn air_name(src: &Source<'_>) -> [u8; 32] {
    of(src).map_or_else(|| phys::name_of(src), |j| j.air)
}

struct Member<'a> {
    src: &'a Source<'a>,
    timing: Timing,
    start: Walk,
    live: Live,
}

fn frame_of(m: &Member<'_>) -> Option<i64> {
    m.live.walk.map(|w| w.clock.frame)
}

fn give_back(ctx: &GpuContext, members: Vec<Member<'_>>) {
    for m in members {
        phys::give_back(ctx, m.live);
    }
}

fn synced(
    ctx: &GpuContext,
    members: &mut [Member<'_>],
    names: &[[u8; 32]],
    air: &[u8; 32],
    target: i64,
) -> i64 {
    let (Some(lead), Some(name)) = (members.first(), names.first()) else {
        return target;
    };
    let (owner, begin, here) = (lead.src, lead.start.clock.frame, frame_of(lead));
    for m in members.iter_mut() {
        phys_kept::landed(ctx, &mut m.live);
    }
    let first = members
        .iter()
        .map(|m| m.start.clock.frame)
        .min()
        .unwrap_or(begin);
    let air_at = |k: i64| k < begin || super::phys_air::at(ctx, owner, air, k, begin);
    let started = |m: &Member<'_>, k: i64| m.start.clock.frame <= k;
    let here = here.filter(|f| {
        *f <= target
            && members
                .iter()
                .all(|m| !started(m, *f) || frame_of(m) == Some(*f))
    });
    let kept = phys_kept::kept_frames(ctx, name, (target, here.unwrap_or(first - 1) + 1), true)
        .into_iter()
        .find_map(|k| {
            let all: Option<Vec<_>> = members
                .iter()
                .zip(names)
                .filter(|(m, _)| started(m, k))
                .map(|(m, name)| phys_kept::kept_at(ctx, name, k, &m.live.work))
                .collect();
            all.filter(|_| air_at(k)).map(|all| (k, all))
        });
    let at = if let Some((k, all)) = kept {
        let mut all = all.into_iter();
        for m in members.iter_mut().filter(|m| started(m, k)) {
            if let Some(kept) = all.next() {
                m.live.work.restore(ctx, &kept.buffer);
                m.live.walk = Some(kept.walk);
                m.live.living = Living::known(&kept.walk);
            }
        }
        Some(k)
    } else {
        here.filter(|f| air_at(*f))
    };
    for m in members.iter_mut() {
        if at.is_none_or(|k| !started(m, k)) {
            m.live.work.clear(ctx);
            m.live.walk = Some(m.start);
            m.live.living = Living::known(&m.start);
        }
    }
    at.unwrap_or(first)
}

pub(super) fn walked(
    ctx: &GpuContext,
    joint: &Joint<'_>,
    target: i64,
) -> Option<(Arc<PhysWork>, Walk, Living)> {
    let pipes = phys::pipes(ctx)?;
    let mut members = Vec::new();
    for (src, name) in joint.members.iter().zip(&joint.names) {
        let first = phys::settings_at(src, 0);
        let live = first
            .as_ref()
            .and_then(|s| phys::take_live(ctx, name, phys::cap_of(src, s)));
        let (Some(first), Some(live)) = (first, live) else {
            give_back(ctx, members);
            return None;
        };
        let timing = emit_plan::timing(src.comp.frame_rate, &first);
        let start = Walk::start(&timing);
        members.push(Member {
            src,
            timing,
            start,
            live,
        });
    }
    let air = &joint.air;
    let lead = members.first().map(|m| (m.src, m.start.clock.frame));
    let (owner_src, begin) = lead?;
    let from = synced(ctx, &mut members, &joint.names, air, target);
    let target = target.max(from);
    let mut work = 0u64;
    let began = web_time::Instant::now();
    for f in from..target {
        if began.elapsed().as_millis() >= SAY_WALKING_AFTER_MS {
            crate::profile::report_walk((f - from) as f32 / (target - from).max(1) as f32);
        }
        if f == begin && !super::phys_air::at(ctx, owner_src, air, f, begin) {
            phys::refuse(ctx, super::phys_air::refusal(ctx, owner_src));
            give_back(ctx, members);
            return None;
        }
        let owner = members.first().and_then(|m| m.live.walk);
        let mut whole = !crate::cancel::requested();
        for m in members.iter_mut().filter(|m| frame_of(m) == Some(f)) {
            let next = whole
                .then(|| {
                    let stop = &crate::cancel::requested;
                    phys::frame_on(
                        ctx,
                        &pipes,
                        m.src,
                        &m.timing,
                        &mut m.live,
                        None,
                        &mut work,
                        stop,
                        (air, false),
                    )
                })
                .flatten();
            whole = next.is_some();
            if let Some(next) = next {
                m.live.walk = Some(next);
            }
        }
        if !whole {
            super::phys_air::spoilt(ctx, air);
            if crate::cancel::requested() {
                crate::cancel::cut_short();
            }
            give_back(ctx, members);
            return None;
        }
        let lead = members.first().zip(owner.filter(|w| w.clock.frame == f));
        let ready = lead.and_then(|(m, w)| Some((m, w, phys::settings_at(m.src, f)?)));
        if let Some((owner, walk, settings)) = ready {
            let (next, plan) = walk.next(&owner.timing, settings, &[], owner.live.work.cap);
            let particles: Vec<_> = members
                .iter()
                .map(|m| (&m.live.work.state, m.live.work.cap))
                .collect();
            let grid =
                super::phys_air::step(ctx, owner.src, air, f, next.clock.frame, &plan, &particles);
            phys::spend(ctx, &mut work, grid);
        }
        if (f + 1) % KEEP_EVERY == 0 {
            for m in members.iter_mut().filter(|m| frame_of(m) == Some(f + 1)) {
                phys_kept::keep(ctx, &mut m.live);
            }
        }
    }
    for m in &members {
        let shown = target + super::phys_box::offset_frames(m.src);
        let steps = target - from;
        super::alive::note(
            ctx,
            (m.src.inst.id, shown),
            &m.live.work.state,
            began,
            steps,
        );
    }
    let work = members.get(joint.me).and_then(|m| {
        Some((
            Arc::clone(&m.live.work),
            m.live.walk?,
            m.live.living.clone(),
        ))
    });
    give_back(ctx, members);
    work
}
