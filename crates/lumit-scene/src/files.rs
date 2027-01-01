use std::io::{Cursor, Read};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use lumit_ingress::{Budget, Limits};

use crate::{Image, SceneError};

/// Roughly what one vertex costs with every attribute filled, so a mesh is
/// charged before it is read rather than after.
pub(crate) const VERTEX_BYTES: usize = 128;

pub(crate) const SENT: &str = "shared-footage";

pub(crate) struct Reader<'a> {
    pub path: &'a Path,
    pub dir: PathBuf,
    pub budget: Budget,
    pub cancel: &'a AtomicBool,
    pub missing: Vec<String>,
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    pub pictures: Vec<PathBuf>,
}

impl<'a> Reader<'a> {
    pub fn new(path: &'a Path, budget: Budget, cancel: &'a AtomicBool) -> Self {
        let dir = path.parent().map(Path::to_path_buf).unwrap_or_default();
        Self {
            path,
            dir,
            budget,
            cancel,
            missing: Vec::new(),
            pictures: Vec::new(),
        }
    }

    pub fn fail(&self, reason: impl ToString) -> SceneError {
        SceneError::Read {
            path: self.path.to_path_buf(),
            reason: reason.to_string(),
        }
    }

    pub fn too_large(&self) -> SceneError {
        SceneError::TooLarge {
            path: self.path.to_path_buf(),
        }
    }

    pub fn check(&self) -> Result<(), SceneError> {
        if self.cancel.load(Ordering::Relaxed) {
            Err(SceneError::Cancelled)
        } else {
            Ok(())
        }
    }

    pub fn miss(&mut self, name: &str) -> Result<(), SceneError> {
        self.take(name.len().saturating_add(24))?;
        self.missing.push(name.to_string());
        Ok(())
    }

    /// Charge `bytes` to the budget, and stop if the user has given up.
    pub fn take(&mut self, bytes: usize) -> Result<(), SceneError> {
        self.check()?;
        self.budget
            .take_bytes(bytes as u64)
            .map_err(|_| self.too_large())
    }

    pub fn step(&mut self, items: usize, work: usize) -> Result<(), SceneError> {
        self.check()?;
        let items = self.budget.take_items(items as u64);
        items
            .and_then(|()| self.budget.take_work(work as u64))
            .map_err(|_| self.too_large())
    }

    pub fn brief(&mut self, bytes: usize) -> Result<(), SceneError> {
        if bytes as u64 > self.budget.bytes_remaining() {
            return Err(self.too_large());
        }
        self.step(0, bytes / 8)
    }

    /// Read a whole file, never more than the budget has left.
    pub fn read_file(&mut self, file: &Path) -> Result<Vec<u8>, SceneError> {
        let bytes = lumit_ingress::read_capped(file, self.budget.bytes_remaining()).map_err(
            |e| match e {
                lumit_ingress::IngressError::Io { .. } => self.fail(e),
                _ => self.too_large(),
            },
        )?;
        self.take(bytes.len())?;
        Ok(bytes)
    }

    /// The bytes a model names by URI or path: inline data, or a file found
    /// by [`find`]. A file that can't be found is noted in `missing`.
    pub fn fetch(&mut self, uri: &str) -> Result<Option<Vec<u8>>, SceneError> {
        if let Some(data) = uri.strip_prefix("data:") {
            let Some((_, encoded)) = data.split_once(";base64,") else {
                return Err(self.fail("an inline file isn't base64"));
            };
            use base64::Engine;
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(encoded)
                .map_err(|e| self.fail(e))?;
            self.take(bytes.len())?;
            return Ok(Some(bytes));
        }
        self.open(&lumit_ingress::unescape(uri), uri)
    }

    pub fn fetch_beside(&mut self, uri: &str) -> Result<Option<Vec<u8>>, SceneError> {
        self.open(relative(&lumit_ingress::unescape(uri)), uri)
    }

    fn open(&mut self, named: &str, uri: &str) -> Result<Option<Vec<u8>>, SceneError> {
        let left = self.budget.bytes_remaining();
        match find(&self.dir, named).map(|file| lumit_ingress::read_capped(&file, left)) {
            Some(Ok(bytes)) => {
                self.take(bytes.len())?;
                Ok(Some(bytes))
            }
            None | Some(Err(lumit_ingress::IngressError::Io { .. })) => {
                self.miss(uri)?;
                Ok(None)
            }
            Some(Err(_)) => Err(self.too_large()),
        }
    }

    /// A picture's bytes decoded to RGBA8, or `None` when they aren't a
    /// picture Lumit reads, which notes it in `missing` as `name`. Only
    /// running out of budget is an error.
    pub fn decode(&mut self, bytes: &[u8], name: &str) -> Result<Option<Image>, SceneError> {
        self.check()?;
        let mut reader = image::ImageReader::new(Cursor::new(bytes));
        if let Ok(named) = image::ImageFormat::from_path(name) {
            reader.set_format(named);
        }
        let Ok(mut reader) = reader.with_guessed_format() else {
            self.miss(name)?;
            return Ok(None);
        };
        let mut limits = image::Limits::default();
        limits.max_alloc = Some(self.budget.bytes_remaining());
        reader.limits(limits);
        let picture = match reader.decode() {
            Ok(picture) => picture.into_rgba8(),
            Err(image::ImageError::Limits(_)) => return Err(self.too_large()),
            Err(_) => {
                self.miss(name)?;
                return Ok(None);
            }
        };
        self.take(picture.len())?;
        Ok(Some(Image {
            width: picture.width(),
            height: picture.height(),
            rgba8: picture.into_raw(),
        }))
    }
}

pub(crate) fn is_picture(file: &Path) -> bool {
    use image::ImageFormat::{Bmp, Ico, Pnm};
    let mut start = Vec::new();
    let read = std::fs::File::open(file).and_then(|f| f.take(16).read_to_end(&mut start));
    if read.is_err() {
        return false;
    }
    match image::guess_format(&start) {
        Ok(Bmp | Ico | Pnm) | Err(_) => start.starts_with(b"\xABKTX ") || draws(file),
        Ok(_) => true,
    }
}

fn draws(file: &Path) -> bool {
    let cancel = AtomicBool::new(false);
    let mut r = Reader::new(file, Budget::new(Limits::MODEL), &cancel);
    let picture = r
        .read_file(file)
        .and_then(|bytes| r.decode(&bytes, &file.to_string_lossy()));
    picture.is_ok_and(|picture| picture.is_some())
}

pub(crate) fn relative(named: &str) -> &str {
    if named.contains(':') || named.starts_with(['/', '\\']) {
        named.rsplit(['/', '\\']).next().unwrap_or(named)
    } else {
        named
    }
}

fn near(dir: &str, path: &str) -> bool {
    place(path).is_none_or(|at| place(dir) == Some(at))
}

fn place(path: &str) -> Option<[String; 2]> {
    let path = path.replace('/', r"\");
    let (device, rest) = match path.strip_prefix(r"\??\") {
        Some(rest) => (true, rest),
        None => {
            let rest = path.strip_prefix(r"\\")?;
            let inner = rest.strip_prefix(['?', '.']);
            let inner = inner.filter(|r| r.starts_with('\\'));
            (inner.is_some(), inner.unwrap_or(rest))
        }
    };
    let mut parts = Vec::new();
    for part in rest.split('\\') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            part => parts.push(part.to_lowercase()),
        }
    }
    let mut parts = parts.into_iter().peekable();
    if device && parts.next_if(|first| first == "unc").is_none() {
        return Some([String::new(), parts.next().unwrap_or_default()]);
    }
    Some([(); 2].map(|()| parts.next().unwrap_or_default()))
}

pub(crate) fn allowed(path: &Path) -> bool {
    crate::ACCESS.get().is_none_or(|(permits, _)| permits(path))
}

/// Where a file a model names really is. Models often carry paths from the
/// machine they were made on, so after the path itself this looks for the
/// file's name beside the model, in the folders beside it, and in the folders
/// beside the model's own folder.
pub(crate) fn find(dir: &Path, named: &str) -> Option<PathBuf> {
    let as_named = Path::new(named);
    if !allowed(dir) {
        return None;
    }
    let direct = if as_named.is_absolute() {
        as_named.to_path_buf()
    } else {
        dir.join(as_named)
    };
    let inside = as_named
        .components()
        .all(|part| matches!(part, Component::Normal(_) | Component::CurDir));
    let sent = dir.iter().any(|part| part == SENT);
    let model = dir.to_string_lossy();
    let follow = near(&model, named)
        && near(&model, &direct.to_string_lossy())
        && allowed(as_named)
        && allowed(&direct);
    if follow && (inside || !sent) && direct.is_file() {
        return Some(direct);
    }
    // Split on both slashes: a path written on Windows still reads elsewhere.
    let name = named.rsplit(['/', '\\']).next().filter(|n| !n.is_empty())?;
    let beside = dir.join(name);
    if beside.is_file() {
        return Some(beside);
    }
    let folders = |d: &Path| -> Vec<PathBuf> {
        std::fs::read_dir(d)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_dir())
            .collect()
    };
    let mut places = folders(dir);
    if let Some(up) = dir.parent() {
        places.extend(folders(up));
    }
    places.sort();
    places
        .into_iter()
        .map(|d| d.join(name))
        .find(|p| p.is_file())
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn obj_libraries(obj: &[u8]) -> Vec<String> {
    String::from_utf8_lossy(obj)
        .lines()
        .filter_map(|l| l.trim_start().strip_prefix("mtllib"))
        .map(|rest| rest.trim().to_string())
        .filter(|name| !name.is_empty())
        .collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn a_shared_model_reads_the_files_beside_it() {
        let root = tempfile::tempdir().unwrap();
        let picture = root.path().join("theirs").join("wood.png");
        let own = root.path().join("models").join("chair");
        let sent = root.path().join(SENT).join("0a").join("original");
        for folder in [picture.parent().unwrap(), &own, &sent.join("textures")] {
            std::fs::create_dir_all(folder).unwrap();
        }
        std::fs::write(&picture, b"wood").unwrap();
        let whole = picture.to_str().unwrap();
        let up = "../../theirs/wood.png";
        assert_eq!(find(&own, whole), Some(picture.clone()));
        assert!(find(&own, up).unwrap().is_file());
        for named in [whole, up, "../../../theirs/wood.png"] {
            assert_eq!(find(&sent, named), None, "{named}");
        }
        for named in [format!("/{whole}"), format!("\\/{whole}")] {
            assert_eq!(find(&own, &named), None, "{named}");
        }
        let address = "file://other/share/wood.png";
        assert_eq!(find(&own, address), None);
        assert_eq!(relative(address), "wood.png");
        let beside = sent.join("textures").join("wood.png");
        std::fs::write(&beside, b"wood").unwrap();
        for named in ["textures/wood.png", whole] {
            let found = find(&sent, named).unwrap();
            assert!(found.starts_with(&sent) && found.is_file(), "{named}");
        }
    }

    #[test]
    fn a_name_is_followed_where_the_model_is() {
        let model = r"C:\models\chair";
        let shared = r"\\Nas\Work\chair";
        for (dir, named, kept) in [
            (model, r"C:\pictures\wood.png", true),
            (model, "/pictures/wood.png", true),
            (model, "textures/wood.png", true),
            (model, r"\\other\share\wood.png", false),
            (model, "//other/share/wood.png", false),
            (model, r"\/other/share/wood.png", false),
            (model, r"/\other\share\wood.png", false),
            (model, r"\\\other\share\wood.png", false),
            (model, r"\\?\UNC\other\share\wood.png", false),
            (model, r"\\.\UNC\other\share\wood.png", false),
            (model, r"\??\UNC\other\share\wood.png", false),
            (model, r"\\?\GLOBALROOT\Device\Mup\h\s\wood.png", false),
            (shared, r"\\nas\WORK\pictures\wood.png", true),
            (shared, "//NAS/work/wood.png", true),
            (shared, r"\\?\unc\nas\work\wood.png", true),
            (r"\\?\UNC\nas\work\chair", r"\\Nas\Work\wood.png", true),
            (shared, r"\\nas\plans\wood.png", false),
            (shared, r"\\nas\work\..\plans\wood.png", false),
            (shared, r"\\nas.other\work\wood.png", false),
        ] {
            assert_eq!(near(dir, named), kept, "{named} from {dir}");
        }
        for (dir, named, kept) in [
            (model, r"..\..\..\wood.png", true),
            (shared, r"..\pictures\wood.png", true),
            (r"\\.\C:\models", r"..\pictures\wood.png", true),
            (r"\\.\C:\models", r"..\..\UNC\other\share\w.png", false),
            (r"//?/C:/models", "../../UNC/other/share/w.png", false),
            (r"\\.\UNC\nas\work", r"..\..\other\share\w.png", false),
            (r"\\.\UNC", r"other\share\w.png", false),
        ] {
            let joined = format!(r"{dir}\{named}");
            assert_eq!(near(dir, &joined), kept, "{joined}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn every_kind_of_model_looks_there_too() {
        let root = tempfile::tempdir().unwrap();
        let [theirs, own] = ["theirs", "models/chair"].map(|d| root.path().join(d));
        for folder in [&theirs, &own] {
            std::fs::create_dir_all(folder).unwrap();
        }
        std::fs::write(theirs.join("wood.png"), b"\x89PNG\r\n\x1a\n").unwrap();
        std::fs::write(theirs.join("wood.mtl"), b"newmtl wood\n").unwrap();
        std::fs::write(theirs.join("wood.usda"), b"#usda 1.0\n").unwrap();
        let found = |ext: &str, text: &str, slash: &str| {
            let model = own.join(format!("chair.{ext}"));
            let at = format!("{slash}{}", theirs.to_str().unwrap());
            std::fs::write(&model, text.replace("THEIRS", &at)).unwrap();
            crate::dependants(&model).len()
        };
        let gltf = r#"{"asset":{"version":"2.0"},"images":[{"uri":"THEIRS/wood.png"}]}"#;
        let obj = "mtllib THEIRS/wood.mtl\nv 0 0 0\n";
        let dae = r#"<COLLADA version="1.4.1"><library_images><image id="i">
            <init_from>THEIRS/wood.png</init_from></image></library_images></COLLADA>"#;
        let usd = "#usda 1.0\n(\n    subLayers = [@THEIRS/wood.usda@]\n)\n";
        for (ext, text) in [("gltf", gltf), ("obj", obj)] {
            assert_eq!(found(ext, text, ""), 1, "{ext}");
        }
        for (ext, text) in [("gltf", gltf), ("obj", obj), ("dae", dae), ("usda", usd)] {
            assert_eq!(found(ext, text, "/"), 0, "{ext}");
        }
    }
}
