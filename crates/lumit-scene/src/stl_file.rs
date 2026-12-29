use glam::Vec3;

use crate::faces::{one_mesh, stand};
use crate::files::Reader;
use crate::{ModelScene, Primitive, SceneError};

const HEADER: usize = 84;
const TRIANGLE: usize = 50;

pub(crate) fn read(r: &mut Reader) -> Result<ModelScene, SceneError> {
    let bytes = r.read_file(r.path)?;
    let count = bytes
        .get(80..HEADER)
        .and_then(|n| n.try_into().ok())
        .map_or(0, u32::from_le_bytes) as usize;
    let end = count.saturating_mul(TRIANGLE).saturating_add(HEADER);
    let mut p = Primitive::default();
    if count > 0 && end <= bytes.len() {
        r.take(count.saturating_mul(84))?;
        for t in bytes[HEADER..end].chunks_exact(TRIANGLE) {
            let number = |k: usize| f32::from_le_bytes(std::array::from_fn(|b| t[12 + k * 4 + b]));
            let corner = |k: usize| std::array::from_fn(|a| number(k * 3 + a));
            triangle(&mut p, [corner(0), corner(1), corner(2)]);
        }
    } else {
        r.take(bytes.len().saturating_mul(2))?;
        let text = String::from_utf8_lossy(&bytes);
        let mut words = text.split_ascii_whitespace();
        let mut held = Vec::new();
        while let Some(word) = words.next() {
            if word.eq_ignore_ascii_case("vertex") {
                let mut ahead = words.clone().map(str::parse::<f32>);
                if let (Some(Ok(x)), Some(Ok(y)), Some(Ok(z))) =
                    (ahead.next(), ahead.next(), ahead.next())
                {
                    held.push([x, y, z]);
                }
            } else if word.eq_ignore_ascii_case("facet") {
                held.clear();
            }
            if let [a, b, c] = held[..] {
                triangle(&mut p, [a, b, c]);
                held.clear();
            }
        }
    }
    if p.indices.is_empty() {
        return Err(r.fail("it has no faces"));
    }
    Ok(one_mesh(r, p))
}

fn triangle(p: &mut Primitive, corners: [[f32; 3]; 3]) {
    let [a, b, c] = corners.map(|c| Vec3::from(stand(c)));
    let up = (b - a).cross(c - a);
    if a == b || b == c || a == c || !(a + b + c).is_finite() {
        return;
    }
    let first = p.positions.len() as u32;
    let up = up.normalize_or(Vec3::Y).to_array();
    p.positions.extend([a, b, c].map(|v| v.to_array()));
    p.normals.extend([up; 3]);
    p.indices.extend([first, first + 1, first + 2]);
}
