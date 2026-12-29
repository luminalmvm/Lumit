use std::rc::Rc;

use super::stage::Prim;
use super::Build;
use crate::{AlphaMode, Image, Material, SceneError, Texture, TextureRef, UvTransform, Wrap};

const FARTHEST: usize = 32;
const PURPOSES: [&str; 3] = [":preview", "", ":full"];
const SURFACES: [&str; 2] = ["UsdPreviewSurface", "ND_UsdPreviewSurface_surfaceshader"];

#[derive(Default)]
pub(super) struct Look {
    pub sets: Vec<String>,
    pub painted: bool,
}

pub(super) type Picture = (usize, String, [bool; 2], [bool; 2]);

struct Map {
    texture: TextureRef,
    channel: usize,
    scale: [f32; 4],
}

enum Input {
    Value(Vec<f64>),
    Map(Map),
    Painted,
}

impl Build<'_, '_> {
    pub(super) fn binding(&mut self, prim: &Prim) -> Result<Option<Rc<str>>, SceneError> {
        for purpose in PURPOSES {
            let name = format!("material:binding{purpose}");
            if let Some(path) = prim.targets(self.r, &name)?.first() {
                return Ok(Some(path.as_str().into()));
            }
        }
        Ok(None)
    }

    pub(super) fn material(&mut self, path: &str) -> Result<Option<usize>, SceneError> {
        let Some(prim) = self.stage.prim(self.r, path)? else {
            return Ok(None);
        };
        let key = prim.key();
        if let Some(&kept) = self.materials.get(&key) {
            return Ok(kept);
        }
        self.r.step(1, 0)?;
        self.r.take(512)?;
        let mut look = Look::default();
        let mut made = Material {
            name: prim.name().into(),
            base_colour: [0.8, 0.8, 0.8, 1.0],
            metallic: 0.0,
            roughness: 0.5,
            double_sided: true,
            ..Material::default()
        };
        for name in ["outputs:surface", "outputs:mtlx:surface"] {
            let Some((shader, _)) = self.follow(&prim, name)? else {
                continue;
            };
            if SURFACES.contains(&self.word(&shader, "info:id")?.as_str()) {
                self.surface(&shader, &mut made, &mut look)?;
                break;
            }
        }
        self.scene.materials.push(made);
        self.looks.push(look);
        let at = Some(self.looks.len() - 1);
        self.materials.insert(key, at);
        Ok(at)
    }

    fn follow(
        &mut self,
        prim: &Rc<Prim>,
        name: &str,
    ) -> Result<Option<(Rc<Prim>, String)>, SceneError> {
        let mut at = (prim.clone(), name.to_owned());
        for _ in 0..FARTHEST {
            let targets = at.0.targets(self.r, &at.1)?;
            let Some(target) = targets.first() else {
                return Ok(Some(at));
            };
            let (path, name) = target.split_once('.').unwrap_or((target, ""));
            let Some(next) = self.stage.prim(self.r, path)? else {
                return Ok(None);
            };
            at = (next, name.into());
        }
        Ok(None)
    }

    fn input(
        &mut self,
        shader: &Rc<Prim>,
        name: &str,
        look: &mut Look,
    ) -> Result<Input, SceneError> {
        let nothing = Ok(Input::Value(Vec::new()));
        let Some((prim, name)) = self.follow(shader, &format!("inputs:{name}"))? else {
            return nothing;
        };
        let Some(channel) = name.strip_prefix("outputs:") else {
            return Ok(Input::Value(self.numbers(&prim, &name, self.rest())?));
        };
        let kind = self.word(&prim, "info:id")?;
        if kind == "UsdUVTexture" {
            let texture = self.texture(&prim, look)?;
            let scale = self.numbers(&prim, "inputs:scale", self.rest())?;
            let scale = [0, 1, 2, 3].map(|k| scale.get(k).map_or(1.0, |&s| s as f32));
            let channel = ["r", "g", "b", "a"].iter().position(|c| *c == channel);
            if let Some(texture) = texture {
                return Ok(Input::Map(Map {
                    texture,
                    channel: channel.unwrap_or(0),
                    scale,
                }));
            }
            let mut usual = self.numbers(&prim, "inputs:fallback", self.rest())?;
            if let Some(channel) = channel.filter(|&channel| channel < usual.len()) {
                usual = vec![usual[channel]];
            }
            return Ok(Input::Value(usual));
        }
        if kind.starts_with("UsdPrimvarReader") {
            let read = self.linked_word(&prim, "inputs:varname")?;
            if read == "displayColor" {
                return Ok(Input::Painted);
            }
            return Ok(Input::Value(self.numbers(
                &prim,
                "inputs:fallback",
                self.rest(),
            )?));
        }
        nothing
    }

    fn linked_word(&mut self, prim: &Rc<Prim>, name: &str) -> Result<String, SceneError> {
        match self.follow(prim, name)? {
            Some((prim, name)) => self.word(&prim, &name),
            None => Ok(String::new()),
        }
    }

    fn texture(
        &mut self,
        prim: &Rc<Prim>,
        look: &mut Look,
    ) -> Result<Option<TextureRef>, SceneError> {
        let Some((holder, name)) = self.follow(prim, "inputs:file")? else {
            return Ok(None);
        };
        let named = self.word(&holder, &name)?;
        let from = holder.attr(&name).map_or(0, |a| a.from());
        if named.is_empty() {
            return Ok(None);
        }
        let wraps = [
            self.linked_word(prim, "inputs:wrapS")?,
            self.linked_word(prim, "inputs:wrapT")?,
        ];
        let clamp = [0, 1].map(|k| matches!(wraps[k].as_str(), "clamp" | "black"));
        let mirror = [0, 1].map(|k| wraps[k] == "mirror");
        let key = (from, named, clamp, mirror);
        let texture = match self.textures.get(&key) {
            Some(&kept) => kept,
            None => {
                let named = &key.1;
                let picture = match self.stage.fetch(self.r, from, named)? {
                    Some((bytes, file)) => {
                        let picture = self.r.decode(&bytes, named)?;
                        self.stage.files.extend(file.filter(|_| picture.is_some()));
                        picture
                    }
                    None => None,
                };
                let wrap = |k: usize| match (clamp[k], mirror[k]) {
                    (true, _) => Wrap::Clamp,
                    (_, true) => Wrap::Mirror,
                    _ => Wrap::Repeat,
                };
                let made = picture.map(|image| {
                    self.keep_picture(Texture {
                        name: named.rsplit(['/', '\\']).next().unwrap_or(named).into(),
                        image: Some(image),
                        wrap_u: wrap(0),
                        wrap_v: wrap(1),
                        nearest: false,
                    })
                });
                self.textures.insert(key, made);
                made
            }
        };
        let Some(texture) = texture else {
            return Ok(None);
        };
        let mut transform = None;
        let mut reader = self.follow(prim, "inputs:st")?;
        for _ in 0..FARTHEST {
            let Some((at, _)) = &reader else {
                break;
            };
            let at = at.clone();
            if self.word(&at, "info:id")? != "UsdTransform2d" {
                break;
            }
            let turn = self.number(&at, "inputs:rotation", 0.0)?.to_radians() as f32;
            let pair = |v: Vec<f64>, or: f32| [0, 1].map(|k| v.get(k).map_or(or, |&v| v as f32));
            let [w, h] = pair(self.numbers(&at, "inputs:scale", self.rest())?, 1.0);
            let [x, y] = pair(self.numbers(&at, "inputs:translation", self.rest())?, 0.0);
            let (sin, cos) = turn.sin_cos();
            transform.get_or_insert(UvTransform {
                offset: [x - sin * h, 1.0 - cos * h - y],
                rotation: turn,
                scale: [w, h],
            });
            reader = self.follow(&at, "inputs:in")?;
        }
        let set = match &reader {
            Some((at, _)) if !Rc::ptr_eq(at, prim) => {
                self.linked_word(&at.clone(), "inputs:varname")?
            }
            _ => String::new(),
        };
        let known = look.sets.iter().position(|s| *s == set);
        let uv_set = known.unwrap_or_else(|| {
            if look.sets.len() > 1 {
                return 0;
            }
            look.sets.push(set);
            look.sets.len() - 1
        });
        Ok(Some(TextureRef {
            texture,
            uv_set: uv_set as u32,
            transform,
        }))
    }

    fn keep_picture(&mut self, texture: Texture) -> usize {
        self.scene.textures.push(texture);
        self.scene.textures.len() - 1
    }

    fn packed(&mut self, parts: [Option<&Map>; 4]) -> Result<Option<TextureRef>, SceneError> {
        let Some(first) = parts.iter().flatten().next() else {
            return Ok(None);
        };
        let textures = &self.scene.textures;
        let picture = |map: &Map| textures.get(map.texture.texture)?.image.as_ref();
        let pictures = parts.map(|p| p.and_then(|p| Some((picture(p)?, p.channel))));
        let sizes = pictures.iter().flatten().map(|p| (p.0.width, p.0.height));
        let Some((wide, tall)) = sizes.max_by_key(|s| u64::from(s.0) * u64::from(s.1)) else {
            return Ok(None);
        };
        let (w, h) = (wide as usize, tall as usize);
        self.r.take(w.saturating_mul(h).saturating_mul(4))?;
        let mut rgba8 = Vec::with_capacity(w * h * 4);
        for y in 0..h {
            for x in 0..w {
                rgba8.extend(pictures.map(|p| {
                    p.map_or(255, |(i, channel)| {
                        let (iw, ih) = (i.width as usize, i.height as usize);
                        i.rgba8[(y * ih / h * iw + x * iw / w) * 4 + channel]
                    })
                }));
            }
        }
        let like = &textures[first.texture.texture];
        let made = Texture {
            name: like.name.clone(),
            image: Some(Image {
                width: wide,
                height: tall,
                rgba8,
            }),
            ..*like
        };
        let texture = first.texture;
        Ok(Some(TextureRef {
            texture: self.keep_picture(made),
            ..texture
        }))
    }

    fn surface(
        &mut self,
        shader: &Rc<Prim>,
        made: &mut Material,
        look: &mut Look,
    ) -> Result<(), SceneError> {
        let mut read = |b: &mut Self, name: &str| b.input(shader, name, look);
        let one = |v: &[f64], or: f32| v.first().map_or(or, |&v| v as f32);
        let three = |v: &[f64], or: f32| [0, 1, 2].map(|k| v.get(k).map_or(or, |&v| v as f32));

        let diffuse = read(self, "diffuseColor")?;
        let [red, green, blue] = match &diffuse {
            Input::Value(v) => three(v, 0.18),
            Input::Map(map) => [map.scale[0], map.scale[1], map.scale[2]],
            Input::Painted => [1.0; 3],
        };
        let mut solid = 1.0;
        let threshold = match read(self, "opacityThreshold")? {
            Input::Value(v) => one(&v, 0.0),
            _ => 0.0,
        };
        let cut = match read(self, "opacity")? {
            Input::Map(map) => {
                solid = map.scale[map.channel].clamp(0.0, 1.0);
                Some(map)
            }
            Input::Value(v) => {
                solid = one(&v, 1.0).clamp(0.0, 1.0);
                None
            }
            Input::Painted => None,
        };
        made.base_colour = [red, green, blue, solid];
        let base = match &diffuse {
            Input::Map(map) => Some(map),
            _ => None,
        };
        made.base_colour_texture = match (base, &cut) {
            (Some(base), Some(cut))
                if base.texture.texture != cut.texture.texture || cut.channel != 3 =>
            {
                let part = |channel| Map { channel, ..*base };
                let [r, g, b] = [part(0), part(1), part(2)];
                self.packed([Some(&r), Some(&g), Some(&b), Some(cut)])?
            }
            (Some(base), _) => Some(base.texture),
            (None, Some(cut)) => self.packed([None, None, None, Some(cut)])?,
            _ => None,
        };
        if cut.is_some() || solid < 1.0 {
            made.alpha_mode = match threshold > 0.0 {
                true => AlphaMode::Mask,
                false => AlphaMode::Blend,
            };
            made.alpha_cutoff = threshold;
        }

        let old =
            matches!(read(self, "useSpecularWorkflow")?, Input::Value(v) if one(&v, 0.0) > 0.0);
        let metal = read(self, "metallic")?;
        let rough = read(self, "roughness")?;
        let part = |input: Input, or: f32| match input {
            Input::Value(v) => (one(&v, or), None),
            Input::Map(map) => (map.scale[map.channel], Some(map)),
            Input::Painted => (or, None),
        };
        let (much, metal) = if old { (0.0, None) } else { part(metal, 0.0) };
        made.metallic = much;
        let (much, rough) = part(rough, 0.5);
        made.roughness = much;
        made.metallic_roughness_texture = match (&metal, &rough) {
            (Some(m), Some(r)) if m.texture == r.texture && (m.channel, r.channel) == (2, 1) => {
                Some(r.texture)
            }
            _ => self.packed([None, rough.as_ref(), metal.as_ref(), None])?,
        };

        match read(self, "emissiveColor")? {
            Input::Value(v) => made.emissive = three(&v, 0.0),
            Input::Map(map) => {
                made.emissive = [map.scale[0], map.scale[1], map.scale[2]];
                made.emissive_texture = Some(map.texture);
            }
            Input::Painted => {}
        }
        if let Input::Map(map) = read(self, "normal")? {
            made.normal_texture = Some(map.texture);
        }
        if let Input::Map(map) = read(self, "occlusion")? {
            made.occlusion_texture = match map.channel {
                0 => Some(map.texture),
                _ => self.packed([Some(&map), None, None, None])?,
            };
        }
        for (name, slot) in [
            ("ior", &mut made.ior),
            ("clearcoat", &mut made.clearcoat),
            ("clearcoatRoughness", &mut made.clearcoat_roughness),
        ] {
            if let Input::Value(v) = read(self, name)? {
                *slot = one(
                    &v,
                    if name == "clearcoatRoughness" {
                        0.01
                    } else {
                        *slot
                    },
                );
            }
        }
        look.painted = matches!(diffuse, Input::Painted);
        Ok(())
    }
}
