use std::collections::HashMap;
use std::rc::Rc;

use glam::{Mat4, Vec3};
use roxmltree::{Document, Node as Xml, NodeId, ParsingOptions};

use crate::curves::{moments, Curve, Source};
use crate::faces::{linear, node, placed_by, turns, Faces, Tree, CORNER_BYTES};
use crate::files::Reader;
use crate::{
    AlphaMode, Camera, Clip, Material, Mesh, ModelScene, Primitive, Projection, SceneError, Skin,
    Texture, TextureRef, Wrap,
};

const MOST_XML: u32 = 4_000_000;
const DEEPEST_XML: usize = 256;
const STEPS: [&str; 5] = ["matrix", "translate", "rotate", "scale", "lookat"];
const SHAPES: [&str; 5] = ["triangles", "polylist", "polygons", "tristrips", "trifans"];

fn child<'a>(of: Xml<'a, 'a>, name: &'static str) -> Option<Xml<'a, 'a>> {
    named(of, name).next()
}

fn named<'a>(of: Xml<'a, 'a>, name: &'static str) -> impl Iterator<Item = Xml<'a, 'a>> + 'a {
    of.children().filter(move |&c| kind(c) == name)
}

fn kind<'a>(of: Xml<'a, 'a>) -> &'a str {
    of.tag_name().name()
}

fn scan(r: &mut Reader, of: Xml) -> Result<(), SceneError> {
    r.step(0, of.descendants().count())
}

fn text<'a>(of: Xml<'a, 'a>) -> &'a str {
    of.text().unwrap_or_default().trim()
}

fn number(word: &str) -> f32 {
    let value = word.parse().unwrap_or(0.0);
    if f32::is_finite(value) {
        value
    } else {
        0.0
    }
}

fn whole(of: Xml, name: &str, or: usize) -> usize {
    of.attribute(name)
        .and_then(|v| v.parse().ok())
        .unwrap_or(or)
}

struct Weights {
    joints: Vec<[u16; 4]>,
    shares: Vec<[f32; 4]>,
}

struct Bones<'a> {
    names: Vec<&'a str>,
    under: Vec<&'a str>,
}

type Bound<'a> = Vec<(&'a str, usize)>;

#[derive(Default)]
struct Dae<'a> {
    ids: HashMap<&'a str, Xml<'a, 'a>>,
    numbers: HashMap<NodeId, Rc<Vec<f32>>>,
    materials: HashMap<NodeId, usize>,
    textures: HashMap<(NodeId, Wrap, Wrap), usize>,
    cameras: HashMap<NodeId, usize>,
    meshes: HashMap<(NodeId, Bound<'a>), usize>,
    weights: HashMap<NodeId, Rc<Weights>>,
    curves: HashMap<&'a str, Vec<Rc<Curve<'a>>>>,
    bones: Vec<Bones<'a>>,
    made: Vec<Xml<'a, 'a>>,
    binds_beside: bool,
    tree: Tree,
    clip: Clip,
    scene: ModelScene,
}

fn options<'a>() -> ParsingOptions<'a> {
    ParsingOptions {
        nodes_limit: MOST_XML,
        ..ParsingOptions::default()
    }
}

pub(crate) fn dependants(r: &mut Reader) -> Vec<std::path::PathBuf> {
    let Ok(text) = source(r) else {
        return Vec::new();
    };
    let Ok(document) = Document::parse_with_options(&text, options()) else {
        return Vec::new();
    };
    let images = document.descendants().filter(|&n| kind(n) == "image");
    images
        .filter_map(|image| {
            let uri = lumit_ingress::unescape(picture_name(image)?);
            let file = crate::files::find(&r.dir, crate::files::relative(&uri))?;
            let picture = image::ImageReader::open(&file).ok()?;
            let known = picture.with_guessed_format().ok()?.format();
            known.map(|_| file)
        })
        .collect()
}

fn picture_name<'a>(image: Xml<'a, 'a>) -> Option<&'a str> {
    let from = child(image, "init_from")?;
    let from = child(from, "ref").unwrap_or(from);
    Some(text(from)).filter(|t| !t.is_empty())
}

fn source(r: &mut Reader) -> Result<String, SceneError> {
    let bytes = r.read_file(r.path)?;
    r.take(bytes.len().saturating_mul(4))?;
    let pairs = |join: fn([u8; 2]) -> u16| {
        let pairs = bytes[2..].chunks_exact(2).map(|b| join([b[0], b[1]]));
        char::decode_utf16(pairs)
            .map(|c| c.unwrap_or('?'))
            .collect()
    };
    let text: String = match bytes.get(..2) {
        Some([0xff, 0xfe]) => pairs(u16::from_le_bytes),
        Some([0xfe, 0xff]) => pairs(u16::from_be_bytes),
        _ => String::from_utf8_lossy(&bytes).into_owned(),
    };
    let spaces = text.matches("xmlns").count();
    r.take(spaces.saturating_mul(spaces))?;
    for tag in text.split('<') {
        let given = tag.bytes().filter(|&b| b == b'=').count();
        r.step(0, given.saturating_mul(given))?;
    }
    if deepest(&text) > DEEPEST_XML {
        return Err(r.too_large());
    }
    Ok(text)
}

fn deepest(text: &str) -> usize {
    let (mut depth, mut most) = (0usize, 0);
    let mut left = text;
    while let Some(at) = left.find('<') {
        left = &left[at..];
        let hidden = [("<!--", "-->"), ("<![CDATA[", "]]>"), ("<?", "?>")];
        let within = |(start, end)| Some((left.strip_prefix(start)?, end));
        if let Some((inside, end)) = hidden.into_iter().find_map(within) {
            left = inside.split_once(end).map_or("", |(_, rest)| rest);
            continue;
        }
        let mut quote = None;
        let end = left.bytes().position(|b| {
            match quote {
                Some(open) if open == b => quote = None,
                None if b == b'"' || b == b'\'' => quote = Some(b),
                _ => {}
            }
            b == b'>' && quote.is_none()
        });
        let (tag, rest) = left.split_at(end.unwrap_or(left.len()));
        if tag.starts_with("</") {
            depth = depth.saturating_sub(1);
        } else if !tag.ends_with('/') {
            depth += 1;
            most = most.max(depth);
        }
        left = rest;
    }
    most
}

pub(crate) fn read(r: &mut Reader) -> Result<ModelScene, SceneError> {
    let source = source(r)?;
    let document = Document::parse_with_options(&source, options()).map_err(|e| match e {
        roxmltree::Error::NodesLimitReached => r.too_large(),
        e => r.fail(e),
    })?;
    let root = document.root_element();
    if kind(root) != "COLLADA" {
        return Err(r.fail("it isn't a COLLADA file"));
    }
    let mut dae = Dae {
        binds_beside: binds_beside(root).unwrap_or(false),
        ..Dae::default()
    };
    for n in document.descendants() {
        if let Some(id) = n.attribute("id") {
            dae.ids.entry(id).or_insert(n);
        }
    }
    dae.find_curves(r, root)?;
    let view = child(root, "scene").and_then(|s| child(s, "instance_visual_scene"));
    let view = view.and_then(|v| dae.find(v.attribute("url")?));
    let view = view.or_else(|| child(child(root, "library_visual_scenes")?, "visual_scene"));
    if let Some(view) = view {
        dae.walk(r, view, upright(root))?;
    }
    dae.join_bones(r)?;
    let mut scene = dae.scene;
    if scene.meshes.is_empty() && scene.cameras.is_empty() {
        return Err(r.fail("it has no faces"));
    }
    scene.nodes = dae.tree.nodes;
    if !dae.clip.channels.is_empty() {
        scene.clips.push(dae.clip);
    }
    Ok(scene)
}

fn binds_beside(root: Xml) -> Option<bool> {
    let by = child(
        child(child(root, "asset")?, "contributor")?,
        "authoring_tool",
    )?;
    let mut version = text(by).strip_prefix("Blender ")?.split(['.', ' ']);
    let mut part = || version.next()?.parse::<u32>().ok();
    Some((part()?, part()?) >= (2, 80))
}

fn upright(root: Xml) -> Mat4 {
    let asset = child(root, "asset");
    let unit = asset.and_then(|a| child(a, "unit"));
    let metre = unit.and_then(|u| u.attribute("meter"));
    let metre = metre.map_or(1.0, |m| number(&m.replace(',', ".")));
    let metre = if metre > 0.0 { metre } else { 1.0 };
    let turn = match asset.and_then(|a| child(a, "up_axis")).map(text) {
        Some("Z_UP") => [Vec3::X, Vec3::NEG_Z, Vec3::Y],
        Some("X_UP") => [Vec3::Y, Vec3::NEG_X, Vec3::Z],
        _ => Vec3::AXES,
    };
    let [x, y, z] = turn.map(|axis| (axis * metre).extend(0.0));
    Mat4::from_cols(x, y, z, glam::Vec4::W)
}

impl<'a> Dae<'a> {
    fn find(&self, url: &str) -> Option<Xml<'a, 'a>> {
        self.ids.get(url.strip_prefix('#').unwrap_or(url)).copied()
    }

    fn numbers(&mut self, r: &mut Reader, of: Xml<'a, 'a>) -> Result<Rc<Vec<f32>>, SceneError> {
        if let Some(kept) = self.numbers.get(&of.id()) {
            return Ok(Rc::clone(kept));
        }
        let text = text(of);
        r.take(text.len().saturating_mul(2))?;
        let all = Rc::new(text.split_ascii_whitespace().map(number).collect());
        self.numbers.insert(of.id(), Rc::clone(&all));
        Ok(all)
    }

    fn source(&mut self, r: &mut Reader, url: &str) -> Result<Option<Source>, SceneError> {
        let Some(source) = self.find(url) else {
            return Ok(None);
        };
        scan(r, source)?;
        let accessor = child(source, "technique_common").and_then(|t| child(t, "accessor"));
        let array = accessor.and_then(|a| self.find(a.attribute("source")?));
        let Some(array) = array.or_else(|| child(source, "float_array")) else {
            return Ok(None);
        };
        let values = self.numbers(r, array)?;
        Ok(Some(Source {
            values,
            first: accessor.map_or(0, |a| whole(a, "offset", 0)),
            stride: accessor.map_or(1, |a| whole(a, "stride", 1).max(1)),
        }))
    }

    fn input(
        &mut self,
        r: &mut Reader,
        of: Xml<'a, 'a>,
        semantic: &str,
    ) -> Result<Option<Source>, SceneError> {
        match input(of, semantic).and_then(|i| i.attribute("source")) {
            Some(url) => self.source(r, url),
            None => Ok(None),
        }
    }

    fn words(
        &self,
        r: &mut Reader,
        of: Xml<'a, 'a>,
        semantic: &str,
    ) -> Result<Vec<&'a str>, SceneError> {
        let source = input(of, semantic).and_then(|i| self.find(i.attribute("source")?));
        source.map_or(Ok(()), |s| scan(r, s))?;
        let arrays = ["Name_array", "IDREF_array", "SIDREF_array"];
        let Some(array) = source.and_then(|s| arrays.iter().find_map(|a| child(s, a))) else {
            return Ok(Vec::new());
        };
        let text = text(array);
        r.take(text.len().saturating_mul(8))?;
        Ok(text.split_ascii_whitespace().collect())
    }

    fn find_curves(&mut self, r: &mut Reader, root: Xml<'a, 'a>) -> Result<(), SceneError> {
        let libraries = named(root, "library_animations");
        let channels = libraries
            .flat_map(|l| l.descendants())
            .filter(|&n| kind(n) == "channel");
        for channel in channels {
            r.step(1, 1)?;
            let target = channel.attribute("target").and_then(|t| t.split_once('/'));
            let sampler = channel.attribute("source").and_then(|s| self.find(s));
            let (Some((id, target)), Some(sampler)) = (target, sampler) else {
                continue;
            };
            let end = target.find(['.', '(']).unwrap_or(target.len());
            let (sid, member) = target.split_at(end);
            let member = match member.trim_start_matches('.') {
                "" => None,
                "X" | "R" => Some(0),
                "Y" | "G" => Some(1),
                "Z" | "B" => Some(2),
                "W" | "A" | "ANGLE" => Some(3),
                more => {
                    let mut at = more
                        .split(['(', ')'])
                        .filter(|n| !n.is_empty())
                        .map(|n| n.parse().unwrap_or(usize::from(u16::MAX)));
                    let across = at.next().unwrap_or(0usize);
                    Some(across.saturating_add(at.next().unwrap_or(0).saturating_mul(4)))
                }
            };
            scan(r, sampler)?;
            let times = self.input(r, sampler, "INPUT")?;
            let values = self.input(r, sampler, "OUTPUT")?;
            let (Some(times), Some(values)) = (times, values) else {
                continue;
            };
            let rising = times.values.windows(2).all(|t| t[0] <= t[1]);
            if !rising || times.values.is_empty() || values.count() < times.values.len() {
                continue;
            }
            let curve = Rc::new(Curve {
                sid,
                member,
                times: times.values,
                values,
                kinds: self.words(r, sampler, "INTERPOLATION")?,
                leaving: self.input(r, sampler, "OUT_TANGENT")?,
                coming: self.input(r, sampler, "IN_TANGENT")?,
            });
            self.curves.entry(id).or_default().push(curve);
        }
        Ok(())
    }

    fn walk(&mut self, r: &mut Reader, view: Xml<'a, 'a>, up: Mat4) -> Result<(), SceneError> {
        let mut stack: Vec<(Xml, Option<usize>)> = Vec::new();
        let within = |r: &mut Reader, dae: &Self, of: Xml<'a, 'a>| {
            let mut found = Vec::new();
            for c in of.children() {
                r.step(0, 1)?;
                let next = match kind(c) {
                    "node" => Some(c),
                    "instance_node" => dae.find(c.attribute("url").unwrap_or_default()),
                    _ => continue,
                };
                match next {
                    Some(next) => {
                        r.step(1, 0)?;
                        found.push(next);
                    }
                    None => r.miss(c.attribute("url").unwrap_or_default())?,
                }
            }
            found.reverse();
            Ok::<_, SceneError>(found)
        };
        stack.extend(within(r, self, view)?.into_iter().map(|n| (n, None)));
        while let Some((xml, parent)) = stack.pop() {
            let base = if parent.is_none() { up } else { Mat4::IDENTITY };
            let at = self.add(r, xml, parent, base)?;
            let children = within(r, self, xml)?;
            stack.extend(children.into_iter().map(|n| (n, Some(at))));
        }
        Ok(())
    }

    fn add(
        &mut self,
        r: &mut Reader,
        xml: Xml<'a, 'a>,
        parent: Option<usize>,
        base: Mat4,
    ) -> Result<usize, SceneError> {
        let mut steps = Vec::new();
        let mut rest = Vec::new();
        for c in xml.children() {
            if STEPS.contains(&kind(c)) {
                r.step(0, 1)?;
                steps.push(c);
                rest.push(self.numbers(r, c)?.iter().take(16).copied().collect());
            }
        }
        let place = |values: &[Vec<f32>]| {
            let each = steps.iter().zip(values);
            each.fold(base, |m, (step, v)| m * placed_by(kind(*step), v))
        };
        let name = xml.attribute("name").or(xml.attribute("id"));
        let made = node(name.unwrap_or_default().into(), place(&rest));
        let at = self.tree.add(r, parent, made)?;
        self.made.push(xml);

        let curves = xml.attribute("id").and_then(|id| self.curves.get(id));
        let mut moving = Vec::new();
        for curve in curves.into_iter().flatten() {
            r.step(0, steps.len() + 1)?;
            let step = steps
                .iter()
                .position(|s| s.attribute("sid") == Some(curve.sid));
            moving.extend(step.map(|s| (s, Rc::clone(curve))));
        }
        if !moving.is_empty() {
            let turning = moving.iter().any(|m| kind(steps[m.0]) == "rotate");
            let (times, how) = moments(r, &moving, turning)?;
            r.take(times.len().saturating_mul(120))?;
            let mut places = Vec::with_capacity(times.len());
            for &t in &times {
                r.step(0, moving.len() * 16 + steps.len())?;
                let mut values = rest.clone();
                for (step, curve) in &moving {
                    curve.sample(t, &mut values[*step]);
                }
                places.push(place(&values));
            }
            turns(&mut self.clip, at, how, &times, &places);
        }

        let mut first = true;
        for c in xml.children() {
            let what = kind(c);
            let url = c.attribute("url").unwrap_or_default();
            if what == "instance_camera" {
                self.tree.nodes[at].camera = self.find(url).and_then(|x| self.camera(x));
            }
            if what != "instance_geometry" && what != "instance_controller" {
                continue;
            }
            scan(r, c)?;
            r.step(1, 0)?;
            let Some(shape) = self.find(url) else {
                r.miss(url)?;
                continue;
            };
            let bound = self.bound(r, c)?;
            let Some((mesh, skin)) = self.shape(r, c, shape, bound)? else {
                continue;
            };
            let holder = if first {
                at
            } else {
                let name = shape.attribute("name").or(shape.attribute("id"));
                let extra = node(name.unwrap_or_default().into(), Mat4::IDENTITY);
                self.made.push(shape);
                self.tree.add(r, Some(at), extra)?
            };
            first = false;
            self.tree.nodes[holder].mesh = Some(mesh);
            self.tree.nodes[holder].skin = skin;
        }
        Ok(at)
    }

    fn camera(&mut self, xml: Xml<'a, 'a>) -> Option<usize> {
        if let Some(&kept) = self.cameras.get(&xml.id()) {
            return Some(kept);
        }
        let optics = child(child(xml, "optics")?, "technique_common")?;
        let lens = optics.children().find(Xml::is_element)?;
        let get = |name: &'static str| {
            child(lens, name)
                .map(|n| number(text(n)))
                .filter(|&n| n > 0.0)
        };
        let shape = get("aspect_ratio").unwrap_or(16.0 / 9.0);
        let projection = if lens.has_tag_name("orthographic") {
            let ymag = get("ymag").or_else(|| Some(get("xmag")? / shape));
            Projection::Orthographic { ymag: ymag? }
        } else {
            let across = |x: f32| 2.0 * ((x.to_radians() / 2.0).tan() / shape).atan();
            let yfov = get("yfov").map(f32::to_radians);
            let yfov = yfov.or_else(|| get("xfov").map(across))?;
            Projection::Perspective { yfov }
        };
        self.scene.cameras.push(Camera {
            name: xml.attribute("name").unwrap_or_default().into(),
            projection,
        });
        let at = self.scene.cameras.len() - 1;
        self.cameras.insert(xml.id(), at);
        Some(at)
    }

    fn bound(&mut self, r: &mut Reader, of: Xml<'a, 'a>) -> Result<Bound<'a>, SceneError> {
        let common = child(of, "bind_material").and_then(|b| child(b, "technique_common"));
        let mut bound = Vec::new();
        for one in common
            .into_iter()
            .flat_map(|c| named(c, "instance_material"))
        {
            r.step(0, 1)?;
            let target = one.attribute("target").and_then(|t| self.find(t));
            if let (Some(symbol), Some(target)) = (one.attribute("symbol"), target) {
                bound.push((symbol, self.material(r, target)?));
            }
        }
        r.take(bound.len().saturating_mul(24))?;
        Ok(bound)
    }

    fn material(&mut self, r: &mut Reader, xml: Xml<'a, 'a>) -> Result<usize, SceneError> {
        if let Some(&kept) = self.materials.get(&xml.id()) {
            return Ok(kept);
        }
        r.step(1, 0)?;
        scan(r, xml)?;
        let mut made = Material {
            name: xml.attribute("name").unwrap_or_default().into(),
            base_colour: [0.8, 0.8, 0.8, 1.0],
            metallic: 0.0,
            roughness: 0.5,
            double_sided: true,
            ..Material::default()
        };
        let effect = child(xml, "instance_effect").and_then(|i| self.find(i.attribute("url")?));
        effect.map_or(Ok(()), |e| scan(r, e))?;
        let profile = effect.and_then(|e| child(e, "profile_COMMON"));
        let shader = profile.and_then(|p| child(p, "technique")).and_then(|t| {
            let kinds = ["phong", "blinn", "lambert", "constant"];
            t.children().find(|&c| kinds.contains(&kind(c)))
        });
        if let (Some(profile), Some(shader)) = (profile, shader) {
            let float = |name: &'static str| {
                let value = child(child(shader, name)?, "float")?;
                Some(number(text(value)))
            };
            let colour = |name: &'static str| {
                let mut out = [0.0, 0.0, 0.0, 1.0];
                let words = text(child(child(shader, name)?, "color")?);
                for (slot, word) in out.iter_mut().zip(words.split_ascii_whitespace()) {
                    *slot = number(word);
                }
                Some(out)
            };
            let grey = |[r, g, b, _]: [f32; 4]| 0.2126 * r + 0.7152 * g + 0.0722 * b;
            if let Some(diffuse) = colour("diffuse") {
                made.base_colour = diffuse;
            } else if shader.has_tag_name("constant") {
                made.base_colour = [0.0, 0.0, 0.0, 1.0];
            }
            made.base_colour_texture = self.texture(r, profile, shader, "diffuse")?;
            if made.base_colour_texture.is_some() {
                made.base_colour = [1.0; 4];
            }
            let [red, green, blue, _] = colour("emission").unwrap_or_default();
            made.emissive = [red, green, blue];
            made.emissive_texture = self.texture(r, profile, shader, "emission")?;
            if made.emissive_texture.is_some() {
                made.emissive = [1.0; 3];
            }
            if let Some(shine) = float("shininess").filter(|&s| s > 1.0) {
                made.roughness = (2.0 / (shine + 2.0)).sqrt();
            }
            let mirror = colour("reflective").map_or(1.0, grey);
            made.metallic = (float("reflectivity").unwrap_or(0.0) * mirror).clamp(0.0, 1.0);
            let clear = child(shader, "transparent");
            if clear.is_some_and(|c| child(c, "texture").is_some()) {
                made.alpha_mode = AlphaMode::Blend;
            } else if let (Some(clear), Some(c)) = (clear, colour("transparent")) {
                let much = float("transparency").unwrap_or(1.0);
                let alpha = match clear.attribute("opaque") {
                    Some("RGB_ZERO") => 1.0 - grey(c) * much,
                    Some("RGB_ONE") => grey(c) * much,
                    Some("A_ZERO") => 1.0 - c[3] * much,
                    _ => c[3] * much,
                };
                if alpha > 0.0 && alpha < 1.0 {
                    made.alpha_mode = AlphaMode::Blend;
                    made.base_colour[3] = alpha;
                }
            }
        }
        self.scene.materials.push(made);
        let at = self.scene.materials.len() - 1;
        self.materials.insert(xml.id(), at);
        Ok(at)
    }

    fn texture(
        &mut self,
        r: &mut Reader,
        profile: Xml<'a, 'a>,
        shader: Xml<'a, 'a>,
        slot: &'static str,
    ) -> Result<Option<TextureRef>, SceneError> {
        let named_in = child(shader, slot).and_then(|s| child(s, "texture"));
        let Some(name) = named_in.and_then(|t| t.attribute("texture")) else {
            return Ok(None);
        };
        let param =
            |sid: &str| named(profile, "newparam").find(|p| p.attribute("sid") == Some(sid));
        let sampler = param(name).and_then(|p| p.children().find(Xml::is_element));
        let image = sampler.map_or(Some(name), |s| {
            if let Some(image) = child(s, "instance_image") {
                return image.attribute("url");
            }
            let surface = child(param(text(child(s, "source")?))?, "surface")?;
            Some(text(child(surface, "init_from")?))
        });
        let Some(image) = image.and_then(|i| self.find(i)) else {
            return Ok(None);
        };
        let wrap = |name: &'static str| match sampler.and_then(|s| child(s, name)).map(text) {
            Some("CLAMP" | "BORDER") => Wrap::Clamp,
            Some("MIRROR") => Wrap::Mirror,
            _ => Wrap::Repeat,
        };
        let (wrap_u, wrap_v) = (wrap("wrap_s"), wrap("wrap_t"));
        let key = (image.id(), wrap_u, wrap_v);
        let texture = match self.textures.get(&key) {
            Some(&kept) => kept,
            None => {
                let uri = picture_name(image).unwrap_or_default();
                let picture = match r.fetch_beside(uri)? {
                    Some(bytes) => r.decode(&bytes, uri)?,
                    None => None,
                };
                self.scene.textures.push(Texture {
                    name: image.attribute("name").unwrap_or_default().into(),
                    image: picture,
                    wrap_u,
                    wrap_v,
                    nearest: false,
                });
                self.textures.insert(key, self.scene.textures.len() - 1);
                self.scene.textures.len() - 1
            }
        };
        Ok(Some(TextureRef {
            texture,
            uv_set: 0,
            transform: None,
        }))
    }

    fn shape(
        &mut self,
        r: &mut Reader,
        instance: Xml<'a, 'a>,
        shape: Xml<'a, 'a>,
        bound: Bound<'a>,
    ) -> Result<Option<(usize, Option<usize>)>, SceneError> {
        let skin = child(shape, "skin");
        let mut geometry = Some(shape);
        for _ in 0..4 {
            geometry.map_or(Ok(()), |g| r.step(0, g.children().count()))?;
            let inner = geometry.and_then(|g| child(g, "skin").or_else(|| child(g, "morph")));
            let Some(inner) = inner else {
                break;
            };
            geometry = inner.attribute("source").and_then(|s| self.find(s));
        }
        let Some(mesh) = geometry.and_then(|g| child(g, "mesh")) else {
            return Ok(None);
        };
        let weights = match skin {
            Some(skin) => Some(self.weights(r, skin)?),
            None => None,
        };
        let key = (shape.id(), bound);
        let made = match self.meshes.get(&key) {
            Some(&kept) => kept,
            None => {
                let primitives = self.primitives(r, mesh, &key.1, weights.as_deref())?;
                self.scene.meshes.push(Mesh {
                    name: geometry
                        .and_then(|g| g.attribute("name").or(g.attribute("id")))
                        .unwrap_or_default()
                        .into(),
                    primitives,
                    ..Mesh::default()
                });
                self.meshes.insert(key, self.scene.meshes.len() - 1);
                self.scene.meshes.len() - 1
            }
        };
        let skin = match skin {
            Some(skin) => self.skin(r, instance, skin)?,
            None => None,
        };
        Ok(Some((made, skin)))
    }

    fn weights(&mut self, r: &mut Reader, skin: Xml<'a, 'a>) -> Result<Rc<Weights>, SceneError> {
        if let Some(kept) = self.weights.get(&skin.id()) {
            return Ok(Rc::clone(kept));
        }
        let mut made = Weights {
            joints: Vec::new(),
            shares: Vec::new(),
        };
        if let Some(list) = child(skin, "vertex_weights") {
            let shares = self.input(r, list, "WEIGHT")?;
            let offset = |s| input(list, s).map_or(0, |i| whole(i, "offset", 0));
            let (joint_at, share_at) = (offset("JOINT"), offset("WEIGHT"));
            let stride = stride(list);
            let counts = child(list, "vcount").map_or(Ok(Vec::new()), |n| indices(r, n))?;
            let all = child(list, "v").map_or(Ok(Vec::new()), |n| indices(r, n))?;
            r.take(counts.len().saturating_mul(24))?;
            let mut rows = all.chunks_exact(stride);
            let mut mine: Vec<(f32, u16)> = Vec::new();
            for &count in &counts {
                mine.clear();
                for row in rows.by_ref().take(count as usize) {
                    let share = shares
                        .as_ref()
                        .and_then(|s| s.at::<1>(row[share_at] as usize));
                    let share = share.map_or(0.0, |s| s[0]);
                    if share > 0.0 && row[joint_at] != u32::MAX {
                        mine.push((share, u16::try_from(row[joint_at]).unwrap_or(u16::MAX)));
                    }
                }
                mine.sort_by(|a, b| b.0.total_cmp(&a.0));
                mine.truncate(4);
                let total: f32 = mine.iter().map(|m| m.0).sum();
                let mut joints = [0; 4];
                let mut shares = [1.0, 0.0, 0.0, 0.0];
                for (k, &(share, joint)) in mine.iter().enumerate() {
                    joints[k] = joint;
                    shares[k] = share / total;
                }
                made.joints.push(joints);
                made.shares.push(shares);
            }
        }
        let made = Rc::new(made);
        self.weights.insert(skin.id(), Rc::clone(&made));
        Ok(made)
    }

    fn skin(
        &mut self,
        r: &mut Reader,
        instance: Xml<'a, 'a>,
        skin: Xml<'a, 'a>,
    ) -> Result<Option<usize>, SceneError> {
        let Some(joints) = child(skin, "joints") else {
            return Ok(None);
        };
        let shape = child(skin, "bind_shape_matrix");
        let shape = match shape {
            Some(n) => placed_by("matrix", &self.numbers(r, n)?),
            None => Mat4::IDENTITY,
        };
        let shape = if self.binds_beside {
            self.above(r, instance)? * shape
        } else {
            shape
        };
        let names = self.words(r, joints, "JOINT")?;
        let binds = self.input(r, joints, "INV_BIND_MATRIX")?;
        r.take(names.len().saturating_mul(128))?;
        let bind = |k: usize| {
            let m = binds
                .as_ref()
                .and_then(|b| b.at::<16>(k))
                .unwrap_or_default();
            (placed_by("matrix", &m) * shape).to_cols_array_2d()
        };
        self.scene.skins.push(Skin {
            inverse_bind: (0..names.len()).map(bind).collect(),
            ..Skin::default()
        });
        let under = named(instance, "skeleton").map(|s| text(s).trim_start_matches('#'));
        self.bones.push(Bones {
            names,
            under: under.collect(),
        });
        Ok(Some(self.scene.skins.len() - 1))
    }

    fn above(&mut self, r: &mut Reader, instance: Xml<'a, 'a>) -> Result<Mat4, SceneError> {
        let mut world = Mat4::IDENTITY;
        let nodes = instance.ancestors().filter(|&n| kind(n) == "node");
        for node in nodes.skip(1) {
            let mut own = Mat4::IDENTITY;
            for c in node.children().filter(|&c| STEPS.contains(&kind(c))) {
                r.step(0, 1)?;
                own *= placed_by(kind(c), &self.numbers(r, c)?);
            }
            world = own * world;
        }
        Ok(world)
    }

    fn join_bones(&mut self, r: &mut Reader) -> Result<(), SceneError> {
        let nodes = &self.tree.nodes;
        for (bones, skin) in self.bones.iter().zip(&mut self.scene.skins) {
            r.step(0, nodes.len().saturating_mul(1 + bones.under.len()))?;
            let mut inside = vec![false; nodes.len()];
            let mut found: HashMap<&str, usize> = HashMap::new();
            let mut outside: HashMap<&str, usize> = HashMap::new();
            for (k, xml) in self.made.iter().enumerate() {
                if xml
                    .attribute("id")
                    .is_some_and(|id| bones.under.contains(&id))
                {
                    inside[k] = true;
                }
                for &c in nodes.get(k).map_or(&[][..], |n| &n.children) {
                    inside[c] |= inside[k];
                }
                let list = if inside[k] { &mut found } else { &mut outside };
                for name in ["sid", "id", "name"] {
                    if let Some(name) = xml.attribute(name) {
                        list.entry(name).or_insert(k);
                    }
                }
            }
            let joint = |name: &&str| found.get(name).or(outside.get(name)).copied();
            skin.joints = bones
                .names
                .iter()
                .map(|n| joint(n).unwrap_or(usize::MAX))
                .collect();
        }
        Ok(())
    }

    fn primitives(
        &mut self,
        r: &mut Reader,
        mesh: Xml<'a, 'a>,
        bound: &Bound<'a>,
        weights: Option<&Weights>,
    ) -> Result<Vec<Primitive>, SceneError> {
        scan(r, mesh)?;
        let Some(vertices) = child(mesh, "vertices") else {
            return Ok(Vec::new());
        };
        let Some(places) = self.input(r, vertices, "POSITION")? else {
            return Ok(Vec::new());
        };
        r.take(places.count().saturating_mul(12))?;
        let points: Vec<[f32; 3]> = (0..places.count()).map_while(|k| places.at(k)).collect();
        let mut made = Vec::new();
        for shape in mesh.children().filter(|&c| SHAPES.contains(&kind(c))) {
            r.step(1, vertices.children().count())?;
            let stride = stride(shape);
            let (all, rows, sizes) = corners(r, shape, stride)?;
            if rows.is_empty() {
                continue;
            }
            r.take(rows.len().saturating_mul(CORNER_BYTES))?;
            let start = input(shape, "VERTEX").map_or(0, |i| whole(i, "offset", 0));
            let pick = |offset: usize| {
                let at = rows.iter().map(move |&row| row as usize * stride + offset);
                at.map(|at| all.get(at).copied().unwrap_or(u32::MAX))
            };
            let mut faces = Faces::new(r, &points, sizes, pick(start).collect())?;
            let mut find = |semantic: &str| {
                let own = input(shape, semantic);
                let one = own.or_else(|| input(vertices, semantic));
                let offset = own.map_or(start, |i| whole(i, "offset", 0));
                let source = match one.and_then(|i| i.attribute("source")) {
                    Some(url) => self.source(r, url)?,
                    None => None,
                };
                Ok::<_, SceneError>(source.map(|s| (s, offset)))
            };
            let (normals, uvs, colours) = (find("NORMAL")?, find("TEXCOORD")?, find("COLOR")?);
            faces.normals = match normals {
                Some((source, offset)) => pick(offset)
                    .map(|k| Vec3::from(source.at(k as usize).unwrap_or_default()))
                    .map(|n| n.normalize_or(Vec3::Y).to_array())
                    .collect(),
                None => faces.shade(&points, false),
            };
            if let Some((source, offset)) = uvs {
                let at = |k: u32| source.at(k as usize).unwrap_or_default();
                faces.uv0 = pick(offset).map(at).map(|[u, v]| [u, 1.0 - v]).collect();
            }
            if let Some((source, offset)) = colours {
                let at = |k: u32| {
                    let [r, g, b] = source.at(k as usize).unwrap_or([1.0; 3]);
                    let alpha = source.at::<4>(k as usize).filter(|_| source.stride > 3);
                    [linear(r), linear(g), linear(b), alpha.map_or(1.0, |c| c[3])]
                };
                faces.colours = pick(offset).map(at).collect();
            }
            let symbol = shape.attribute("material");
            let material = symbol.and_then(|s| Some(bound.iter().find(|b| b.0 == s)?.1));
            let (mut p, from) = faces.primitive(r, 0..faces.count(), material)?;
            if let Some(weights) = weights {
                for &c in &from {
                    let v = faces.corners[c as usize] as usize;
                    p.joints
                        .push(weights.joints.get(v).copied().unwrap_or_default());
                    p.weights.push(
                        weights
                            .shares
                            .get(v)
                            .copied()
                            .unwrap_or([1.0, 0.0, 0.0, 0.0]),
                    );
                }
            }
            made.push(p);
        }
        Ok(made)
    }
}

fn input<'a>(of: Xml<'a, 'a>, semantic: &str) -> Option<Xml<'a, 'a>> {
    let mine = |i: &Xml| i.attribute("semantic") == Some(semantic);
    named(of, "input")
        .filter(mine)
        .min_by_key(|i| whole(*i, "set", 0))
}

fn stride(of: Xml) -> usize {
    let last = named(of, "input").map(|i| whole(i, "offset", 0)).max();
    last.unwrap_or(0).saturating_add(1)
}

fn indices(r: &mut Reader, of: Xml) -> Result<Vec<u32>, SceneError> {
    let text = text(of);
    r.take(text.len().saturating_mul(2))?;
    let each = text.split_ascii_whitespace();
    Ok(each.map(|w| w.parse().unwrap_or(u32::MAX)).collect())
}

type Corners = (Vec<u32>, Vec<u32>, Vec<u32>);

fn corners(r: &mut Reader, shape: Xml, stride: usize) -> Result<Corners, SceneError> {
    let (mut all, mut runs) = (Vec::new(), Vec::new());
    let holes = named(shape, "ph").filter_map(|ph| child(ph, "p"));
    for p in named(shape, "p").chain(holes) {
        let mut run = indices(r, p)?;
        run.truncate(run.len() / stride * stride);
        let start = (all.len() / stride) as u32;
        all.append(&mut run);
        runs.push(start..(all.len() / stride) as u32);
    }
    let (mut rows, mut sizes) = (Vec::new(), Vec::new());
    r.take(all.len().saturating_mul(16))?;
    let mut triangle = |a: u32, b: u32, c: u32| {
        rows.extend([a, b, c]);
        sizes.push(3);
    };
    match kind(shape) {
        "triangles" => {
            for run in runs {
                let start = run.start;
                (0..run.len() as u32 / 3).for_each(|k| {
                    let at = start + k * 3;
                    triangle(at, at + 1, at + 2);
                });
            }
        }
        "tristrips" => {
            for run in runs {
                for (k, at) in (run.start..run.end.saturating_sub(2)).enumerate() {
                    let odd = (k % 2) as u32;
                    triangle(at + odd, at + 1 - odd, at + 2);
                }
            }
        }
        "trifans" => {
            for run in runs {
                for at in run.start + 1..run.end.saturating_sub(1) {
                    triangle(run.start, at, at + 1);
                }
            }
        }
        "polygons" => {
            sizes = runs.iter().map(|run| run.len() as u32).collect();
            rows = runs.into_iter().flatten().collect();
        }
        _ => {
            sizes = child(shape, "vcount").map_or(Ok(Vec::new()), |n| indices(r, n))?;
            rows = runs.into_iter().flatten().collect();
        }
    }
    Ok((all, rows, sizes))
}
