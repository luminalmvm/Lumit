use super::*;

impl LayerReference {
    /// This layer's masks, bottom of the stack first.
    ///
    /// Empty on a layer with none, which is most layers — the Timeline asks
    /// every row whether it has masks to list, exactly as it asks about clips.
    #[frb(sync)]
    pub fn get_masks(&self) -> Result<Vec<BridgeMask>, BridgeError> {
        let layer = self.graph_subject()?;
        let offset = layer.start_offset.0;
        Ok(layer
            .masks
            .iter()
            .map(|m| BridgeMask::read_at(m, offset))
            .collect())
    }

    /// Add `mask` to the top of this layer's stack.
    ///
    /// The whole list is committed, because that is the op the engine has and
    /// it is exactly invertible (`SetLayerMasks`) — an add, a delete and a
    /// reorder are all one shape of edit, and each is one undo step.
    ///
    /// A path of fewer than two vertices is refused: it is not a shape, and a
    /// mask that gates nothing would be a row in the Timeline with nothing
    /// behind it.
    #[frb(sync)]
    pub fn add_mask(&self, mask: BridgeMask) -> Result<(), BridgeError> {
        if mask.vertices.len() < 2 {
            return Err(BridgeError::EmptyPath);
        }
        let layer = self.graph_subject()?;
        let offset = layer.start_offset.0;
        let mut masks = layer.masks;
        let mut mask = mask.write(offset)?;
        if mask.colour.is_none() {
            mask.colour = Some(lumit_core::mask::colour::next_colour(&masks));
        }
        masks.push(mask);
        self.commit_masks(masks)
    }

    /// Replace one mask — its path, its name, its invert switch, its opacity.
    /// Named by id, so a stale reference is a calm error rather than an edit
    /// landing on whichever mask happens to sit at that index now.
    /// `at` is the playhead, in composition time. It matters only for a mask
    /// whose **shape** is keyed, where it decides which key the dragged
    /// vertices land on; see [`BridgeMask::write_over`].
    #[frb(sync)]
    pub fn set_mask(
        &self,
        mask: BridgeMask,
        at: Option<BridgeRational>,
    ) -> Result<(), BridgeError> {
        // A path keeps going while any point is left on it.
        if mask.vertices.is_empty() {
            return Err(BridgeError::EmptyPath);
        }
        let layer = self.graph_subject()?;
        let offset = layer.start_offset.0;
        let mut masks = layer.masks;
        let at_index = masks
            .iter()
            .position(|m| m.id == mask.id)
            .ok_or(BridgeError::NoSuchMask)?;
        // Patched over the mask it replaces, not built fresh: an edit to a
        // mask's opacity must not throw away its path keyframes.
        let when = match at {
            Some(t) => {
                Some(Rational::new(t.num, t.den).map_err(|_| BridgeError::InvalidKeyframes)?)
            }
            None => None,
        };
        masks[at_index] = mask.write_over(&masks[at_index], offset, when)?;
        self.commit_masks(masks)
    }

    /// Remove a mask by id.
    #[frb(sync)]
    pub fn delete_mask(&self, id: Uuid) -> Result<(), BridgeError> {
        let mut masks = self.graph_subject()?.masks;
        let before = masks.len();
        masks.retain(|m| m.id != id);
        if masks.len() == before {
            return Err(BridgeError::NoSuchMask);
        }
        self.commit_masks(masks)
    }

    /// Key this mask's **shape** at `time`, or take the key already there away —
    /// the ◆ on the mask's Path row.
    ///
    /// A planted key holds the shape the mask is *already showing* at that
    /// moment, so pressing ◆ never moves anything: on an unanimated mask that
    /// is its static path, and on an animated one it is what the shapes either
    /// side interpolate to. Planting the first key is what starts the shape
    /// animating.
    ///
    /// `time` is composition time, as every other keyframe time that crosses
    /// here; the layer's own offset is taken back off inside.
    #[frb(sync)]
    pub fn toggle_mask_path_key(&self, id: Uuid, time: BridgeRational) -> Result<(), BridgeError> {
        let layer = self.graph_subject()?;
        let offset = layer.start_offset.0;
        let mut masks = layer.masks;
        let at = masks
            .iter()
            .position(|m| m.id == id)
            .ok_or(BridgeError::NoSuchMask)?;
        let time = Rational::new(time.num, time.den)
            .map_err(|_| BridgeError::InvalidKeyframes)?
            .checked_sub(offset)
            .map_err(|_| BridgeError::InvalidKeyframes)?;
        let mask = &mut masks[at];
        // Compared by value: a key planted here and one loaded from a file are
        // the same key, and `Rational` reduces, so equality is exact.
        if let Some(i) = mask.path_keys.iter().position(|k| k.time == time) {
            let gone = mask.path_keys.remove(i);
            if mask.path_keys.is_empty() {
                mask.path = gone.path;
            }
        } else {
            let path = mask.path_at(time.to_f64()).into_owned();
            let key = lumit_core::mask::PathKeyframe {
                time,
                path,
                interp_in: crate::api::new_keys::side(),
                interp_out: crate::api::new_keys::side(),
            };
            let at = mask
                .path_keys
                .iter()
                .position(|k| k.time > time)
                .unwrap_or(mask.path_keys.len());
            mask.path_keys.insert(at, key);
        }
        self.commit_masks(masks)
    }

    /// Drag one of the shape's keys along the timeline — the lane
    /// diamond, which moves a path key exactly as it moves a scalar's.
    ///
    /// Refused, with `false`, when the move would land on or step over a
    /// neighbour: keys are sorted with unique times and the evaluator walks
    /// them assuming so, and a drag that would break the order simply leaves
    /// the key where it was rather than reordering under the pointer.
    #[frb(sync)]
    pub fn move_mask_path_key(
        &self,
        id: Uuid,
        from: BridgeRational,
        to: BridgeRational,
    ) -> Result<bool, BridgeError> {
        let layer = self.graph_subject()?;
        let offset = layer.start_offset.0;
        let mut masks = layer.masks;
        let at = masks
            .iter()
            .position(|m| m.id == id)
            .ok_or(BridgeError::NoSuchMask)?;
        let local = |t: BridgeRational| -> Result<Rational, BridgeError> {
            Rational::new(t.num, t.den)
                .map_err(|_| BridgeError::InvalidKeyframes)?
                .checked_sub(offset)
                .map_err(|_| BridgeError::InvalidKeyframes)
        };
        let (from, to) = (local(from)?, local(to)?);
        let mask = &mut masks[at];
        let Some(i) = mask.path_keys.iter().position(|k| k.time == from) else {
            return Ok(false);
        };
        let taken = |(j, key): (usize, &lumit_core::mask::PathKeyframe)| j != i && key.time == to;
        if mask.path_keys.iter().enumerate().any(taken) {
            return Ok(false);
        }
        mask.path_keys[i].time = to;
        mask.path_keys.sort_by_key(|k| k.time);
        self.commit_masks(masks)?;
        Ok(true)
    }

    /// Re-time and re-ease this mask's shape keys in one write — what
    /// the graph editor commits when a handle is dragged, and what a lane drag
    /// of several keys at once needs.
    ///
    /// `keys` names every key the mask has, in order; their `value` is
    /// ignored, because a path key holds a shape rather than a number. Refused
    /// as a whole if the times are not strictly ascending: the evaluator walks
    /// the list assuming they are, and a half-applied reorder is not a mask.
    ///
    /// A shorter list is a delete. Each key it names is found by its time, and
    /// the rest go. Deleting the last key leaves the shape that key held.
    #[frb(sync)]
    pub fn set_mask_path_keys(
        &self,
        id: Uuid,
        keys: Vec<BridgeKeyframe>,
    ) -> Result<bool, BridgeError> {
        let layer = self.graph_subject()?;
        let offset = layer.start_offset.0;
        let mut masks = layer.masks;
        let at = masks
            .iter()
            .position(|m| m.id == id)
            .ok_or(BridgeError::NoSuchMask)?;
        let count = masks[at].path_keys.len();
        if keys.len() > count {
            return Ok(false);
        }
        let order = path_key_order(&keys);
        let mut written = Vec::with_capacity(keys.len());
        for (i, key) in keys.iter().enumerate() {
            let time = Rational::new(key.time.num, key.time.den)
                .map_err(|_| BridgeError::InvalidKeyframes)?
                .checked_sub(offset)
                .map_err(|_| BridgeError::InvalidKeyframes)?;
            let existing = if keys.len() == count {
                &masks[at].path_keys[order[i]]
            } else {
                match masks[at].path_keys.iter().find(|k| k.time == time) {
                    Some(k) => k,
                    None => return Ok(false),
                }
            };
            if written
                .last()
                .is_some_and(|p: &lumit_core::mask::PathKeyframe| time <= p.time)
            {
                return Ok(false);
            }
            written.push(lumit_core::mask::PathKeyframe {
                time,
                path: existing.path.clone(),
                interp_in: key.interp_in.write(),
                interp_out: key.interp_out.write(),
            });
        }
        if written.is_empty() {
            if let Some(last) = masks[at].path_keys.last() {
                masks[at].path = last.path.clone();
            }
        }
        masks[at].path_keys = written;
        self.commit_masks(masks)?;
        Ok(true)
    }

    /// The shape keys of mask `id` at `times`, composition time, as text for
    /// [`Self::paste_mask_path_keys`]. Taken at copy time, so an edit to this
    /// mask afterwards does not change what pastes.
    #[frb(sync)]
    pub fn copy_mask_path_keys(
        &self,
        id: Uuid,
        times: Vec<BridgeRational>,
    ) -> Result<String, BridgeError> {
        let layer = self.graph_subject()?;
        let mask = layer
            .masks
            .iter()
            .find(|m| m.id == id)
            .ok_or(BridgeError::NoSuchMask)?;
        let mut keys = Vec::with_capacity(times.len());
        for key in &mask.path_keys {
            // Kept in composition time, which is what the paste names them by.
            let time = key
                .time
                .checked_add(layer.start_offset.0)
                .map_err(|_| BridgeError::InvalidKeyframes)?;
            if times
                .iter()
                .any(|t| Rational::new(t.num, t.den).is_ok_and(|t| t == time))
            {
                keys.push(lumit_core::mask::PathKeyframe {
                    time,
                    ..key.clone()
                });
            }
        }
        serde_json::to_string(&keys).map_err(|_| BridgeError::InvalidKeyframes)
    }

    /// Put the shape keys [`Self::copy_mask_path_keys`] gave as `copied` onto
    /// this layer's mask `id`: how a pasted mask path lands. `times` names
    /// the copied keys and `to` where each lands, both composition time.
    ///
    /// A key already on a landing time is replaced. A time `copied` does not
    /// hold is passed over, and `false` means nothing was left.
    #[frb(sync)]
    pub fn paste_mask_path_keys(
        &self,
        id: Uuid,
        copied: String,
        times: Vec<BridgeRational>,
        to: Vec<BridgeRational>,
    ) -> Result<bool, BridgeError> {
        let copied: Vec<lumit_core::mask::PathKeyframe> =
            serde_json::from_str(&copied).map_err(|_| BridgeError::InvalidKeyframes)?;
        let layer = self.graph_subject()?;
        let mut masks = layer.masks;
        let mask = masks
            .iter_mut()
            .find(|m| m.id == id)
            .ok_or(BridgeError::NoSuchMask)?;
        let local = |t: &BridgeRational, offset: Rational| -> Result<Rational, BridgeError> {
            Rational::new(t.num, t.den)
                .map_err(|_| BridgeError::InvalidKeyframes)?
                .checked_sub(offset)
                .map_err(|_| BridgeError::InvalidKeyframes)
        };
        let mut pasted = false;
        for (time, at) in times.iter().zip(&to) {
            let time = local(time, Rational::ZERO)?;
            let Some(key) = copied.iter().find(|k| k.time == time) else {
                continue;
            };
            let at = local(at, layer.start_offset.0)?;
            mask.path_keys.retain(|k| k.time != at);
            let slot = mask
                .path_keys
                .iter()
                .position(|k| k.time > at)
                .unwrap_or(mask.path_keys.len());
            mask.path_keys.insert(
                slot,
                lumit_core::mask::PathKeyframe {
                    time: at,
                    ..key.clone()
                },
            );
            pasted = true;
        }
        if !pasted {
            return Ok(false);
        }
        self.commit_masks(masks)?;
        Ok(true)
    }

    /// Stop the shape animating, keeping the shape it shows at `time`.
    ///
    /// The stopwatch turning off, and it matches what the stopwatch does
    /// everywhere else: the value that stays is the one the curve reads *at the
    /// playhead*, not the first key's — so the picture does not jump when
    /// animation is switched off.
    #[frb(sync)]
    pub fn clear_mask_path_keys(&self, id: Uuid, time: BridgeRational) -> Result<(), BridgeError> {
        let layer = self.graph_subject()?;
        let offset = layer.start_offset.0;
        let mut masks = layer.masks;
        let at = masks
            .iter()
            .position(|m| m.id == id)
            .ok_or(BridgeError::NoSuchMask)?;
        let time = Rational::new(time.num, time.den)
            .map_err(|_| BridgeError::InvalidKeyframes)?
            .checked_sub(offset)
            .map_err(|_| BridgeError::InvalidKeyframes)?;
        let mask = &mut masks[at];
        mask.path = mask.path_at(time.to_f64()).into_owned();
        mask.path_keys.clear();
        self.commit_masks(masks)
    }

    #[frb(ignore)]
    pub(crate) fn commit_masks(
        &self,
        masks: Vec<lumit_core::mask::Mask>,
    ) -> Result<(), BridgeError> {
        if let Some(id) = self.graph_clip {
            return self.edit_clip_tools(id, |clip| clip.masks = masks);
        }
        self.commit(lumit_core::ops::Op::SetLayerMasks {
            comp: self.comp_id,
            layer: self.layer_id,
            masks,
        })
    }

    /// This layer's paint strokes, oldest first.
    #[frb(sync)]
    pub fn get_paint(&self) -> Result<Vec<BridgeStroke>, BridgeError> {
        let layer = self.graph_subject()?;
        let offset = layer.start_offset.0;
        Ok(layer
            .paint
            .iter()
            .map(|s| BridgeStroke::read_at(s, offset))
            .collect())
    }

    /// Add `stroke` on top of this layer's paint.
    ///
    /// The whole list is committed, because that is the op the engine has and
    /// it is exactly invertible (`SetLayerPaint`): one stroke is one undo step,
    /// which is what `Ctrl+Z` after a brush drag has to mean.
    ///
    /// A stroke with no points is refused — there is no gesture in it, and it
    /// would be a Timeline row with nothing behind it.
    #[frb(sync)]
    pub fn add_stroke(&self, stroke: BridgeStroke) -> Result<(), BridgeError> {
        if stroke.points.is_empty() {
            return Err(BridgeError::EmptyStroke);
        }
        let layer = self.graph_subject()?;
        let offset = layer.start_offset.0;
        let mut strokes = layer.paint;
        strokes.push(stroke.write_at(offset)?);
        self.commit_paint(strokes)
    }

    /// Replace one stroke — its path, its colour, its width, its name. Named by
    /// id, so a stale reference is a calm error rather than an edit landing on
    /// whichever stroke happens to sit at that index now.
    #[frb(sync)]
    pub fn set_stroke(&self, stroke: BridgeStroke) -> Result<(), BridgeError> {
        if stroke.points.is_empty() {
            return Err(BridgeError::EmptyStroke);
        }
        let layer = self.graph_subject()?;
        let offset = layer.start_offset.0;
        let mut strokes = layer.paint;
        let at = strokes
            .iter()
            .position(|s| s.id == stroke.id)
            .ok_or(BridgeError::NoSuchStroke)?;
        strokes[at] = crate::expr_notes::keep(&strokes[at], stroke.write_at(offset)?);
        self.commit_paint(strokes)
    }

    /// Remove a stroke by id.
    #[frb(sync)]
    pub fn delete_stroke(&self, id: Uuid) -> Result<(), BridgeError> {
        let mut strokes = self.graph_subject()?.paint;
        let before = strokes.len();
        strokes.retain(|s| s.id != id);
        if strokes.len() == before {
            return Err(BridgeError::NoSuchStroke);
        }
        self.commit_paint(strokes)
    }

    /// Take the last stroke off — the undo inside the tool, for a brush drag
    /// that went wrong. Errors when there is nothing painted.
    #[frb(sync)]
    pub fn delete_last_stroke(&self) -> Result<(), BridgeError> {
        let mut strokes = self.graph_subject()?.paint;
        if strokes.pop().is_none() {
            return Err(BridgeError::NoSuchStroke);
        }
        self.commit_paint(strokes)
    }

    #[frb(ignore)]
    fn commit_paint(
        &self,
        strokes: Vec<lumit_core::paint::PaintStroke>,
    ) -> Result<(), BridgeError> {
        if let Some(id) = self.graph_clip {
            return self.edit_clip_tools(id, |clip| clip.paint = strokes);
        }
        self.commit(lumit_core::ops::Op::SetLayerPaint {
            comp: self.comp_id,
            layer: self.layer_id,
            strokes,
        })
    }

    /// This layer's puppet, or `None` on a layer nobody has pinned — which is
    /// most layers (docs/impl/puppet.md §4).
    #[frb(sync)]
    pub fn get_puppet(&self) -> Result<Option<BridgePuppet>, BridgeError> {
        let layer = self.graph_subject()?;
        let offset = layer.start_offset.0;
        Ok(layer.puppet.map(|p| BridgePuppet::read_at(&p, offset)))
    }

    /// Give this layer a puppet, replace the one it has, or take it away.
    ///
    /// The whole block, because that is the op the engine has and it is exactly
    /// invertible (`SetLayerPuppet`): making the block, changing its density
    /// and removing it altogether are one shape of edit, and each is one undo
    /// step. `None` removes it — which is what undoing the first pin means.
    #[frb(sync)]
    pub fn set_puppet(&self, puppet: Option<BridgePuppet>) -> Result<(), BridgeError> {
        let layer = self.graph_subject()?;
        let offset = layer.start_offset.0;
        let block = match puppet {
            Some(p) => {
                let mut written = p.write_at(offset)?;
                // A newer Lumit's fields ride through an edit made by this one,
                // exactly as they ride through a save (docs/10 §1.1).
                if let Some(existing) = &layer.puppet {
                    written.extra = existing.extra.clone();
                    for pin in &mut written.pins {
                        if let Some(was) = existing.pins.iter().find(|p| p.id == pin.id) {
                            pin.extra = was.extra.clone();
                            pin.keep_rest_from(was);
                        }
                    }
                    written = crate::expr_notes::keep(existing, written);
                }
                Some(written)
            }
            None => None,
        };
        self.commit_puppet(block)
    }

    /// Add a pin to this layer's puppet. Errors when there is no block yet:
    /// the first pin is what creates one, and it is the click that decides the
    /// reference time, so the caller says so with [`Self::set_puppet`].
    #[frb(sync)]
    pub fn add_puppet_pin(&self, pin: BridgePuppetPin) -> Result<(), BridgeError> {
        let layer = self.graph_subject()?;
        let offset = layer.start_offset.0;
        let mut block = layer.puppet.ok_or(BridgeError::NoPuppet)?;
        block.pins.push(pin.write_at(offset)?);
        self.commit_puppet(Some(block))
    }

    /// Replace one pin — where it stands, what it is called, how far it
    /// reaches. Named by id, so a stale reference is a calm error rather than
    /// an edit landing on whichever pin happens to sit at that index now.
    ///
    /// Moving a pin is this: the caller sends the pin with its `x`/`y` holding
    /// the new value, or the new keyframe, exactly as a mask's opacity is
    /// dragged.
    #[frb(sync)]
    pub fn set_puppet_pin(&self, pin: BridgePuppetPin) -> Result<(), BridgeError> {
        let layer = self.graph_subject()?;
        let offset = layer.start_offset.0;
        let mut block = layer.puppet.ok_or(BridgeError::NoPuppet)?;
        let at = block
            .pins
            .iter()
            .position(|p| p.id == pin.id)
            .ok_or(BridgeError::NoSuchPin)?;
        // Written over the pin it replaces, so an edit to a pin's name cannot
        // throw away the keyframes on its position.
        let mut written = pin.write_at(offset)?;
        written.extra = block.pins[at].extra.clone();
        written.keep_rest_from(&block.pins[at]);
        block.pins[at] = crate::expr_notes::keep(&block.pins[at], written);
        self.commit_puppet(Some(block))
    }

    #[frb(sync)]
    pub fn delete_puppet_pin(&self, id: Uuid) -> Result<(), BridgeError> {
        let mut block = self.graph_subject()?.puppet.ok_or(BridgeError::NoPuppet)?;
        let before = block.pins.len();
        block.pins.retain(|p| p.id != id);
        if block.pins.len() == before {
            return Err(BridgeError::NoSuchPin);
        }
        self.commit_puppet(Some(block))
    }

    /// The wireframe this layer is showing, or `None` when no frame carrying a
    /// mesh on it has been built — an unpinned layer with no tool armed on it,
    /// or one with nothing opaque to cut a mesh from.
    ///
    /// Cheap and call-shaped rather than part of the read model on purpose: it
    /// changes with the *frame*, not with the document, so the Viewer holds it
    /// against the playhead and the revision exactly as it holds an animated
    /// mask's path, and a hover asks nothing.
    #[frb(sync)]
    pub fn puppet_ghost(&self) -> Result<Option<BridgePuppetGhost>, BridgeError> {
        // Named to be sure the layer is real; the ghost itself is the render's.
        let _ = self.graph_subject()?;
        let Some(ghost) = lumit_render::puppet::ghost(self.graph_clip.unwrap_or(self.layer_id))
        else {
            return Ok(None);
        };
        let mut vertices = Vec::with_capacity(ghost.deformed.len() * 2);
        for v in &ghost.deformed {
            vertices.push(v[0]);
            vertices.push(v[1]);
        }
        let mut triangles = Vec::with_capacity(ghost.mesh.triangles.len() * 3);
        for t in &ghost.mesh.triangles {
            triangles.extend_from_slice(t);
        }
        Ok(Some(BridgePuppetGhost {
            vertices,
            triangles,
            inert: ghost.inert.clone(),
        }))
    }

    /// Ask the render for this layer's mesh before it has a puppet — what
    /// arming a puppet tool does, and what makes the first pin placeable
    /// (docs/impl/puppet.md §5).
    ///
    /// One layer at a time: arming it on another stands the first one down.
    /// [`disarm_puppet_preview`] takes the last one down when the tool is put
    /// away. Not an edit — nothing about the document changes, and undo has
    /// never heard of it.
    #[frb(sync)]
    pub fn arm_puppet_preview(&self, density: f64, expansion: f64) {
        lumit_render::puppet::arm(Some((
            self.graph_clip.unwrap_or(self.layer_id),
            density,
            expansion,
        )));
    }

    /// Place a pin of `kind` where the picture shows `(x, y)` at `frame`, in
    /// layer pixels — the click the four Puppet tools make.
    ///
    /// Three things happen here rather than on the frontend, because all three
    /// are rules rather than drawing. The point is looked up in the **deformed**
    /// mesh, which is the one the user aimed at, and carried back to where that
    /// spot sits at rest, which is where a pin is stored. A layer with no block
    /// gets one, with this frame as its reference time — so the first pin and
    /// the block it creates are a single undo step. And a click with no mesh
    /// under it, or outside the one there is, is refused as a value: no block is
    /// made and no pin floats.
    ///
    /// Returns the new pin's id, so the caller can select the row it just made.
    #[frb(sync)]
    pub fn add_puppet_pin_at(
        &self,
        frame: i64,
        kind: BridgePuppetPinKind,
        name: String,
        x: f64,
        y: f64,
    ) -> Result<puppet::BridgePuppetPinOutcome, BridgeError> {
        let rest = match puppet::rest_of(self.graph_clip.unwrap_or(self.layer_id), x, y) {
            Ok(rest) => rest,
            Err(refused) => return Ok(refused),
        };
        let (block, _, id) = self.prepare_puppet_pin(frame, kind, name, [x, y], rest)?;
        self.commit_puppet(Some(block))?;
        Ok(puppet::BridgePuppetPinOutcome::Placed { id })
    }

    #[frb(sync)]
    pub fn puppet_with_pin_at(
        &self,
        frame: i64,
        kind: BridgePuppetPinKind,
        name: String,
        x: f64,
        y: f64,
    ) -> Result<BridgePuppet, BridgeError> {
        let rest = puppet::rest_of(self.graph_clip.unwrap_or(self.layer_id), x, y)
            .map_err(|_| BridgeError::NoPuppet)?;
        let (block, offset, _) = self.prepare_puppet_pin(frame, kind, name, [x, y], rest)?;
        Ok(BridgePuppet::read_at(&block, offset))
    }

    #[frb(ignore)]
    fn commit_puppet(
        &self,
        puppet: Option<lumit_core::puppet::PuppetBlock>,
    ) -> Result<(), BridgeError> {
        let puppet = puppet.filter(|block| !block.pins.is_empty());
        let removed = puppet.is_none();
        if let Some(id) = self.graph_clip {
            self.edit_clip_tools(id, |clip| clip.puppet = puppet.map(Box::new))?;
        } else {
            self.commit(lumit_core::ops::Op::SetLayerPuppet {
                comp: self.comp_id,
                layer: self.layer_id,
                puppet,
            })?;
        }
        if removed {
            lumit_render::puppet::forget(self.graph_clip.unwrap_or(self.layer_id));
        }
        Ok(())
    }
}
