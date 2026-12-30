//! An OpenVDB volume: density and heat, laid out dense for the card.
//!
//! A `.vdb` opens as a model with no faces, so it comes in, relinks, packs and
//! drops like one, and its box is what the layer's transform carries. What it
//! draws goes through the smoke marcher. A numbered file reads its neighbours as
//! the frames after it.

use std::path::{Path as FilePath, PathBuf};

use glam::{DAffine3, DVec3};

mod read;

use read::Grid;

use crate::{Bounds, ModelScene, SceneError};

/// The most cells along any side, past which a volume is read every so many.
const MOST_CELLS: i64 = 256;

const FAR: f64 = 1e9;

const DENSITY: [&str; 2] = ["density", "smoke"];
const HEAT: [&str; 4] = ["flame", "fire", "temperature", "heat"];

/// A volume's density and heat in half floats, two to a cell, for a 3D texture.
#[derive(Debug, Clone, PartialEq)]
pub struct DenseVolume {
    pub cells: [u32; 3],
    /// The cells, a row of `pitch` at a time.
    pub values: Vec<u16>,
    pub pitch: u32,
    /// Where its box is, in model space.
    pub bounds: Bounds,
    pub smoke: Bounds,
}

impl DenseVolume {
    #[must_use]
    pub fn byte_size(&self) -> usize {
        self.values.len() * 2
    }
}

fn fail(path: &FilePath, reason: impl Into<String>) -> SceneError {
    SceneError::Read {
        path: path.to_path_buf(),
        reason: reason.into(),
    }
}

fn read_file(path: &FilePath) -> Result<read::File, SceneError> {
    let bytes = lumit_ingress::files::read(path).map_err(|e| fail(path, e.to_string()))?;
    read::File::open(bytes).map_err(|e| fail(path, e))
}

/// What to multiply heat by across the frames `files`, so flames hold one
/// brightness through a sequence: a flame grid is nought to one already, and any
/// other kind is read against its top in the first, middle and last frames.
#[must_use]
pub fn heat_gain(files: &[PathBuf]) -> f32 {
    let top = |file: &PathBuf| -> Option<f32> {
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let read = read_file(file).ok()?;
            let heat = read.named(&HEAT)?;
            if matches!(heat, "flame" | "fire") {
                return Some(1.0);
            }
            let g = read.grid(heat).ok()?;
            let mut most = 0.0f32;
            g.each(&mut |_, v, _| most = most.max(v));
            Some(most)
        }))
        .ok()
        .flatten()
    };
    let picks = [files.first(), files.get(files.len() / 2), files.last()];
    let most = picks
        .into_iter()
        .flatten()
        .filter_map(top)
        .fold(0.0, f32::max);
    1.0 / most.max(1e-6)
}

/// The file at `path` read dense, its heat multiplied by `gain`. Other people's
/// parser, so a panic in it is a file that won't open.
pub fn read_dense(path: &FilePath, gain: f32) -> Result<DenseVolume, SceneError> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| dense(path, gain)))
        .unwrap_or_else(|_| Err(fail(path, "the file is damaged")))
}

type Box3 = ([i64; 3], [i64; 3]);

fn grown(grid: &Grid, on: DAffine3, (mut lo, mut hi): Box3) -> Box3 {
    each_on(grid, on, &mut |at, _, tile| {
        for k in 0..3 {
            lo[k] = lo[k].min(at[k]);
            hi[k] = hi[k].max(at[k] + tile[k]);
        }
    });
    (lo, hi)
}

fn dense(path: &FilePath, gain: f32) -> Result<DenseVolume, SceneError> {
    let read = read_file(path)?;
    let density = read
        .named(&DENSITY)
        .or_else(|| read.first())
        .ok_or_else(|| fail(path, "the file holds no grids"))?;
    let grid = read.grid(density).map_err(|e| fail(path, e))?;
    let on = grid.place;
    // The box from the cells in use, not from the file's own note of it, which
    // writers leave out or leave stale.
    let heat = read
        .named(&HEAT)
        .filter(|h| *h != density)
        .and_then(|h| read.grid(h).ok());
    let smoke = grown(&grid, on, ([i64::MAX; 3], [i64::MIN; 3]));
    let (lo, hi) = heat.as_ref().map_or(smoke, |h| grown(h, on, smoke));
    if lo[0] > hi[0] {
        // Nothing in it, a frame before the smoke starts: an empty cell.
        return Ok(DenseVolume {
            cells: [1; 3],
            values: vec![0; 2],
            pitch: 1,
            bounds: Bounds::default(),
            smoke: Bounds::default(),
        });
    }
    let longest = (0..3).map(|k| hi[k] - lo[k]).max().unwrap_or(1).max(1);
    let every = (longest + MOST_CELLS - 1) / MOST_CELLS;
    let cells = [0, 1, 2].map(|k| ((hi[k] - lo[k] + every - 1) / every).max(1) as u32);
    // A copy into a 3D texture wants a round number of bytes in a row.
    let pitch = (cells[0] * 4).next_multiple_of(256) / 4;
    let total = pitch as usize * cells[1] as usize * cells[2] as usize * 2;
    let mut values = vec![0u16; total];
    let at = |c: [i64; 3], k: usize| {
        let x = ((c[0] - lo[0]) / every) as usize;
        let y = ((c[1] - lo[1]) / every) as usize;
        let z = ((c[2] - lo[2]) / every) as usize;
        (x + y * pitch as usize + z * pitch as usize * cells[1] as usize) * 2 + k
    };
    let mut lay = |g: &Grid, k: usize, gain: f32| {
        each_on(g, on, &mut |c, v, tile| {
            let bits = half::f16::from_f32(v * gain).to_bits();
            let mut step = |d: [i64; 3]| {
                let i = at([c[0] + d[0], c[1] + d[1], c[2] + d[2]], k);
                if let Some(slot) = values.get_mut(i) {
                    *slot = bits;
                }
            };
            let by = every.max(1) as usize;
            for dz in (0..tile[2]).step_by(by) {
                for dy in (0..tile[1]).step_by(by) {
                    for dx in (0..tile[0]).step_by(by) {
                        step([dx, dy, dz]);
                    }
                }
            }
        });
    };
    lay(&grid, 0, 1.0);
    if let Some(heat) = &heat {
        lay(heat, 1, gain);
    }
    let placed = |(lo, hi): Box3| {
        let corner = |k: usize| {
            let side = |a: usize| if k >> a & 1 == 0 { lo[a] } else { hi[a] };
            on.transform_point3(DVec3::from_array([0, 1, 2].map(|a| side(a) as f64)))
        };
        let (min, max) = (1..8)
            .map(corner)
            .fold((corner(0), corner(0)), |(a, b), c| (a.min(c), b.max(c)));
        Bounds {
            min: min.as_vec3().to_array(),
            max: max.as_vec3().to_array(),
        }
    };
    let read = DenseVolume {
        cells,
        values,
        pitch,
        bounds: placed((lo, hi)),
        smoke: match smoke.0[0] > smoke.1[0] {
            true => Bounds::default(),
            false => placed(smoke),
        },
    };
    let along = |k: usize| on.matrix3.col(k)[k] >= on.matrix3.col(k).length() * 0.999_999;
    if (0..3).all(along) {
        return Ok(read);
    }
    let from = DVec3::from_array(lo.map(|v| v as f64));
    let to_cells = DAffine3::from_scale(DVec3::splat(1.0 / every as f64))
        * DAffine3::from_translation(-from)
        * on.inverse();
    Ok(straightened(&read, to_cells))
}

fn straightened(turned: &DenseVolume, to_cells: DAffine3) -> DenseVolume {
    let (min, max) = (turned.bounds.min, turned.bounds.max);
    let min = DVec3::from_array(min.map(f64::from));
    let size = DVec3::from_array(max.map(f64::from)) - min;
    let from_cells = to_cells.inverse().matrix3;
    let finest = (0..3)
        .map(|k| from_cells.col(k).length())
        .fold(f64::MAX, f64::min);
    let step = finest.max(size.max_element() / MOST_CELLS as f64);
    let cells = (size / step - 1e-3)
        .ceil()
        .max(DVec3::ONE)
        .as_uvec3()
        .to_array();
    let pitch = (cells[0] * 4).next_multiple_of(256) / 4;
    let mut values = vec![0u16; pitch as usize * cells[1] as usize * cells[2] as usize * 2];
    for (i, pair) in values.chunks_exact_mut(2).enumerate() {
        let (x, i) = (i % pitch as usize, i / pitch as usize);
        let (y, z) = (i % cells[1] as usize, i / cells[1] as usize);
        let at = DVec3::new(x as f64, y as f64, z as f64) + 0.5;
        let c = to_cells.transform_point3(min + at * step).floor();
        let room = DVec3::from_array(turned.cells.map(f64::from));
        if x < cells[0] as usize && c.cmpge(DVec3::ZERO).all() && c.cmplt(room).all() {
            let [x, y, z] = c.to_array().map(|v| v as usize);
            let k = (x + (y + z * turned.cells[1] as usize) * turned.pitch as usize) * 2;
            pair.copy_from_slice(&turned.values[k..k + 2]);
        }
    }
    let size = DVec3::from_array(cells.map(f64::from)) * step;
    DenseVolume {
        cells,
        values,
        pitch,
        bounds: Bounds {
            min: turned.bounds.min,
            max: (min + size).as_vec3().to_array(),
        },
        smoke: turned.smoke,
    }
}

fn each_on(grid: &Grid, on: DAffine3, f: &mut dyn FnMut([i64; 3], f32, [i64; 3])) {
    if grid.place == on {
        return grid.each(&mut |at, v, tile| f(at, v, [tile; 3]));
    }
    let to = on.inverse() * grid.place;
    let across = [0, 1, 2].map(|k| to.matrix3.row(k).abs().element_sum());
    grid.each(&mut |at, v, tile| {
        let at = to
            .transform_point3(DVec3::from_array(at.map(|v| v as f64)))
            .round();
        if at.abs().max_element() < FAR {
            let tile = across.map(|a| (tile as f64 * a).round().clamp(1.0, FAR) as i64);
            f(at.to_array().map(|v| v as i64), v, tile);
        }
    });
}

/// A model with no faces whose box is the volume's, for the rest of the app. A
/// numbered volume grows as it goes, so its box is read from its first frame, its
/// middle one and its last: from their smoke, or their flame if none has any.
pub(crate) fn scene(path: &FilePath) -> Result<ModelScene, SceneError> {
    let all = frames(path);
    let first = read_dense(path, 1.0)?;
    let mut boxes = vec![[first.smoke, first.bounds]];
    drop(first);
    for file in [all.get(all.len() / 2), all.last()].into_iter().flatten() {
        if let Ok(v) = read_dense(file, 1.0) {
            boxes.push([v.smoke, v.bounds]);
        }
    }
    let over = |kind: usize| {
        let there = boxes.iter().map(|b| b[kind]);
        there
            .filter(|b| *b != Bounds::default())
            .reduce(|a, b| Bounds {
                min: [0, 1, 2].map(|k| a.min[k].min(b.min[k])),
                max: [0, 1, 2].map(|k| a.max[k].max(b.max[k])),
            })
    };
    Ok(ModelScene {
        bounds: over(0).or_else(|| over(1)).unwrap_or_default(),
        ..ModelScene::default()
    })
}

/// The frames of the volume at `path`: its numbered neighbours in order, from
/// itself on, or only itself.
#[must_use]
pub fn frames(path: &FilePath) -> Vec<PathBuf> {
    let path = &lumit_ingress::names::listed(path);
    let Some(stem) = path.file_stem().map(|s| s.to_string_lossy().into_owned()) else {
        return vec![path.to_path_buf()];
    };
    let digits = stem.chars().rev().take_while(char::is_ascii_digit).count();
    let (Some(dir), true) = (path.parent(), digits > 0) else {
        return vec![path.to_path_buf()];
    };
    let head = &stem[..stem.len() - digits];
    let number = |name: &str| -> Option<u64> {
        let file = FilePath::new(name);
        let ext = file.extension()?.to_string_lossy().to_ascii_lowercase();
        let tail = file.file_stem()?.to_string_lossy();
        let tail = tail.strip_prefix(head)?;
        (ext == "vdb").then(|| tail.parse().ok()).flatten()
    };
    let Ok(listed) = lumit_ingress::files::list(dir) else {
        return vec![path.to_path_buf()];
    };
    let first = stem[stem.len() - digits..].parse::<u64>().unwrap_or(0);
    let mut found: Vec<(u64, String)> = listed
        .into_iter()
        .filter_map(|(name, _)| number(&name).filter(|n| *n >= first).map(|n| (n, name)))
        .collect();
    found.sort();
    if found.is_empty() {
        return vec![path.to_path_buf()];
    }
    found.into_iter().map(|(_, name)| dir.join(name)).collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use crate::fixtures::volume;

    #[test]
    fn a_broken_file_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("broken.vdb");
        std::fs::write(&path, b"this is no volume").unwrap();
        assert!(read_dense(&path, 1.0).is_err());
        assert!(scene(&path).is_err());
    }

    #[test]
    fn a_half_float_file_on_its_side_opens_the_right_way_up() {
        let packed = &include_bytes!("../tests/turned.vdb.gz")[..];
        let mut whole = Vec::new();
        let mut read = flate2::read::GzDecoder::new(packed);
        std::io::Read::read_to_end(&mut read, &mut whole).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("turned.vdb");
        std::fs::write(&path, &whole).unwrap();
        let v = read_dense(&path, 1.0).unwrap();
        assert_eq!(v.cells, [8, 12, 4]);
        assert_eq!(v.bounds.min, [-8.0, 0.0, 0.0]);
        for (i, pair) in v.values.chunks_exact(2).enumerate() {
            let (x, y, z) = (i % 64, i / 64 % 12, i / 64 / 12);
            let there = x < 8 && (x + y + z) % 5 != 0;
            let want = if there {
                (y * 8 + 7 - x) as f32 / 8.0
            } else {
                0.0
            };
            let want = half::f16::from_f32(want).to_bits();
            assert_eq!(pair, [want; 2], "{x} {y} {z}");
        }
        for at in (0..whole.len()).step_by(whole.len() / 400) {
            for v in [0, 255, whole[at] ^ 64] {
                let was = std::mem::replace(&mut whole[at], v);
                std::fs::write(&path, &whole).unwrap();
                let _ = read_dense(&path, 1.0);
                whole[at] = was;
            }
        }
    }

    #[test]
    fn flame_outside_the_smoke_is_kept_where_it_is() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("fire.vdb");
        let smoke = [([8, 8, 8], 0.5), ([11, 11, 11], 0.5)];
        for (across, heat) in [
            (1.0, [([3, 8, 8], 1.0), ([14, 11, 11], 2.0)]),
            (0.5, [([6, 16, 16], 1.0), ([28, 22, 22], 2.0)]),
        ] {
            let grids = [("density", 1.0, &smoke[..]), ("flame", across, &heat[..])];
            std::fs::write(&path, volume(&grids)).unwrap();
            let v = read_dense(&path, 1.0).unwrap();
            assert_eq!(v.cells, [12, 4, 4]);
            assert_eq!(
                (v.bounds.min, v.bounds.max),
                ([3., 8., 8.], [15., 12., 12.])
            );
            assert_eq!((v.smoke.min, v.smoke.max), ([8.; 3], [12.; 3]));
            let at = |c: [usize; 3], k: usize| {
                let row = (c[2] * v.cells[1] as usize + c[1]) * v.pitch as usize;
                half::f16::from_bits(v.values[(row + c[0]) * 2 + k]).to_f32()
            };
            assert_eq!((at([0, 0, 0], 1), at([11, 3, 3], 1)), (1.0, 2.0));
            assert_eq!((at([5, 0, 0], 0), at([8, 3, 3], 0)), (0.5, 0.5));
            let lit = v.values.chunks_exact(2).filter(|c| c[1] != 0).count();
            assert_eq!(lit, 2, "no flame anywhere else");
            assert_eq!(scene(&path).unwrap().bounds, v.smoke, "placed as it was");
        }
    }

    #[test]
    fn a_file_with_no_density_always_shows_the_same_grid() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("odd.vdb");
        let cells = [[([0, 0, 0], 1.0)], [([5, 0, 0], 1.0)], [([9, 0, 0], 1.0)]];
        let grids = ["b", "a", "c"];
        let grids: Vec<_> = grids
            .iter()
            .zip(&cells)
            .map(|(n, c)| (*n, 1.0, &c[..]))
            .collect();
        std::fs::write(&path, volume(&grids)).unwrap();
        for _ in 0..12 {
            assert_eq!(read_dense(&path, 1.0).unwrap().bounds.min[0], 5.0);
        }
    }

    #[test]
    fn numbered_neighbours_are_its_frames() {
        let dir = tempfile::tempdir().unwrap();
        for n in [
            "fire_0009.vdb",
            "fire_0010.vdb",
            "fire_0002.vdb",
            "other_0003.vdb",
        ] {
            std::fs::write(dir.path().join(n), b"").unwrap();
        }
        let got = frames(&dir.path().join("fire_0002.vdb"));
        let names: Vec<_> = got
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, ["fire_0002.vdb", "fire_0009.vdb", "fire_0010.vdb"]);
        let lone = dir.path().join("lone.vdb");
        assert_eq!(frames(&lone), [lone]);
    }
}
