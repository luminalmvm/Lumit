use super::*;
use lumit_core::fx::{builtins::instantiate_for_raster, registry::installed::Definition};

impl Item {
    pub(super) fn group(&self, index: usize, fx: &EffectInstance) -> String {
        let n = self
            .stack()
            .take(index)
            .filter(|v| v.effect == fx.effect)
            .count();
        format!("{}/fx/{}/{}", self.prefix(), fx.effect.match_name, n)
    }

    fn choices(&self, targets: &[&Item], rows: &mut Vec<BridgeAttributeRow>) {
        let prefix = self.prefix();
        let mut add = |section: &str,
                       group: &str,
                       name: &str,
                       label: &str,
                       count: usize,
                       modified: bool,
                       animated: bool,
                       matches: usize| {
            if count == 0 {
                return;
            }
            rows.push(BridgeAttributeRow {
                key: format!("{group}/{name}"),
                group: group.into(),
                label: label.into(),
                section: section.into(),
                count: count as u32,
                modified,
                animated,
                matches: matches as u32,
            });
        };
        let n = targets.len();
        let clips = targets.iter().filter(|v| v.clip.is_some()).count();
        if self.has_transform() {
            let transform = targets.iter().filter(|v| v.has_transform()).count();
            let initial =
                PicturePlacement::new(self.picture.source, self.picture.canvas, Sizing::Original);
            for (name, props) in TRANSFORM {
                let modified = props
                    .iter()
                    .any(|&p| self.picture.transform.get(p) != initial.transform.get(p));
                let animated = props.iter().any(|&p| {
                    self.picture
                        .transform
                        .get(p)
                        .is_some_and(Property::is_animated)
                });
                add(
                    prefix,
                    "transform",
                    name,
                    name,
                    transform,
                    modified,
                    animated,
                    0,
                );
            }
            if self.clip.as_ref().is_some_and(|c| c.placement.is_some()) {
                add(
                    prefix,
                    "transform",
                    "sizing",
                    "sizing",
                    targets
                        .iter()
                        .filter(|v| v.clip.as_ref().is_some_and(|c| c.placement.is_some()))
                        .count(),
                    self.picture.sizing != Sizing::Original,
                    false,
                    0,
                );
            }
        }
        if self.sound {
            add(
                prefix,
                prefix,
                "gain",
                "gain",
                n,
                self.gain != Property::zero(),
                self.gain.is_animated(),
                0,
            );
            if self.clip.is_none() {
                for (name, property) in [("volume", &self.volume), ("pan", &self.pan)] {
                    add(
                        prefix,
                        prefix,
                        name,
                        name,
                        n - clips,
                        *property != Property::zero(),
                        property.is_animated(),
                        0,
                    );
                }
            }
        } else {
            add(
                prefix,
                prefix,
                "blend",
                "blend",
                n,
                self.blend.unwrap_or_default() != Default::default(),
                false,
                0,
            );
            if let Some(text) = &self.text {
                let count = targets.iter().filter(|v| v.text.is_some()).count();
                for name in ["style", "paragraph"] {
                    add("text", "text", name, name, count, true, false, 0);
                }
                if !text.animators.is_empty() {
                    let anim = text
                        .animators
                        .iter()
                        .flat_map(lumit_core::preset_parts::animator_values)
                        .any(Property::is_animated);
                    add(
                        "text",
                        "text",
                        "animators",
                        "animators",
                        count,
                        true,
                        anim,
                        0,
                    );
                }
            }
            for (i, mask) in self.masks.iter().enumerate() {
                let anim = mask.path_is_animated()
                    || [&mask.opacity, &mask.feather, &mask.expansion]
                        .into_iter()
                        .chain(&mask.vertex_feather)
                        .any(Property::is_animated);
                add(
                    prefix,
                    "masks",
                    &i.to_string(),
                    &mask.name,
                    n,
                    true,
                    anim,
                    0,
                );
            }
        }
        if let Some(clip) = &self.clip {
            for (name, fade) in [("fadeIn", clip.fade_in), ("fadeOut", clip.fade_out)] {
                add(
                    prefix,
                    prefix,
                    name,
                    name,
                    clips,
                    !fade.seconds.is_zero(),
                    false,
                    0,
                );
            }
            if clip.retime.is_some() {
                add(prefix, prefix, "retime", "retime", clips, true, false, 0);
            }
        }
        add(prefix, prefix, "fx", "fx", n, !self.fx, false, 0);
        for (index, fx) in self.stack().enumerate().map(|(i, f)| (Some(i), f)).chain(
            self.effects
                .iter()
                .filter(|f| is_transform_crop(f))
                .map(|f| (None, f)),
        ) {
            let name = &fx.effect.match_name;
            let group = index.map_or_else(|| "crop".into(), |i| self.group(i, fx));
            let def = Definition::get(name);
            let title = fx
                .custom_name
                .as_deref()
                .or_else(|| def.as_ref().map(Definition::label))
                .unwrap_or(name);
            let count = targets
                .iter()
                .map(|v| v.stack().filter(|f| f.effect == fx.effect).count())
                .max()
                .unwrap_or_default();
            let (w, h) = self.picture.source;
            let initial = instantiate_for_raster(name, w, h);
            let params = def
                .as_ref()
                .map(|d| {
                    d.params()
                        .map(|v| (v.id, v.label))
                        .collect::<HashMap<_, _>>()
                })
                .unwrap_or_default();
            if fx.params.is_empty() || fx.plugin_state.is_some() || initial.is_none() {
                add(
                    title,
                    &group,
                    "*",
                    "*",
                    n,
                    true,
                    lumit_core::preset::first_key_time(std::slice::from_ref(fx)).is_some(),
                    count,
                );
            } else {
                for p in &fx.params {
                    let mut animated = false;
                    p.for_each_property(|prop| animated |= prop.is_animated());
                    let modified = initial
                        .as_ref()
                        .and_then(|f| f.params.iter().find(|q| q.id == p.id))
                        != Some(p);
                    add(
                        title,
                        &group,
                        &p.id,
                        params.get(p.id.as_str()).copied().unwrap_or(&p.id),
                        n,
                        modified,
                        animated,
                        count,
                    );
                }
            }
        }
    }
}

impl AttributeCopy {
    pub(super) fn pairs<'a>(
        &'a self,
        host: &CompositionReference,
        targets: &'a [Item],
    ) -> ResultOf<Vec<(&'a Item, Vec<&'a Item>)>> {
        if self.project != host.project_id() {
            return Err(BridgeError::StaleEdit);
        }
        let mut result = Vec::new();
        for sound in [false, true] {
            let Some(src) = self.items.iter().find(|s| s.sound == sound) else {
                continue;
            };
            let same: Vec<_> = targets
                .iter()
                .filter(|v| v.sound == sound && !v.locked)
                .collect();
            if !same.is_empty() {
                result.push((src, same))
            }
        }
        Ok(result)
    }
    pub(super) fn rows(
        &self,
        host: &CompositionReference,
        targets: &[Item],
    ) -> ResultOf<Vec<BridgeAttributeRow>> {
        let mut rows = Vec::new();
        for (source, to) in self.pairs(host, targets)? {
            source.choices(&to, &mut rows)
        }
        Ok(rows)
    }
}
