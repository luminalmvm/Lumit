use super::*;

impl CompositionReference {
    /// Fold the given layers into a new group and answer its id.
    ///
    /// Refused with [`BridgeError::OpError`] when they are not an unbroken run
    /// of the stack, or when one of them is already in a group — see
    /// [`lumit_core::group`] for why a scattered group cannot be drawn
    /// honestly. The Timeline says so rather than rearranging the stack: a
    /// group must never move a layer.
    ///
    /// The name is the caller's, so the one place that decides what an untitled
    /// group is called is the interface, in the reader's own language.
    #[frb(sync)]
    pub fn group_layers(&self, layer_ids: Vec<Uuid>, name: String) -> Result<Uuid, BridgeError> {
        let comp = self.composition()?;
        let group = lumit_core::group::LayerGroup {
            id: Uuid::now_v7(),
            name,
            label: 0,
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

    /// Take a group's fold away. Every layer it held stays exactly where and
    /// what it was; only the band goes.
    #[frb(sync)]
    pub fn ungroup(&self, group: Uuid) -> Result<(), BridgeError> {
        let proj = self.project()?;
        let proj = proj.write().map_err(|_| BridgeError::WriteFailed)?;
        proj.store
            .commit(lumit_core::ops::Op::UngroupLayers {
                comp: self.id,
                group,
            })
            .map_err(BridgeError::OpError)?;
        Ok(())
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

    /// A group header's effect stack as staged copies (docs/impl/
    /// group-effects.md §6), exactly as `LayerReference::get_effects`
    /// hands out a layer's: ordinary
    /// [`BridgeEffectInstance`](crate::api::effect::BridgeEffectInstance)
    /// handles, so `get_value` / `set_value` and the
    /// staged commit through `LayerReference::set_effects` — which routes a
    /// group instance to [`lumit_core::ops::Op::SetGroupEffects`] by the shared
    /// instance lookup — work on a header row unchanged. Offset zero: a group
    /// resolves at comp time.
    #[frb(sync)]
    pub fn get_group_effects(
        &self,
        group: Uuid,
    ) -> Result<Vec<crate::api::effect::BridgeEffectInstance>, BridgeError> {
        let comp = self.composition()?;
        let g = comp
            .groups
            .iter()
            .find(|g| g.id == group)
            .ok_or(BridgeError::OpError(lumit_core::ops::OpError::UnknownGroup))?;
        Ok(g.effects
            .iter()
            .map(|e| {
                crate::api::effect::BridgeEffectInstance::new(
                    e.clone(),
                    lumit_core::time::Rational::ZERO,
                )
            })
            .collect())
    }

    /// Append the built-in effect named `name` to a group header's stack — the
    /// group arm of `LayerReference::add_effect`, and the same road every
    /// Add-effect surface drives.
    ///
    /// A **driver** is refused: a group carries no graph for the node to land
    /// on (the v1 boundary), and silently dropping it on some
    /// member would be an edit nobody asked for. Self-pointing layer
    /// references are pointed at the group itself, which the render reads as
    /// "the unit's own picture" — the Lens flare's natural matte.
    #[frb(sync)]
    pub fn add_group_effect(&self, group: Uuid, name: String) -> Result<(), BridgeError> {
        let comp = self.composition()?;
        let g = comp
            .groups
            .iter()
            .find(|g| g.id == group)
            .ok_or(BridgeError::OpError(lumit_core::ops::OpError::UnknownGroup))?;
        if lumit_core::fx::catalogue::BUILTIN_DEFS
            .get(&name)
            .is_some_and(|def| def.schema().category.is_driver())
        {
            return Err(BridgeError::UnknownEffectName);
        }
        let mut instance = lumit_core::fx::builtins::instantiate_for_raster(
            &name,
            f64::from(comp.width),
            f64::from(comp.height),
        )
        .ok_or(BridgeError::UnknownEffectName)?;
        lumit_core::fx::builtins::point_self_layer_params_at(&mut instance, group);
        let mut effects = g.effects.clone();
        effects.push(instance);
        let proj = self.project()?;
        let proj = proj.write().map_err(|_| BridgeError::WriteFailed)?;
        proj.store
            .commit(lumit_core::ops::Op::SetGroupEffects {
                comp: self.id,
                group,
                effects,
            })
            .map_err(BridgeError::OpError)?;
        Ok(())
    }

    /// Set one switch on **every member** of a group, as one undo step.
    ///
    /// The broadcast the group header's switch cells perform: the face reads on
    /// only when all of them are on ([`BridgeLayerGroup::visible`] and friends),
    /// so one press makes the whole group agree rather than flipping each
    /// member's own state and leaving a mixed group mixed.
    ///
    /// A member already in the wanted state contributes no op, so pressing a
    /// group whose members half agree is one small batch, and a group already
    /// wholly set commits nothing at all rather than an empty undo step.
    #[frb(sync)]
    pub fn set_group_switch(
        &self,
        group: Uuid,
        switch: BridgeGroupSwitch,
        on: bool,
    ) -> Result<(), BridgeError> {
        let comp = self.composition()?;
        let stack: Vec<Uuid> = comp.layers.iter().map(|l| l.id).collect();
        let Some(g) = comp.groups.iter().find(|g| g.id == group) else {
            return Err(BridgeError::OpError(lumit_core::ops::OpError::UnknownGroup));
        };
        let members = lumit_core::group::drawn_members(&stack, g);
        let switch = match switch {
            BridgeGroupSwitch::Visible => BridgeLayerSwitch::Visible,
            BridgeGroupSwitch::Audible => BridgeLayerSwitch::Audible,
            BridgeGroupSwitch::Solo => BridgeLayerSwitch::Solo,
            BridgeGroupSwitch::Locked => BridgeLayerSwitch::Locked,
        };
        let ops: Vec<lumit_core::ops::Op> = comp
            .layers
            .iter()
            .filter(|l| members.contains(&l.id))
            .filter_map(|l| switches::layer_switch_op(self.id, l, switch, on))
            .collect();
        if ops.is_empty() {
            return Ok(());
        }
        let proj = self.project()?;
        let proj = proj.write().map_err(|_| BridgeError::WriteFailed)?;
        proj.store
            .commit(lumit_core::ops::Op::Batch { ops })
            .map_err(BridgeError::OpError)?;
        Ok(())
    }

    /// Set one switch on **every given layer**, as one undo step —
    /// what a switch cell clicked on a multi-selection commits. Every
    /// layer takes the same `on`, the clicked row's new state, so a column of
    /// mixed eyes comes out even; a layer already there contributes no op, and
    /// a batch with nothing to do commits nothing at all.
    ///
    /// `clicked` names the row the click landed on, and it alone keeps its
    /// refusal rules: a locked *sibling* (or, for the adjustment switch, a
    /// sibling with no picture to set aside) silently drops out of the batch —
    /// exactly what the old one-call-per-layer loop's `try`/`catch` did — but
    /// the clicked row's own refusal is the whole call's, and nothing commits.
    #[frb(sync)]
    pub fn set_switch_on_layers(
        &self,
        clicked: Uuid,
        layers: Vec<Uuid>,
        switch: BridgeLayerSwitch,
        on: bool,
    ) -> Result<(), BridgeError> {
        use lumit_core::model::LayerKind;
        let comp = self.composition()?;
        let wanted: std::collections::HashSet<Uuid> = layers.into_iter().collect();
        let mut ops = Vec::new();
        // Layers *born* adjustments being switched off: each needs a
        // picture back, so their ops are a batch-within-the-batch built below.
        let mut born_off = Vec::new();
        for l in comp.layers.iter().filter(|l| wanted.contains(&l.id)) {
            // The lock's own list (`ops::lock_guards`): a locked layer still
            // takes its lock and its shy, and refuses every other switch.
            if l.switches.locked
                && !matches!(switch, BridgeLayerSwitch::Locked | BridgeLayerSwitch::Shy)
            {
                if l.id == clicked {
                    return Err(BridgeError::OpError(lumit_core::ops::OpError::LayerLocked));
                }
                continue;
            }
            if matches!(switch, BridgeLayerSwitch::Adjustment) {
                if !l.can_adjust() {
                    if l.id == clicked {
                        return Err(BridgeError::NotConvertible);
                    }
                    continue;
                }
                if !on && l.is_adjustment() && matches!(l.kind, LayerKind::Adjustment) {
                    born_off.push(l.id);
                    continue;
                }
            }
            if let Some(op) = switches::layer_switch_op(self.id, l, switch, on) {
                ops.push(op);
            }
        }
        if !born_off.is_empty() {
            // One fresh white solid for the whole batch, shared by every layer
            // that needs a picture back — a solid is an asset many layers may
            // point at, and one click should leave one asset behind.
            let (def, _, mut solid) = {
                let proj = self.project()?;
                let state = proj.read().map_err(|_| BridgeError::ReadFailed)?;
                crate::edits::white_solid_ops(&state.store.snapshot(), comp.width, comp.height)
            };
            ops.append(&mut solid);
            for layer in born_off {
                ops.push(lumit_core::ops::Op::SetLayerKind {
                    comp: self.id,
                    layer,
                    kind: Box::new(LayerKind::Solid { def }),
                });
                ops.push(lumit_core::ops::Op::SetLayerAdjustment {
                    comp: self.id,
                    layer,
                    adjustment: false,
                });
            }
        }
        if ops.is_empty() {
            return Ok(());
        }
        // A single-layer click stays its own op, so the undo journal keeps the
        // op's own name rather than a batch around one entry.
        let op = if ops.len() == 1 {
            ops.remove(0)
        } else {
            lumit_core::ops::Op::Batch { ops }
        };
        let proj = self.project()?;
        let proj = proj.write().map_err(|_| BridgeError::WriteFailed)?;
        proj.store.commit(op).map_err(BridgeError::OpError)?;
        Ok(())
    }

    /// Take away **every group the given layers touch**, as one undo step —
    /// what Ctrl+Shift+G on a multi-selection commits. Answers whether
    /// anything went; one undo restores every band in its old slot,
    /// because [`lumit_core::ops::Op::UngroupLayers`]'s inverse carries it.
    #[frb(sync)]
    pub fn ungroup_selection(&self, layer_ids: Vec<Uuid>) -> Result<bool, BridgeError> {
        let comp = self.composition()?;
        let ids: std::collections::HashSet<Uuid> = layer_ids.into_iter().collect();
        let mut ops: Vec<lumit_core::ops::Op> = comp
            .groups
            .iter()
            .filter(|g| g.members.iter().any(|m| ids.contains(m)))
            .map(|g| lumit_core::ops::Op::UngroupLayers {
                comp: self.id,
                group: g.id,
            })
            .collect();
        if ops.is_empty() {
            return Ok(false);
        }
        let op = if ops.len() == 1 {
            ops.remove(0)
        } else {
            lumit_core::ops::Op::Batch { ops }
        };
        let proj = self.project()?;
        let proj = proj.write().map_err(|_| BridgeError::WriteFailed)?;
        proj.store.commit(op).map_err(BridgeError::OpError)?;
        Ok(true)
    }

    /// Slide every member of a group along the timeline by `delta` frames, as
    /// one undo step — what dragging the group's combined bar commits.
    ///
    /// A **move**, never a trim: each member's in point, out point and start
    /// offset all travel together, so the group's contents keep their timing
    /// relative to one another and to themselves. That is the same arithmetic
    /// one bar's own move drag does, applied to the run at once.
    ///
    /// A drag that would carry any member's in point before comp zero is
    /// clamped to the earliest one that fits, so the group stops at the wall
    /// with its shape intact instead of accordioning against it. A locked
    /// member refuses on its way through the batch, and the batch is
    /// all-or-nothing — so a group holding a locked layer does not move at all,
    /// which is the honest reading of a lock.
    #[frb(sync)]
    pub fn shift_group(&self, group: Uuid, delta: i64) -> Result<(), BridgeError> {
        let comp = self.composition()?;
        let stack: Vec<Uuid> = comp.layers.iter().map(|l| l.id).collect();
        let Some(g) = comp.groups.iter().find(|g| g.id == group) else {
            return Err(BridgeError::OpError(lumit_core::ops::OpError::UnknownGroup));
        };
        let members = lumit_core::group::drawn_members(&stack, g);
        let moving: Vec<&lumit_core::model::Layer> = comp
            .layers
            .iter()
            .filter(|l| members.contains(&l.id))
            .collect();
        self.commit_slide(&comp, &moving, delta, 0)
    }

    /// Slide the given layers along the timeline by `delta` frames, as one
    /// `Op::Batch` — what releasing a move drag on a multi-selection's
    /// bar commits. The same arithmetic and the same wall as a group's
    /// combined bar ([`Self::shift_group`], whose road this is): each layer's
    /// in point, out point and start offset travel together, and a drag that
    /// would carry the earliest in point before comp zero is clamped so the
    /// set stops at the wall with its shape intact.
    ///
    /// The batch is all-or-nothing, so a locked layer in the list refuses the
    /// whole slide; the Timeline hands over the unlocked share of the
    /// selection, which is how a locked sibling sits still while the rest
    /// move.
    ///
    /// `nudge_ticks` is a part of a frame to add, in samples at 48 kHz, read
    /// only when every layer that moves is audio-only: sound may sit between
    /// two frames and a picture may not.
    #[frb(sync)]
    pub fn slide_layers(
        &self,
        layer_ids: Vec<Uuid>,
        delta: i64,
        nudge_ticks: i64,
    ) -> Result<(), BridgeError> {
        let comp = self.composition()?;
        let ids: std::collections::HashSet<Uuid> = layer_ids.into_iter().collect();
        let moving: Vec<&lumit_core::model::Layer> =
            comp.layers.iter().filter(|l| ids.contains(&l.id)).collect();
        let nudge = if moving.iter().all(|l| l.audio_only) {
            nudge_ticks
        } else {
            0
        };
        self.commit_slide(&comp, &moving, delta, nudge)
    }

    /// The shared slide: clamp at comp zero as a unit, then move every layer's
    /// three times by the same travel and commit one batch. Factored out of
    /// [`Self::shift_group`] so the group bar and the selection drag cannot
    /// come to different arithmetic.
    #[frb(ignore)]
    fn commit_slide(
        &self,
        comp: &lumit_core::model::Composition,
        moving: &[&lumit_core::model::Layer],
        delta: i64,
        nudge_ticks: i64,
    ) -> Result<(), BridgeError> {
        let Some(earliest) = moving
            .iter()
            .map(|l| comp.frame_rate.frame_at(l.in_point))
            .min()
        else {
            return Ok(());
        };
        let delta = delta.max(-earliest);
        if delta == 0 && nudge_ticks == 0 {
            return Ok(());
        }
        // The travel as a **duration**, added to each of the three times,
        // rather than each time round-tripped through its frame number
        // (docs/14 §2). A start offset need not sit on a frame boundary, and
        // quantising it here would nudge a layer's contents by a fraction of a
        // frame every time the group was dragged.
        let travel = comp
            .frame_rate
            .time_of_frame(delta)
            .map_err(|_| BridgeError::InvalidFrameRate)?
            .0;
        let travel = lumit_core::time::Rational::new(nudge_ticks, 48_000)
            .and_then(|part| travel.checked_add(part))
            .map_err(|_| BridgeError::InvalidFrameRate)?;
        // Never before comp zero, part of a frame or not.
        if moving.iter().any(|l| {
            l.in_point
                .0
                .checked_add(travel)
                .map_or(true, |t| t.is_negative())
        }) {
            return Ok(());
        }
        self.commit_travels(moving.iter().map(|l| (*l, travel)).collect())
    }

    /// Stagger the given layers in the order given: the first starts on the
    /// earliest in point among them and each after it `step` frames later
    /// than the one before. A step of 0 lines them all up on that in point.
    /// Each layer's contents travel with it, as a slide's do, and the whole
    /// stagger is one undo step.
    #[frb(sync)]
    pub fn stagger_layers(&self, layer_ids: Vec<Uuid>, step: i64) -> Result<(), BridgeError> {
        let comp = self.composition()?;
        let by_id: std::collections::HashMap<Uuid, &lumit_core::model::Layer> =
            comp.layers.iter().map(|l| (l.id, l)).collect();
        let moving: Vec<&lumit_core::model::Layer> = layer_ids
            .iter()
            .filter_map(|id| by_id.get(id).copied())
            .collect();
        let Some(first) = moving.iter().map(|l| l.in_point.0).min() else {
            return Ok(());
        };
        let mut moves = Vec::with_capacity(moving.len());
        for (rank, l) in moving.into_iter().enumerate() {
            let gap = comp
                .frame_rate
                .time_of_frame(rank as i64 * step.max(0))
                .map_err(|_| BridgeError::InvalidFrameRate)?;
            let travel = first
                .checked_add(gap.0)
                .and_then(|to| to.checked_sub(l.in_point.0))
                .map_err(|_| BridgeError::InvalidFrameRate)?;
            moves.push((l, travel));
        }
        self.commit_travels(moves)
    }

    /// Slide each of the given layers by its own number of frames, as one
    /// batch: what releasing a Ctrl+Alt drag on a selection's bar commits,
    /// which fans the bars out rather than moving them together. Each layer
    /// is held at comp zero on its own, so a fan dragged into the wall
    /// piles up against it.
    #[frb(sync)]
    pub fn fan_layers(&self, layer_ids: Vec<Uuid>, deltas: Vec<i64>) -> Result<(), BridgeError> {
        let comp = self.composition()?;
        let by_id: std::collections::HashMap<Uuid, &lumit_core::model::Layer> =
            comp.layers.iter().map(|l| (l.id, l)).collect();
        let mut moves = Vec::with_capacity(layer_ids.len());
        for (id, delta) in layer_ids.iter().zip(deltas) {
            let Some(l) = by_id.get(id).copied() else {
                continue;
            };
            let delta = delta.max(-comp.frame_rate.frame_at(l.in_point));
            let travel = comp
                .frame_rate
                .time_of_frame(delta)
                .map_err(|_| BridgeError::InvalidFrameRate)?;
            moves.push((l, travel.0));
        }
        self.commit_travels(moves)
    }

    /// Move each layer's in point, out point and start offset by its own
    /// travel, as one batch. A layer with no travel is left out of it.
    #[frb(ignore)]
    fn commit_travels(
        &self,
        moves: Vec<(&lumit_core::model::Layer, lumit_core::time::Rational)>,
    ) -> Result<(), BridgeError> {
        let mut ops = Vec::with_capacity(moves.len());
        for (l, travel) in moves {
            if travel.is_zero() {
                continue;
            }
            let travel = lumit_core::time::Duration(travel);
            let at = |t: lumit_core::time::CompTime| {
                t.add_dur(travel).map_err(|_| BridgeError::InvalidFrameRate)
            };
            ops.push(lumit_core::ops::Op::SetLayerSpan {
                comp: self.id,
                layer: l.id,
                in_point: at(l.in_point)?,
                out_point: at(l.out_point)?,
                start_offset: at(l.start_offset)?,
            });
        }
        if ops.is_empty() {
            return Ok(());
        }
        let proj = self.project()?;
        let proj = proj.write().map_err(|_| BridgeError::WriteFailed)?;
        proj.store
            .commit(lumit_core::ops::Op::Batch { ops })
            .map_err(BridgeError::OpError)?;
        Ok(())
    }
}
