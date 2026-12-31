//! A comp's layer groups as the Timeline's read model holds them.

use uuid::Uuid;

use super::{
    BridgeError, BridgeGroupDelete, BridgeGroupDrop, BridgeGroupPrecompose, BridgeLayerGroup,
    BridgeRational, CompositionReference,
};
use flutter_rust_bridge::frb;
use lumit_core::group::clock_table::clock_table;
use lumit_core::group::retime::{moment_shown, GroupClocks};
use lumit_core::group::{order::GroupOrder, GroupPosition, LayerGroup};
use lumit_core::model::Composition;
use lumit_core::ops::{Op, OpError};
use lumit_core::time::CompTime;

#[derive(Debug, Clone)]
#[frb(non_opaque)]
pub struct BridgeShownFrames {
    pub layers: Vec<Uuid>,
    pub times: Vec<BridgeRational>,
}

#[derive(Debug, Clone)]
#[frb(non_opaque)]
pub struct BridgeGroupClock {
    pub layers: Vec<Uuid>,
    pub groups: Vec<Uuid>,
    pub comp_frames: Vec<f64>,
    pub own_frames: Vec<f64>,
}

struct ClockStack<'a> {
    chain: Vec<&'a LayerGroup>,
    layers: Vec<Uuid>,
    groups: Vec<Uuid>,
}

fn clock_stacks<'a>(comp: &'a Composition, clocks: &GroupClocks<'a>) -> Vec<ClockStack<'a>> {
    let mut stacks: Vec<ClockStack> = Vec::new();
    let mut add = |chain: Vec<&'a LayerGroup>, layer: Option<Uuid>, group: Option<Uuid>| {
        if chain.is_empty() {
            return;
        }
        let same = |stack: &&mut ClockStack| {
            let ids = stack.chain.iter().map(|g| g.id);
            ids.eq(chain.iter().map(|g| g.id))
        };
        match stacks.iter_mut().find(same) {
            Some(stack) => {
                stack.layers.extend(layer);
                stack.groups.extend(group);
            }
            None => stacks.push(ClockStack {
                chain,
                layers: layer.into_iter().collect(),
                groups: group.into_iter().collect(),
            }),
        }
    };
    if clocks.is_empty() {
        return stacks;
    }
    for layer in &comp.layers {
        add(clocks.groups(layer.id).to_vec(), Some(layer.id), None);
    }
    let spans = GroupOrder::spans(comp).unwrap_or_default();
    for span in &spans {
        let Some(member) = comp.layers.get(span.start..span.end).and_then(<[_]>::first) else {
            continue;
        };
        let above = |g: &&&LayerGroup| spans.iter().any(|s| s.id == g.id && s.depth < span.depth);
        let chain = clocks.groups(member.id).iter().filter(above);
        add(chain.copied().collect(), None, Some(span.id));
    }
    stacks
}

impl CompositionReference {
    #[frb(sync)]
    pub fn group_clocks(&self) -> Result<Vec<BridgeGroupClock>, BridgeError> {
        let comp = self.composition()?;
        let clocks = GroupClocks::new(&comp);
        let fps = comp.frame_rate.fps();
        let end = comp.duration.0.to_f64();
        Ok(clock_stacks(&comp, &clocks)
            .into_iter()
            .map(|stack| {
                let table = clock_table(&stack.chain, end, 1.0 / fps);
                BridgeGroupClock {
                    layers: stack.layers,
                    groups: stack.groups,
                    comp_frames: table.iter().map(|p| p[0] * fps).collect(),
                    own_frames: table.iter().map(|p| p[1] * fps).collect(),
                }
            })
            .collect())
    }

    #[frb(sync)]
    pub fn shown_frames(
        &self,
        first: i64,
        count: u32,
    ) -> Result<Vec<BridgeShownFrames>, BridgeError> {
        let comp = self.composition()?;
        let clocks = GroupClocks::new(&comp);
        let stacks = clock_stacks(&comp, &clocks);
        let count = (count as usize).min(super::TIME_SPAN_MAX) as i64;
        Ok(stacks
            .into_iter()
            .filter_map(|ClockStack { layers, .. }| {
                let layer = *layers.first()?;
                let shown: Vec<CompTime> = (0..count)
                    .map_while(|i| moment_shown(&comp, &clocks, layer, first.checked_add(i)?))
                    .collect();
                Some(BridgeShownFrames {
                    layers,
                    times: shown
                        .iter()
                        .map(|t| crate::api::layer::rational_of(t.0))
                        .collect(),
                })
            })
            .collect())
    }
}

/// The comp's groups as the Timeline draws them — resolved once per read
/// model, never per row.
pub(super) fn read_groups(comp: &Composition) -> Vec<BridgeLayerGroup> {
    let groups: std::collections::HashMap<_, _> = comp.groups.iter().map(|g| (g.id, g)).collect();
    GroupOrder::spans(comp)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|span| {
            let g = groups.get(&span.id)?;
            let held = comp.layers.get(span.start..span.end)?;
            let members: Vec<Uuid> = held.iter().map(|layer| layer.id).collect();
            Some(BridgeLayerGroup {
                id: g.id,
                name: g.name.clone(),
                parent: span.parent,
                stack_index: span.start as u32,
                depth: span.depth as u32,
                pass_through: g.pass_through,
                retime: g.retime.as_ref().map(|curve| {
                    crate::api::effect::BridgeScalar::read_at(
                        curve,
                        lumit_core::time::Rational::ZERO,
                    )
                }),
                can_pass_through: g.effects.iter().all(|effect| {
                    lumit_core::group::supports_pass_through(&effect.effect.match_name)
                }),
                label: g.label,
                in_frame: held
                    .iter()
                    .map(|l| comp.frame_rate.frame_from(l.in_point))
                    .min()
                    .unwrap_or(0),
                out_frame: held
                    .iter()
                    .map(|l| comp.frame_rate.frame_from(l.out_point))
                    .max()
                    .unwrap_or(0),
                visible: held.iter().all(|l| l.switches.visible),
                audible: held.iter().all(|l| l.switches.audible),
                solo: !held.is_empty() && held.iter().all(|l| l.switches.solo),
                locked: !held.is_empty() && held.iter().all(|l| l.switches.locked),
                members,
                // Resolve time is comp time: a group has no start
                // offset, so the listing's offset is zero.
                effects: g
                    .effects
                    .iter()
                    .map(|e| {
                        crate::api::effect::read_instance_info(
                            e,
                            lumit_core::time::Rational::ZERO,
                            false,
                        )
                    })
                    .collect(),
            })
        })
        .collect()
}

pub(super) fn create_group(
    comp: &Composition,
    before: Option<Uuid>,
    name: String,
) -> Result<(Uuid, Op), OpError> {
    let order = GroupOrder::read(comp)?;
    let position = match before {
        Some(id) => order.position(id).ok_or(OpError::InvalidGroup)?,
        None => GroupPosition {
            parent: None,
            index: 0,
        },
    };
    let id = Uuid::now_v7();
    Ok((
        id,
        Op::GroupLayers {
            comp: comp.id,
            index: comp.groups.len(),
            group: Box::new(LayerGroup {
                id,
                name,
                label: 0,
                position: Some(position),
                pass_through: true,
                retime: None,
                members: Vec::new(),
                effects: Vec::new(),
            }),
        },
    ))
}

pub(super) fn move_group_entries(
    comp: &Composition,
    entries: Vec<Uuid>,
    target: Uuid,
    drop: BridgeGroupDrop,
) -> Result<Option<Op>, OpError> {
    if entries.is_empty() || (drop != BridgeGroupDrop::Outside && entries.contains(&target)) {
        return Ok(None);
    }
    let order = GroupOrder::read(comp)?;
    let anchor = order.position(target).ok_or(OpError::InvalidGroup)?;
    let (parent, limit) = match drop {
        BridgeGroupDrop::Inside => (Some(target), usize::MAX),
        BridgeGroupDrop::Before => (anchor.parent, anchor.index),
        BridgeGroupDrop::After => (anchor.parent, anchor.index + 1),
        BridgeGroupDrop::Outside => {
            let Some(parent) = anchor.parent else {
                return Ok(None);
            };
            let outer = order.position(parent).ok_or(OpError::InvalidGroup)?;
            (outer.parent, outer.index + 1)
        }
    };
    let siblings = order.siblings(parent).ok_or(OpError::UnknownGroup)?;
    let selected: std::collections::HashSet<_> = entries.iter().copied().collect();
    let index = siblings
        .iter()
        .take(limit)
        .filter(|id| !selected.contains(id))
        .count();
    let current: Vec<_> = siblings
        .iter()
        .copied()
        .filter(|id| selected.contains(id))
        .collect();
    if current.len() == entries.len()
        && siblings.get(index..index + current.len()) == Some(current.as_slice())
    {
        return Ok(None);
    }
    Ok(Some(Op::MoveGroupEntries {
        comp: comp.id,
        entries,
        position: GroupPosition { parent, index },
    }))
}

impl CompositionReference {
    #[frb(sync)]
    pub fn group_layers(&self, layer_ids: Vec<Uuid>, name: String) -> Result<Uuid, BridgeError> {
        let comp = self.composition()?;
        let group = lumit_core::group::LayerGroup {
            id: Uuid::now_v7(),
            name,
            label: 0,
            position: None,
            pass_through: true,
            retime: None,
            members: layer_ids,
            effects: Vec::new(),
        };
        let id = group.id;
        let proj = self.project()?;
        let proj = proj.write().map_err(|_| BridgeError::WriteFailed)?;
        proj.store
            .commit(lumit_core::ops::Op::GroupLayers {
                comp: self.id,
                index: comp.groups.len(),
                group: Box::new(group),
            })
            .map_err(BridgeError::OpError)?;
        Ok(id)
    }

    #[frb(sync)]
    pub fn duplicate_layer_group(&self, group: Uuid) -> Result<Uuid, BridgeError> {
        let project = self.project()?;
        let project = project.write().map_err(|_| BridgeError::WriteFailed)?;
        let snapshot = project.store.snapshot();
        let comp = snapshot.comp(self.id).ok_or(BridgeError::InvalidComp)?;
        let follow = |old: &[_], copies: &mut [_]| {
            lumit_render::passes::follow_copies(&snapshot, old, copies);
        };
        let (id, op) = lumit_core::group::order::GroupOrder::duplicate_group(comp, group, follow)
            .map_err(BridgeError::OpError)?;
        project.store.commit(op).map_err(BridgeError::OpError)?;
        Ok(id)
    }

    #[frb(sync)]
    pub fn delete_layer_group(&self, group: Uuid) -> Result<BridgeGroupDelete, BridgeError> {
        let project = self.project()?;
        let project = project.write().map_err(|_| BridgeError::WriteFailed)?;
        let snapshot = project.store.snapshot();
        let comp = snapshot.comp(self.id).ok_or(BridgeError::InvalidComp)?;
        let op = GroupOrder::delete_group(comp, group).map_err(BridgeError::OpError)?;
        let op = crate::freed::in_place(&project.store, &snapshot, op);
        match project.store.commit(op) {
            Ok(_) => Ok(BridgeGroupDelete::Deleted),
            Err(OpError::LayerLocked) => Ok(BridgeGroupDelete::Locked),
            Err(error) => Err(BridgeError::OpError(error)),
        }
    }

    #[frb(sync)]
    pub fn precompose_group_choice(
        &self,
        group: Uuid,
    ) -> Result<BridgeGroupPrecompose, BridgeError> {
        let comp = self.composition()?;
        match crate::edits::can_precompose_group_contents(&comp, group) {
            Ok(true) => Ok(BridgeGroupPrecompose::GroupOrLayers),
            Ok(false) => Ok(BridgeGroupPrecompose::GroupOnly),
            Err(OpError::LayerLocked) => Ok(BridgeGroupPrecompose::Locked),
            Err(error) => Err(BridgeError::OpError(error)),
        }
    }

    #[frb(sync)]
    pub fn set_group_name(&self, group: Uuid, name: String) -> Result<(), BridgeError> {
        let proj = self.project()?;
        let proj = proj.write().map_err(|_| BridgeError::WriteFailed)?;
        proj.store
            .commit(lumit_core::ops::Op::SetGroupName {
                comp: self.id,
                group,
                name,
            })
            .map_err(BridgeError::OpError)?;
        Ok(())
    }

    #[frb(sync)]
    pub fn set_group_label(&self, group: Uuid, label: u8) -> Result<(), BridgeError> {
        let proj = self.project()?;
        let proj = proj.write().map_err(|_| BridgeError::WriteFailed)?;
        proj.store
            .commit(lumit_core::ops::Op::SetGroupLabel {
                comp: self.id,
                group,
                label,
            })
            .map_err(BridgeError::OpError)?;
        Ok(())
    }

    #[frb(sync)]
    pub fn create_layer_group(
        &self,
        name: String,
        before: Option<Uuid>,
    ) -> Result<Uuid, BridgeError> {
        let project = self.project()?;
        let project = project.write().map_err(|_| BridgeError::WriteFailed)?;
        let snapshot = project.store.snapshot();
        let comp = snapshot
            .comp(self.id)
            .ok_or(BridgeError::OpError(lumit_core::ops::OpError::UnknownComp))?;
        let (id, op) = create_group(comp, before, name).map_err(BridgeError::OpError)?;
        project.store.commit(op).map_err(BridgeError::OpError)?;
        Ok(id)
    }

    #[frb(sync)]
    pub fn move_group_entries(
        &self,
        entries: Vec<Uuid>,
        target: Uuid,
        drop: BridgeGroupDrop,
    ) -> Result<(), BridgeError> {
        let project = self.project()?;
        let project = project.write().map_err(|_| BridgeError::WriteFailed)?;
        let snapshot = project.store.snapshot();
        let comp = snapshot
            .comp(self.id)
            .ok_or(BridgeError::OpError(lumit_core::ops::OpError::UnknownComp))?;
        if let Some(op) =
            move_group_entries(comp, entries, target, drop).map_err(BridgeError::OpError)?
        {
            project.store.commit(op).map_err(BridgeError::OpError)?;
        }
        Ok(())
    }

    #[frb(sync)]
    pub fn set_group_pass_through(&self, group: Uuid, enabled: bool) -> Result<(), BridgeError> {
        let comp = self.composition()?;
        let g = comp
            .groups
            .iter()
            .find(|g| g.id == group)
            .ok_or(BridgeError::OpError(lumit_core::ops::OpError::UnknownGroup))?;
        if g.pass_through == enabled {
            return Ok(());
        }
        let proj = self.project()?;
        let proj = proj.write().map_err(|_| BridgeError::WriteFailed)?;
        proj.store
            .commit(lumit_core::ops::Op::SetGroupPassThrough {
                comp: self.id,
                group,
                enabled,
            })
            .map_err(BridgeError::OpError)?;
        Ok(())
    }

    #[frb(sync)]
    pub fn group_pass_through_effects() -> Vec<String> {
        lumit_core::fx::catalogue::BUILTIN_DEFS
            .builtins()
            .chain(lumit_core::fx::styles::offered())
            .map(|def| def.schema().match_name)
            .filter(|name| lumit_core::group::supports_pass_through(name))
            .map(str::to_owned)
            .collect()
    }

    #[frb(sync)]
    pub fn set_group_retime(
        &self,
        group: Uuid,
        enabled: bool,
        value: Option<crate::api::effect::BridgeScalar>,
    ) -> Result<(), BridgeError> {
        let comp = self.composition()?;
        let clock = lumit_core::time::Rational::ZERO;
        let mut retime =
            enabled.then(|| lumit_core::model::Layer::identity_retime(clock, comp.duration.0));
        if let (Some(scalar), Some(curve)) = (value, &mut retime) {
            let animation = scalar.animation_at(clock)?;
            scalar.put(curve, animation, clock);
        }
        let project = self.project()?;
        let project = project.write().map_err(|_| BridgeError::WriteFailed)?;
        project
            .store
            .commit(lumit_core::ops::Op::SetGroupRetime {
                comp: self.id,
                group,
                retime,
            })
            .map_err(BridgeError::OpError)?;
        Ok(())
    }
}
