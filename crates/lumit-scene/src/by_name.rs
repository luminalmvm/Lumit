use std::path::{Component, Path, PathBuf};

use crate::files::{allowed, Reader, SENT};
use crate::{Image, Material, ModelScene, SceneError, Texture, TextureRef};

const PICTURES: [&str; 6] = ["png", "jpg", "jpeg", "tga", "bmp", "webp"];
const MOST: usize = 2000;
const FOLDERS: [&str; 5] = ["textures", "texture", "tex", "maps", "images"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Colour,
    Normal,
    NormalDown,
    Metal,
    Rough,
    Gloss,
    Packed,
    MetalRough,
    Occlusion,
    Emissive,
    Other,
    Plain,
}

const WORDS: [(&str, Kind); 67] = [
    ("basecolor", Kind::Colour),
    ("basecolour", Kind::Colour),
    ("albedo", Kind::Colour),
    ("albedotransparency", Kind::Colour),
    ("diffuse", Kind::Colour),
    ("diff", Kind::Colour),
    ("color", Kind::Colour),
    ("colour", Kind::Colour),
    ("normal", Kind::Normal),
    ("normals", Kind::Normal),
    ("normalmap", Kind::Normal),
    ("nrm", Kind::Normal),
    ("normalopengl", Kind::Normal),
    ("normalgl", Kind::Normal),
    ("normaldirectx", Kind::NormalDown),
    ("normaldx", Kind::NormalDown),
    ("metallic", Kind::Metal),
    ("metalness", Kind::Metal),
    ("metal", Kind::Metal),
    ("roughness", Kind::Rough),
    ("rough", Kind::Rough),
    ("gloss", Kind::Gloss),
    ("glossiness", Kind::Gloss),
    ("smoothness", Kind::Gloss),
    ("occlusionroughnessmetallic", Kind::Packed),
    ("orm", Kind::Packed),
    ("arm", Kind::Packed),
    ("metallicroughness", Kind::MetalRough),
    ("roughnessmetallic", Kind::MetalRough),
    ("ao", Kind::Occlusion),
    ("mixedao", Kind::Occlusion),
    ("occlusion", Kind::Occlusion),
    ("ambientocclusion", Kind::Occlusion),
    ("emissive", Kind::Emissive),
    ("emission", Kind::Emissive),
    ("emit", Kind::Emissive),
    ("col", Kind::Colour),
    ("bc", Kind::Colour),
    ("d", Kind::Colour),
    ("norm", Kind::Normal),
    ("n", Kind::Normal),
    ("m", Kind::Metal),
    ("rgh", Kind::Rough),
    ("r", Kind::Rough),
    ("e", Kind::Emissive),
    ("specular", Kind::Other),
    ("spec", Kind::Other),
    ("s", Kind::Other),
    ("height", Kind::Other),
    ("heightmap", Kind::Other),
    ("h", Kind::Other),
    ("displacement", Kind::Other),
    ("disp", Kind::Other),
    ("bump", Kind::Other),
    ("bumpmap", Kind::Other),
    ("opacity", Kind::Other),
    ("alpha", Kind::Other),
    ("transparency", Kind::Other),
    ("mask", Kind::Other),
    ("cavity", Kind::Other),
    ("curvature", Kind::Other),
    ("thickness", Kind::Other),
    ("subsurface", Kind::Other),
    ("metallicsmoothness", Kind::Other),
    ("rma", Kind::Other),
    ("mra", Kind::Other),
    ("id", Kind::Other),
];

#[derive(Debug, Clone)]
struct Picture {
    file: PathBuf,
    whole: String,
    of: Vec<String>,
    kind: Kind,
}

impl Picture {
    fn is_map(&self, of: &str) -> bool {
        !matches!(self.kind, Kind::Other | Kind::Plain) && joined(&self.of) == of
    }
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Set(Vec<(Kind, PathBuf)>);

impl Set {
    fn get(&self, kind: Kind) -> Option<&Path> {
        let found = self.0.iter().find(|(k, _)| *k == kind);
        found.map(|(_, file)| file.as_path())
    }

    pub fn files(self) -> impl Iterator<Item = PathBuf> {
        self.0.into_iter().map(|(_, file)| file)
    }
}

pub(crate) struct Pictures {
    all: Vec<Picture>,
    models: usize,
}

impl Pictures {
    pub fn of(files: &[PathBuf]) -> Self {
        Self {
            all: files.iter().cloned().filter_map(picture).collect(),
            models: 1,
        }
    }

    pub fn near(dir: &Path) -> Self {
        let mut held = Self {
            all: Vec::new(),
            models: 0,
        };
        if !allowed(dir) {
            return held;
        }
        let mut below = held.add(dir);
        below.sort();
        for folder in &below {
            held.add(folder);
        }
        let mut at = dir;
        while let Some(up) = at.parent() {
            let named = |p: &PathBuf| is_folder(p.file_name().unwrap_or_default());
            let beside = entries(up).filter(|p| p != at && named(p) && p.is_dir());
            let mut beside: Vec<_> = beside.collect();
            beside.sort();
            for folder in beside {
                held.add(&folder);
            }
            if !is_source(up) {
                break;
            }
            at = up;
        }
        held
    }

    fn likely(&self, materials: &[(String, bool)], sets: &mut [Set]) {
        let all: Vec<_> = materials.iter().map(|(n, _)| words(bare(n))).collect();
        let named: Vec<_> = all.iter().map(|words| stems(words)).collect();
        let goes_on = |p: &Picture| {
            let theirs = stems(&p.of);
            let own = |at: &usize| {
                let mut both = named[*at].iter().filter(|s| theirs.contains(s));
                both.any(|s| named.iter().filter(|n| n.contains(s)).count() == 1)
            };
            let mut owners = (0..named.len()).filter(own);
            let (Some(at), None) = (owners.next(), owners.next()) else {
                return None;
            };
            let known = |w: &String| all[at].iter().any(|m| unnumbered(m) == unnumbered(w));
            (p.kind == Kind::Colour || p.kind == Kind::Plain && p.of.iter().all(known))
                .then_some(at)
        };
        let goes: Vec<_> = self.all.iter().map(|p| (p, goes_on(p))).collect();
        for (at, set) in sets.iter_mut().enumerate() {
            if !materials[at].1 || !set.0.is_empty() {
                continue;
            }
            let found = goes.iter().filter(|(_, on)| *on == Some(at));
            let mut found: Vec<_> = found.map(|(p, _)| p).collect();
            found.dedup_by(|a, b| a.whole == b.whole);
            if let [one] = found[..] {
                set.0.push((Kind::Colour, one.file.clone()));
            }
        }
    }

    fn add(&mut self, folder: &Path) -> Vec<PathBuf> {
        let mut folders = Vec::new();
        let mut found = Vec::new();
        for path in entries(folder) {
            if path.is_dir() {
                folders.push(path);
            } else if crate::is_model(&path) {
                self.models += 1;
            } else if is_named_picture(&path) {
                found.extend(picture(path));
            }
        }
        found.sort_by(|a: &Picture, b| a.file.cmp(&b.file));
        self.all.extend(found);
        folders
    }

    pub fn same_name(&self, named: &str) -> Option<PathBuf> {
        let name = named.rsplit(['/', '\\']).next()?;
        let whole = joined(&words(bare(name)));
        let found = self.all.iter().find(|p| p.whole == whole)?;
        (!whole.is_empty()).then(|| found.file.clone())
    }

    pub fn sets(&self, materials: &[(String, bool)]) -> Vec<Set> {
        let of = |held: &dyn Fn(&Picture) -> bool| {
            let mut set = Set::default();
            for p in self.all.iter().filter(|p| held(p)) {
                if set.get(p.kind).is_none() {
                    set.0.push((p.kind, p.file.clone()));
                }
            }
            set
        };
        let names = materials.iter().map(|(name, _)| joined(&core(words(name))));
        let names: Vec<_> = names.collect();
        let mut sets: Vec<_> = names
            .iter()
            .zip(materials)
            .map(|(name, (_, wanted))| {
                if !wanted || name.len() < 3 {
                    return Set::default();
                }
                let mut set = of(&|p| p.is_map(name) && !names.contains(&p.whole));
                if set.get(Kind::Colour).is_none() {
                    let plain = self.all.iter().find(|p| p.whole == *name);
                    let plain = plain.map(|p| (Kind::Colour, p.file.clone()));
                    set.0.extend(plain);
                }
                set
            })
            .collect();
        if let ([(_, true)], [set], 1) = (materials, sets.as_mut_slice(), self.models) {
            let mut colours = self.all.iter().filter(|p| p.kind == Kind::Colour);
            if let (true, Some(one), None) = (set.0.is_empty(), colours.next(), colours.next()) {
                let name = joined(&one.of);
                *set = of(&|p| p.is_map(&name));
            }
        }
        self.likely(materials, &mut sets);
        sets
    }
}

pub(crate) fn stood_in(sets: &[Set], named: &str) -> bool {
    let name = named.rsplit(['/', '\\']).next().unwrap_or(named);
    let Some(lost) = picture(name.into()) else {
        return false;
    };
    let same: &[Kind] = match lost.kind {
        Kind::Normal | Kind::NormalDown => &[Kind::Normal, Kind::NormalDown],
        Kind::Metal => &[Kind::Metal, Kind::Packed, Kind::MetalRough],
        Kind::Rough => &[Kind::Rough, Kind::Gloss, Kind::Packed, Kind::MetalRough],
        Kind::Colour => &[Kind::Colour],
        _ => return false,
    };
    let mut found = sets.iter().flat_map(|set| &set.0);
    found.any(|(kind, file)| {
        same.contains(kind) && picture(file.clone()).is_some_and(|p| p.of == lost.of)
    })
}

fn entries(folder: &Path) -> impl Iterator<Item = PathBuf> {
    let read = std::fs::read_dir(folder).into_iter().flatten().flatten();
    read.take(MOST).map(|e| e.path()).filter(|p| {
        let name = p.file_name().unwrap_or_default().to_string_lossy();
        !name.starts_with('.')
    })
}

fn is_named_picture(path: &Path) -> bool {
    PICTURES.contains(&crate::extension(path).as_str())
}

fn bare(name: &str) -> &str {
    let mut name = name;
    while let Some((stem, ext)) = name.rsplit_once('.') {
        let ext = ext.to_lowercase();
        let known = PICTURES.contains(&ext.as_str());
        if stem.is_empty() || !known && !["tif", "tiff", "psd", "dds", "exr"].contains(&&*ext) {
            break;
        }
        name = stem;
    }
    name
}

fn words(name: &str) -> Vec<String> {
    let mut words = vec![String::new()];
    let mut low = false;
    for c in name.chars() {
        let turn = c.is_uppercase() && low;
        low = c.is_lowercase();
        if turn || !c.is_alphanumeric() {
            words.push(String::new());
        }
        if let Some(word) = words.last_mut().filter(|_| c.is_alphanumeric()) {
            word.extend(c.to_lowercase());
        }
    }
    words.retain(|w| !w.is_empty());
    words
}

fn core(mut words: Vec<String>) -> Vec<String> {
    let first = ["m", "mi", "mat", "t", "tx", "tex"];
    let last = ["mat", "mtl", "material", "sg"];
    if words.len() > 1 && first.contains(&&*words[0]) {
        words.remove(0);
    }
    if words.len() > 1 && words.last().is_some_and(|w| last.contains(&&**w)) {
        words.pop();
    }
    words
}

fn unnumbered(word: &str) -> &str {
    word.trim_end_matches(|c: char| c.is_ascii_digit())
}

fn stems(words: &[String]) -> Vec<&str> {
    let common = ["material", "texture", "mesh", "object", "default", "image"];
    let words = words.iter().map(|w| unnumbered(w));
    words
        .filter(|w| w.len() > 3 && !common.contains(w))
        .filter(|w| !WORDS.iter().any(|(known, _)| known == w))
        .collect()
}

fn joined(words: &[String]) -> String {
    words.concat()
}

fn is_size(word: &str) -> bool {
    let thousands = word.strip_suffix('k');
    thousands.is_some_and(|n| n.parse::<u8>().is_ok())
        || ["512", "1024", "2048", "4096", "8192"].contains(&word)
}

fn picture(file: PathBuf) -> Option<Picture> {
    let name = file.file_name()?.to_string_lossy().into_owned();
    let all = words(bare(&name));
    let mut parts = core(all.clone());
    parts.retain(|w| !is_size(w));
    let known = (0..parts.len()).find_map(|at| {
        let end = joined(&parts[at..]);
        let word = WORDS.iter().find(|(word, _)| *word == end)?;
        Some((at, word.1))
    });
    let (at, kind) = known.unwrap_or((parts.len(), Kind::Plain));
    Some(Picture {
        file,
        whole: joined(&core(all)),
        of: {
            parts.truncate(at);
            parts
        },
        kind,
    })
}

fn is_folder(name: &std::ffi::OsStr) -> bool {
    FOLDERS.contains(&name.to_string_lossy().to_lowercase().as_str())
}

fn is_source(dir: &Path) -> bool {
    dir.file_name().is_some_and(|name| name == "source")
}

pub(crate) fn placed(dir: &Path, name: &str) -> Option<PathBuf> {
    if name.contains(['\\', ':', '\0']) || !is_named_picture(Path::new(name)) || !allowed(dir) {
        return None;
    }
    let parts: Vec<_> = Path::new(name).components().collect();
    let up = parts.iter().take_while(|p| **p == Component::ParentDir);
    let up = up.count();
    let rest = &parts[up..];
    let plain = rest.iter().all(|p| matches!(p, Component::Normal(_)));
    if !plain || rest.is_empty() || rest.len() > 2 {
        return None;
    }
    let beside = up > 0;
    let named = rest.len() == 2 && is_folder(rest[0].as_os_str());
    let within = (1..up).all(|n| dir.ancestors().nth(n).is_some_and(is_source));
    let sent = dir.iter().any(|part| part == SENT);
    if beside && (!named || !within) {
        return None;
    }
    let whole = (!beside || !sent).then(|| dir.join(name));
    let packed = dir.join(rest[rest.len() - 1]);
    let mut files = whole.into_iter().chain([packed]);
    files.find(|file| allowed(file) && file.is_file())
}

pub(crate) fn name_from(dir: &Path, file: &Path) -> Option<String> {
    let mut above = String::new();
    for at in dir.ancestors() {
        if let Ok(rest) = file.strip_prefix(at) {
            return Some(above + &rest.to_str()?.replace('\\', "/"));
        }
        above += "../";
    }
    None
}

pub(crate) fn dress(
    r: &mut Reader,
    scene: &mut ModelScene,
    sets: Vec<Set>,
) -> Result<(), SceneError> {
    for (at, set) in sets.into_iter().enumerate() {
        r.check()?;
        let Some(mut material) = scene.materials.get(at).cloned() else {
            continue;
        };
        let shown = |t: Option<TextureRef>| {
            let texture = t.and_then(|t| scene.textures.get(t.texture));
            texture.is_some_and(|t| t.image.is_some())
        };
        let [coloured, bumped, shaded, lit, surfaced] = [
            material.base_colour_texture,
            material.normal_texture,
            material.occlusion_texture,
            material.emissive_texture,
            material.metallic_roughness_texture,
        ]
        .map(shown);
        let unless = |shown: bool, kind| set.get(kind).filter(|_| !shown);
        if let Some(colour) = open(r, unless(coloured, Kind::Colour)) {
            material.base_colour = [1.0, 1.0, 1.0, material.base_colour[3]];
            material.base_colour_texture = keep(scene, &material, "colour", colour);
        }
        let normal = open(r, unless(bumped, Kind::Normal)).or_else(|| {
            let mut down = open(r, unless(bumped, Kind::NormalDown))?;
            down.rgba8.chunks_exact_mut(4).for_each(|p| p[1] = !p[1]);
            Some(down)
        });
        if let Some(normal) = normal {
            material.normal_texture = keep(scene, &material, "normal", normal);
        }
        if !surfaced {
            surface(r, scene, &mut material, &set)?;
        }
        let packed = material.occlusion_texture == material.metallic_roughness_texture;
        let packed = packed && material.occlusion_texture.is_some();
        if let Some(shade) = open(r, unless(shaded || packed, Kind::Occlusion)) {
            material.occlusion_texture = keep(scene, &material, "occlusion", shade);
        }
        if let Some(glow) = open(r, unless(lit, Kind::Emissive)) {
            if glow.rgba8.chunks_exact(4).any(|p| p[..3] != [0; 3]) {
                material.emissive = [1.0; 3];
                material.emissive_texture = keep(scene, &material, "emissive", glow);
            }
        }
        scene.materials[at] = material;
    }
    Ok(())
}

fn surface(
    r: &mut Reader,
    scene: &mut ModelScene,
    material: &mut Material,
    set: &Set,
) -> Result<(), SceneError> {
    let whole = [Kind::Packed, Kind::MetalRough].map(|kind| (kind, set.get(kind)));
    for (kind, file) in whole {
        if let Some(both) = open(r, file) {
            let made = keep(scene, material, "metal-rough", both);
            material.metallic_roughness_texture = made;
            (material.metallic, material.roughness) = (1.0, 1.0);
            if kind == Kind::Packed && material.occlusion_texture.is_none() {
                material.occlusion_texture = made;
            }
            return Ok(());
        }
    }
    let metal = open(r, set.get(Kind::Metal));
    let rough = open(r, set.get(Kind::Rough)).or_else(|| {
        let mut gloss = open(r, set.get(Kind::Gloss))?;
        gloss.rgba8.chunks_exact_mut(4).for_each(|p| p[0] = !p[0]);
        Some(gloss)
    });
    if let Some(both) = metal_rough(r, metal.as_ref(), rough.as_ref())? {
        material.metallic_roughness_texture = keep(scene, material, "metal-rough", both);
        if metal.is_some() {
            material.metallic = 1.0;
        }
        if rough.is_some() {
            material.roughness = 1.0;
        }
    }
    Ok(())
}

pub(crate) fn metal_rough(
    r: &mut Reader,
    metal: Option<&Image>,
    rough: Option<&Image>,
) -> Result<Option<Image>, SceneError> {
    let Some(first) = metal.or(rough) else {
        return Ok(None);
    };
    let (w, h) = (first.width as usize, first.height as usize);
    r.take(w * h * 4)?;
    let at = |i: Option<&Image>, x: usize, y: usize| {
        i.map_or(255, |i| {
            let (iw, ih) = (i.width as usize, i.height as usize);
            i.rgba8[(y * ih / h * iw + x * iw / w) * 4]
        })
    };
    let rgba8 = (0..h)
        .flat_map(|y| (0..w).flat_map(move |x| [0, at(rough, x, y), at(metal, x, y), 255]))
        .collect();
    Ok(Some(Image {
        width: first.width,
        height: first.height,
        rgba8,
    }))
}

fn keep(scene: &mut ModelScene, material: &Material, of: &str, image: Image) -> Option<TextureRef> {
    scene.textures.push(Texture {
        name: format!("{} {of}", material.name),
        image: Some(image),
        ..Texture::default()
    });
    Some(TextureRef {
        texture: scene.textures.len() - 1,
        uv_set: 0,
        transform: None,
    })
}

fn open(r: &mut Reader, file: Option<&Path>) -> Option<Image> {
    let file = file?;
    let (w, h) = image::image_dimensions(file).ok()?;
    let size = u64::from(w) * u64::from(h) * 4;
    let held = std::fs::metadata(file).ok()?.len();
    if size.saturating_mul(3).saturating_add(held) > r.budget.bytes_remaining() / 2 {
        return None;
    }
    let bytes = r.read_file(file).ok()?;
    let missing = r.missing.len();
    let image = r.decode(&bytes, &file.to_string_lossy()).ok().flatten();
    r.missing.truncate(missing);
    image
}
