use super::*;
use lumit_core::expression::script::SLOT_KEY;
use lumit_core::fx::builtins::instantiate_for_raster;
use lumit_core::model::EffectValue;

struct Clock {
    source: Rational,
    target: Rational,
    scale: Rational,
    sample: Option<Rational>,
}

impl Clock {
    fn new(src: &Item, dst: &Item, opts: &BridgeAttributeOptions, artwork: bool) -> ResultOf<Self> {
        let source = if artwork { src.origin } else { src.local() };
        let mut target = if artwork { dst.origin } else { dst.local() };
        let scale = match opts.timing {
            AttributeTiming::Preserve => Rational::ONE,
            AttributeTiming::Fit => dst
                .length
                .checked_div(src.length)
                .map_err(|_| BridgeError::InvalidTime)?,
            AttributeTiming::End => {
                target = target
                    .checked_add(dst.length)
                    .and_then(|v| v.checked_sub(src.length))
                    .map_err(|_| BridgeError::InvalidTime)?;
                Rational::ONE
            }
        };
        let sample = if opts.animation {
            None
        } else {
            Some(
                source
                    .checked_add(src.sample)
                    .map_err(|_| BridgeError::InvalidTime)?,
            )
        };
        Ok(Self {
            source,
            target,
            scale,
            sample,
        })
    }
    fn time(&self, t: Rational) -> Option<Rational> {
        t.checked_sub(self.source)
            .ok()?
            .checked_mul(self.scale)
            .ok()?
            .checked_add(self.target)
            .ok()
    }
    fn keys(&self, keys: &mut Vec<lumit_core::anim::Keyframe>) -> Option<()> {
        if self.scale != Rational::ONE {
            *keys = lumit_core::retime::stretch_keys(keys, self.source, self.scale)?;
        }
        for k in keys {
            k.time = k
                .time
                .checked_sub(self.source)
                .ok()?
                .checked_add(self.target)
                .ok()?;
        }
        Some(())
    }
    fn property(&self, p: &mut Property) -> ResultOf<()> {
        if let Some(t) = self.sample {
            *p = Property::fixed(p.value_at(t.to_f64()));
            return Ok(());
        }
        p.animation
            .map_clock(&mut |keys| self.keys(keys))
            .ok_or(BridgeError::InvalidTime)?;
        if let Some(mut keys) = p.keys_under_expression() {
            self.keys(&mut keys).ok_or(BridgeError::InvalidTime)?;
            p.set_keys_under_expression(&keys);
        }
        Ok(())
    }
}

struct Selection {
    keys: HashSet<String>,
    options: BridgeAttributeOptions,
}
impl Selection {
    fn has(&self, group: &str, name: &str) -> bool {
        self.keys.contains(&format!("{group}/{name}"))
    }
    fn group(&self, group: &str) -> bool {
        let prefix = format!("{group}/");
        self.keys.iter().any(|key| key.starts_with(&prefix))
    }
    fn transfer(
        &self,
        src: &Item,
        to: &Item,
        host: &CompositionReference,
        change: &PropertyEdit,
        changes: &mut HashMap<Uuid, HashMap<Uuid, Clip>>,
    ) -> ResultOf<()> {
        let p = src.prefix();
        let mut next = to.clip.clone();
        let mut ops = Vec::new();
        let comp = host.id();
        let layer = to.layer;
        let local = Clock::new(src, to, &self.options, false)?;
        let owner = Clock::new(src, to, &self.options, true)?;
        let mut inner = Vec::new();
        let transform = src.has_transform()
            && to.has_transform()
            && TRANSFORM
                .iter()
                .any(|(name, _)| self.has("transform", name));
        let text = src.text.is_some() && to.text.is_some() && self.group("text");
        let (native, id) = if let Some((c, l)) = to.artwork.filter(|_| transform || text) {
            let key = LayerReference::new(host.project_id(), c, l);
            let placement = to.clip.as_ref().ok_or(BridgeError::InvalidLayer)?;
            let edit = change.stage_artwork(host, layer, placement.id, &key)?;
            if let Some(clip) = &mut next {
                let doc = change.snapshot(host.project_id())?;
                let parent = doc
                    .comp(comp)
                    .and_then(|c| c.layers.iter().find(|l| l.id == layer))
                    .ok_or(BridgeError::StaleEdit)?;
                *clip = crate::editorial_placement::find(parent, clip.id)?.into_owned();
            }
            (edit.content.comp_id(), edit.content.id())
        } else {
            (comp, layer)
        };
        if transform {
            if let Some(clip) = next
                .as_mut()
                .filter(|c| c.placement.is_none() && to.artwork.is_none())
            {
                clip.placement = Some(Box::new(to.picture.clone()));
            }
            let mut picture = src.picture.clone();
            picture.resize(to.picture.source, to.picture.canvas);
            for (name, props) in TRANSFORM {
                if !self.has("transform", name) {
                    continue;
                }
                for &prop in props {
                    let Some(mut value) = picture.transform.get(prop).cloned() else {
                        continue;
                    };
                    owner.property(&mut value)?;
                    if let Some(place) = next
                        .as_mut()
                        .filter(|_| to.artwork.is_none())
                        .and_then(|c| c.placement.as_mut())
                    {
                        if let Some(target) = place.transform.get_mut(prop) {
                            *target = value
                        }
                    } else {
                        let slot = value.extra.get(SLOT_KEY).cloned();
                        inner.push(Op::SetTransformProperty {
                            comp: native,
                            layer: id,
                            prop,
                            animation: value.animation,
                        });
                        if slot.is_some() {
                            inner.push(Op::SetTransformExpressionSlot {
                                comp: native,
                                layer: id,
                                prop,
                                slot,
                            })
                        }
                    }
                }
            }
        }
        if self.has("transform", "sizing")
            && src.clip.as_ref().is_some_and(|c| c.placement.is_some())
        {
            if let Some(place) = next.as_mut().and_then(|c| c.placement.as_mut()) {
                place.sizing = src.picture.sizing
            }
        }
        if let (Some(a), Some(b)) = (&src.text, &to.text) {
            let mut document = b.clone();
            if self.has("text", "style") {
                document.size = a.size;
                document.fill = a.fill;
                document.style = a.style.clone();
            }
            if self.has("text", "paragraph") {
                document.paragraph = a.paragraph.clone()
            }
            if self.has("text", "animators") && !a.animators.is_empty() {
                document.animators = a.animators.clone();
                for prop in document
                    .animators
                    .iter_mut()
                    .flat_map(lumit_core::preset_parts::animator_rows)
                {
                    owner.property(prop)?
                }
            }
            if &document != b {
                inner.push(Op::SetTextDocument {
                    comp: native,
                    layer: id,
                    document,
                    graph: None,
                })
            }
        }
        if self.has(p, "gain") && src.sound {
            let mut gain = src.gain.clone();
            local.property(&mut gain)?;
            if let Some(c) = &mut next {
                c.gain_db = gain
            } else {
                ops.push(Op::SetLayerAudioGain {
                    comp,
                    layer,
                    db: gain.value_at(src.local().to_f64()),
                })
            }
        }
        if src.sound && src.clip.is_none() && to.clip.is_none() {
            for (name, property) in [("volume", &src.volume), ("pan", &src.pan)] {
                if !self.has(p, name) {
                    continue;
                }
                let mut value = property.clone();
                local.property(&mut value)?;
                let slot = value.extra.get(SLOT_KEY).cloned();
                let animation = value.animation;
                ops.push(if name == "pan" {
                    Op::SetLayerPan {
                        comp,
                        layer,
                        animation,
                        slot,
                    }
                } else {
                    Op::SetLayerVolume {
                        comp,
                        layer,
                        animation,
                        slot,
                    }
                });
            }
        }
        if self.has(p, "blend") && !src.sound {
            if let Some(c) = &mut next {
                c.blend = src.blend
            } else {
                ops.push(Op::SetLayerBlend {
                    comp,
                    layer,
                    blend: src.blend.unwrap_or_default(),
                })
            }
        }
        if self.has(p, "fx") {
            if let Some(c) = &mut next {
                c.fx = src.fx
            } else {
                ops.push(Op::SetLayerFx {
                    comp,
                    layer,
                    fx: src.fx,
                })
            }
        }
        if transform && self.has("transform", "opacity") {
            if let Some(clip) = &mut next {
                clip.opacity = 1.
            }
        }
        if let (Some(a), Some(b)) = (&src.clip, &mut next) {
            let fade = |f: Fade| Fade {
                seconds: f.seconds.min(to.length),
                ..f
            };
            if self.has(p, "fadeIn") {
                b.fade_in = fade(a.fade_in)
            }
            if self.has(p, "fadeOut") {
                b.fade_out = fade(a.fade_out)
            }
            if let Some(map) = a.retime.as_ref().filter(|_| self.has(p, "retime")) {
                let (retime, start, end) = laid(map, src.length, b, b.source_in.min(b.source_out))
                    .ok_or(BridgeError::InvalidTime)?;
                b.retime = retime;
                b.source_in = start;
                b.source_out = end;
            }
        }
        let mut mask_ids = HashMap::new();
        let mut masks = Vec::new();
        for (i, m) in src.masks.iter().enumerate() {
            if !self.has("masks", &i.to_string()) {
                continue;
            }
            let mut mask = m.clone();
            mask.id = Uuid::now_v7();
            mask_ids.insert(m.id, mask.id);
            if let Some(time) = local.sample {
                mask.path = mask.path_at(time.to_f64()).into_owned();
                mask.path_keys.clear();
            } else {
                for key in &mut mask.path_keys {
                    key.time = local.time(key.time).ok_or(BridgeError::InvalidTime)?
                }
            }
            for prop in [&mut mask.opacity, &mut mask.feather, &mut mask.expansion]
                .into_iter()
                .chain(&mut mask.vertex_feather)
            {
                local.property(prop)?
            }
            masks.push(mask);
        }
        if !masks.is_empty() {
            let (w, h) = src.picture.source;
            if w > 0. && h > 0. {
                sequence::geometry::map_masks(
                    &mut masks,
                    (to.picture.source.0 / w, to.picture.source.1 / h),
                    (0., 0.),
                )
            }
            let mut combined = to.masks.clone();
            combined.extend(masks);
            if let Some(c) = &mut next {
                c.masks = combined
            } else {
                ops.push(Op::SetLayerMasks {
                    comp,
                    layer,
                    masks: combined,
                })
            }
        }
        let effects = self.effects(src, to, &local, &mask_ids)?;
        if effects != to.effects {
            if let Some(c) = &mut next {
                c.effects = effects
            } else {
                ops.push(Op::SetLayerEffects {
                    comp,
                    layer,
                    effects,
                })
            }
        }
        ops.extend(inner);
        if let Some(clip) = next.filter(|c| Some(c) != to.clip.as_ref()) {
            changes.entry(layer).or_default().insert(clip.id, clip);
            #[cfg(feature = "media")]
            if to.sound {
                change.audio_changed()
            }
        }
        if !ops.is_empty() {
            change.stage(host.project_id(), None, Op::Batch { ops }, true)?;
            #[cfg(feature = "media")]
            if to.sound {
                change.audio_changed()
            }
        }
        Ok(())
    }

    fn effects(
        &self,
        src: &Item,
        to: &Item,
        clock: &Clock,
        masks: &HashMap<Uuid, Uuid>,
    ) -> ResultOf<Vec<EffectInstance>> {
        let mut list = to.effects.clone();
        let replace = self.options.mode == AttributeMode::Replace
            && self.group(&format!("{}/fx", src.prefix()));
        if replace {
            list.retain(|fx| is_transform_crop(fx) || sequence::effect_stack::is_intrinsic(fx))
        }
        for (index, fx) in src.stack().enumerate().map(|(i, f)| (Some(i), f)).chain(
            src.effects
                .iter()
                .filter(|f| is_transform_crop(f))
                .map(|f| (None, f)),
        ) {
            let group = index.map_or_else(|| "crop".into(), |i| src.group(i, fx));
            if !self.group(&group) {
                continue;
            }
            let at = if index.is_none() {
                list.iter().position(is_transform_crop)
            } else if self.options.mode == AttributeMode::Update {
                let nth = self
                    .options
                    .matches
                    .get(&group)
                    .copied()
                    .unwrap_or_else(|| {
                        src.stack()
                            .take(index.unwrap_or_default())
                            .filter(|f| f.effect == fx.effect)
                            .count() as u32
                    });
                list.iter()
                    .enumerate()
                    .filter(|(_, f)| !is_transform_crop(f) && f.effect == fx.effect)
                    .nth(nth as usize)
                    .map(|(i, _)| i)
            } else {
                None
            };
            let all = self.has(&group, "*") || fx.params.iter().all(|p| self.has(&group, &p.id));
            let mut copied = fx.clone();
            lumit_core::fx::spatial::retarget(
                std::slice::from_mut(&mut copied),
                src.picture.source,
                to.picture.source,
            );
            for param in &mut copied.params {
                if !all && !self.has(&group, &param.id) {
                    continue;
                }
                let mut ok = Ok(());
                param.for_each_property_mut(|p| {
                    if ok.is_ok() {
                        ok = clock.property(p)
                    }
                });
                ok?;
                if let EffectValue::MaskPath(Some(id)) = &mut param.value {
                    if let Some(new) = masks.get(id) {
                        *id = *new
                    } else if !to.masks.iter().any(|m| m.id == *id) {
                        param.value = EffectValue::MaskPath(None)
                    }
                }
            }
            let mut target = if all {
                copied
            } else {
                let (w, h) = to.picture.source;
                let mut base = at
                    .and_then(|i| list.get(i))
                    .cloned()
                    .or_else(|| instantiate_for_raster(&fx.effect.match_name, w, h))
                    .ok_or(BridgeError::InvalidEffect)?;
                if index.is_none() {
                    base.extra = fx.extra.clone()
                }
                for param in copied.params {
                    if self.has(&group, &param.id) {
                        let field = base
                            .params
                            .iter_mut()
                            .find(|f| f.id == param.id)
                            .ok_or(BridgeError::InvalidEffect)?;
                        *field = param;
                    }
                }
                base
            };
            if let Some(i) = at {
                target.id = list[i].id;
                list[i] = target
            } else {
                target.id = Uuid::now_v7();
                if index.is_none() {
                    list.insert(0, target)
                } else {
                    list.push(target)
                }
            }
        }
        Ok(list)
    }
}

impl AttributeCopy {
    pub(super) fn apply(
        &self,
        host: &CompositionReference,
        change: &PropertyEdit,
        items: Vec<Item>,
        mut options: BridgeAttributeOptions,
    ) -> ResultOf<()> {
        let keys = std::mem::take(&mut options.keys).into_iter().collect();
        let selection = Selection { keys, options };
        let mut changes = HashMap::new();
        for (src, targets) in self.pairs(host, &items)? {
            for target in targets {
                selection.transfer(src, target, host, change, &mut changes)?;
            }
        }
        if !changes.is_empty() {
            let doc = change.snapshot(host.project_id())?;
            let comp = host.id();
            let mut ops = Vec::new();
            for row in &doc.comp(comp).ok_or(BridgeError::InvalidComp)?.layers {
                let Some(mut updates) = changes.remove(&row.id) else {
                    continue;
                };
                let LayerKind::Sequence { clips } = &row.kind else {
                    return Err(BridgeError::StaleEdit);
                };
                let mut clips = clips.clone().into_vec();
                for c in &mut clips {
                    if let Some(next) = updates.remove(&c.id) {
                        *c = next
                    }
                }
                if !updates.is_empty() {
                    return Err(BridgeError::StaleEdit);
                }
                ops.push(Op::SetSequenceClips {
                    comp,
                    layer: row.id,
                    clips,
                });
            }
            if !changes.is_empty() {
                return Err(BridgeError::StaleEdit);
            }
            change.stage(host.project_id(), None, Op::Batch { ops }, true)?;
        }
        Ok(())
    }
}
