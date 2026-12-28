use glam::Vec3;

use crate::faces::{linear, one_mesh, stand, Faces};
use crate::files::{Reader, VERTEX_BYTES};
use crate::{ModelScene, SceneError};

const LONGEST_HEADER: usize = 1 << 20;

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    I8,
    U8,
    I16,
    U16,
    I32,
    U32,
    F32,
    F64,
}

impl Kind {
    fn named(name: &str) -> Option<Self> {
        Some(match name {
            "char" | "int8" => Self::I8,
            "uchar" | "uint8" => Self::U8,
            "short" | "int16" => Self::I16,
            "ushort" | "uint16" => Self::U16,
            "int" | "int32" => Self::I32,
            "uint" | "uint32" => Self::U32,
            "float" | "float32" => Self::F32,
            "double" | "float64" => Self::F64,
            _ => return None,
        })
    }

    fn size(self) -> usize {
        match self {
            Self::I8 | Self::U8 => 1,
            Self::I16 | Self::U16 => 2,
            Self::I32 | Self::U32 | Self::F32 => 4,
            Self::F64 => 8,
        }
    }
}

struct Property {
    name: String,
    count: Option<Kind>,
    kind: Kind,
}

struct Element {
    name: String,
    count: usize,
    properties: Vec<Property>,
}

#[derive(Clone, Copy, PartialEq)]
enum Form {
    Text,
    Little,
    Big,
}

struct Numbers<'a> {
    left: &'a [u8],
    form: Form,
}

impl Numbers<'_> {
    fn next(&mut self, kind: Kind) -> Option<f64> {
        if self.form == Form::Text {
            let word = self.left.trim_ascii_start();
            let end = word.iter().position(u8::is_ascii_whitespace);
            let (word, rest) = word.split_at(end.unwrap_or(word.len()));
            self.left = rest;
            return std::str::from_utf8(word).ok()?.parse().ok();
        }
        let (bytes, rest) = self.left.split_at_checked(kind.size())?;
        self.left = rest;
        let mut raw = [0; 8];
        raw[..bytes.len()].copy_from_slice(bytes);
        if self.form == Form::Big {
            raw[..bytes.len()].reverse();
        }
        let [a, b, c, d, ..] = raw;
        Some(match kind {
            Kind::I8 => f64::from(a as i8),
            Kind::U8 => f64::from(a),
            Kind::I16 => f64::from(i16::from_le_bytes([a, b])),
            Kind::U16 => f64::from(u16::from_le_bytes([a, b])),
            Kind::I32 => f64::from(i32::from_le_bytes([a, b, c, d])),
            Kind::U32 => f64::from(u32::from_le_bytes([a, b, c, d])),
            Kind::F32 => f64::from(f32::from_le_bytes([a, b, c, d])),
            Kind::F64 => f64::from_le_bytes(raw),
        })
    }
}

fn header(bytes: &[u8]) -> Option<(Vec<Element>, Numbers<'_>)> {
    let start = &bytes[..bytes.len().min(LONGEST_HEADER)];
    let end = start.windows(10).position(|w| w == b"end_header")?;
    let line_end = start[end..].iter().position(|&b| b == b'\n')?;
    let text = String::from_utf8_lossy(&start[..end]);
    let mut lines = text.lines();
    if lines.next()?.trim() != "ply" {
        return None;
    }
    let mut elements: Vec<Element> = Vec::new();
    let mut form = None;
    for line in lines {
        let words: Vec<&str> = line.split_ascii_whitespace().collect();
        match words[..] {
            ["format", name, ..] => {
                form = Some(match name {
                    "ascii" => Form::Text,
                    "binary_little_endian" => Form::Little,
                    "binary_big_endian" => Form::Big,
                    _ => return None,
                });
            }
            ["element", name, count] => elements.push(Element {
                name: name.into(),
                count: count.parse().ok()?,
                properties: Vec::new(),
            }),
            ["property", "list", count, kind, name] => {
                elements.last_mut()?.properties.push(Property {
                    name: name.into(),
                    count: Some(Kind::named(count)?),
                    kind: Kind::named(kind)?,
                });
            }
            ["property", kind, name] => elements.last_mut()?.properties.push(Property {
                name: name.into(),
                count: None,
                kind: Kind::named(kind)?,
            }),
            _ => {}
        }
    }
    let left = &bytes[end + line_end + 1..];
    Some((elements, Numbers { left, form: form? }))
}

#[derive(Default)]
struct Mesh {
    points: Vec<[f32; 3]>,
    normals: Vec<[f32; 3]>,
    uvs: Vec<[f32; 2]>,
    colours: Vec<[f32; 4]>,
    sizes: Vec<u32>,
    corners: Vec<u32>,
}

pub(crate) fn read(r: &mut Reader) -> Result<ModelScene, SceneError> {
    let bytes = r.read_file(r.path)?;
    let (elements, mut numbers) = header(&bytes).ok_or_else(|| r.fail("its header is damaged"))?;
    let mut mesh = Mesh::default();
    for element in &elements {
        let least: usize = match numbers.form {
            Form::Text => element.properties.len(),
            _ => element
                .properties
                .iter()
                .map(|p| p.count.unwrap_or(p.kind).size())
                .sum(),
        };
        if least == 0 {
            continue;
        }
        if element.count.saturating_mul(least) > numbers.left.len() {
            return Err(r.fail("it is shorter than it says"));
        }
        let read = match element.name.as_str() {
            "vertex" => vertices(r, element, &mut numbers, &mut mesh)?,
            _ => lists(r, element, &mut numbers, &mut mesh)?,
        };
        if read.is_none() {
            return Err(r.fail("it is shorter than it says"));
        }
    }
    let Mesh {
        points,
        normals,
        uvs,
        colours,
        sizes,
        corners,
    } = mesh;
    let mut faces = Faces::new(r, &points, sizes, corners)?;
    r.take(faces.corners.len().saturating_mul(VERTEX_BYTES))?;
    let each = |k: &u32| *k as usize;
    faces.uv0 = faces
        .corners
        .iter()
        .filter_map(|k| uvs.get(each(k)).copied())
        .collect();
    faces.colours = faces
        .corners
        .iter()
        .filter_map(|k| colours.get(each(k)).copied())
        .collect();
    faces.normals = if normals.is_empty() {
        faces.shade(&points, false)
    } else {
        faces
            .corners
            .iter()
            .filter_map(|k| normals.get(each(k)).copied())
            .collect()
    };
    let (primitive, _) = faces.primitive(r, 0..faces.count(), None)?;
    if primitive.indices.is_empty() {
        return Err(r.fail("it has no faces"));
    }
    Ok(one_mesh(r, primitive))
}

fn vertices(
    r: &mut Reader,
    element: &Element,
    numbers: &mut Numbers,
    mesh: &mut Mesh,
) -> Result<Option<()>, SceneError> {
    let slot = |property: &Property| {
        let slot = match property.name.as_str() {
            "x" => 0,
            "y" => 1,
            "z" => 2,
            "nx" => 3,
            "ny" => 4,
            "nz" => 5,
            "s" | "u" | "texture_u" => 6,
            "t" | "v" | "texture_v" => 7,
            "red" | "r" | "diffuse_red" => 8,
            "green" | "g" | "diffuse_green" => 9,
            "blue" | "b" | "diffuse_blue" => 10,
            "alpha" | "a" => 11,
            _ => return None,
        };
        let whole = match property.kind {
            _ if slot < 8 => 1.0,
            Kind::U8 => 255.0,
            Kind::U16 => 65535.0,
            _ => 1.0,
        };
        Some((slot, whole)).filter(|_| property.count.is_none())
    };
    let slots: Vec<_> = element.properties.iter().map(slot).collect();
    let has = |k: usize| slots.iter().flatten().any(|s| s.0 == k);
    let (normal, uv, colour) = (has(3), has(6), has(8));
    r.take(element.count.saturating_mul(48))?;
    for k in 0..element.count {
        if k % 4096 == 0 {
            r.check()?;
        }
        let mut row = [0.0f32; 12];
        row[11] = 1.0;
        for (property, slot) in element.properties.iter().zip(&slots) {
            if let Some(count) = property.count {
                if skip(numbers, count, property.kind).is_none() {
                    return Ok(None);
                }
                continue;
            }
            let Some(value) = numbers.next(property.kind) else {
                return Ok(None);
            };
            if let Some((slot, whole)) = *slot {
                row[slot] = (value / whole) as f32;
            }
        }
        let [x, y, z, nx, ny, nz, u, v, red, green, blue, alpha] = row;
        let point = Vec3::new(x, y, z);
        let point = if point.is_finite() { point } else { Vec3::ZERO };
        mesh.points.push(stand(point.to_array()));
        if normal {
            let up = Vec3::new(nx, ny, nz).normalize_or(Vec3::Z);
            mesh.normals.push(stand(up.to_array()));
        }
        if uv {
            mesh.uvs.push([u, 1.0 - v]);
        }
        if colour {
            let [red, green, blue] = [red, green, blue].map(linear);
            mesh.colours.push([red, green, blue, alpha]);
        }
    }
    Ok(Some(()))
}

fn lists(
    r: &mut Reader,
    element: &Element,
    numbers: &mut Numbers,
    mesh: &mut Mesh,
) -> Result<Option<()>, SceneError> {
    for k in 0..element.count {
        if k % 4096 == 0 {
            r.check()?;
        }
        for property in &element.properties {
            let Some(count) = property.count else {
                if numbers.next(property.kind).is_none() {
                    return Ok(None);
                }
                continue;
            };
            let corners = matches!(property.name.as_str(), "vertex_indices" | "vertex_index");
            let strips = element.name == "tristrips";
            if !corners || !(strips || element.name == "face") {
                if skip(numbers, count, property.kind).is_none() {
                    return Ok(None);
                }
                continue;
            }
            let Some(size) = length(numbers, count, property.kind) else {
                return Ok(None);
            };
            r.take(size.saturating_mul(4))?;
            let mut run = Vec::with_capacity(size);
            for _ in 0..size {
                let Some(at) = numbers.next(property.kind) else {
                    return Ok(None);
                };
                run.push(if at < 0.0 { u32::MAX } else { at as u32 });
            }
            if strips {
                for strip in run.split(|&at| at == u32::MAX) {
                    for (k, t) in strip.windows(3).enumerate() {
                        let turned = if k % 2 == 0 {
                            [t[0], t[1], t[2]]
                        } else {
                            [t[1], t[0], t[2]]
                        };
                        mesh.corners.extend(turned);
                        mesh.sizes.push(3);
                    }
                }
            } else {
                mesh.sizes.push(run.len() as u32);
                mesh.corners.append(&mut run);
            }
        }
    }
    Ok(Some(()))
}

fn length(numbers: &mut Numbers, count: Kind, kind: Kind) -> Option<usize> {
    let size = numbers.next(count)?;
    let least = if numbers.form == Form::Text {
        1
    } else {
        kind.size()
    };
    let room = numbers.left.len() / least;
    (size >= 0.0 && size <= room as f64).then_some(size as usize)
}

fn skip(numbers: &mut Numbers, count: Kind, kind: Kind) -> Option<()> {
    for _ in 0..length(numbers, count, kind)? {
        numbers.next(kind)?;
    }
    Some(())
}
