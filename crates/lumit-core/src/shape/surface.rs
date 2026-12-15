use super::modifier::ShapeEntry;
use crate::mask::BezierPath;
use crate::paint::{PaintStroke, StrokeBuffer};

pub enum Image {
    Pixels(Vec<u8>),
    Spans(Spans),
}

pub struct Spans {
    width: u32,
    height: u32,
    runs: Vec<[u32; 4]>,
}

impl Spans {
    pub fn runs(&self) -> &[[u32; 4]] {
        &self.runs
    }

    pub fn expand(&self) -> Vec<u8> {
        let mut bytes = vec![0; self.width as usize * self.height as usize * 4];
        for &[ends, y, _, rgba] in &self.runs {
            let start = y as usize * self.width as usize;
            let x = (ends & 65535) as usize;
            let end = (ends >> 16) as usize;
            for pixel in bytes[(start + x) * 4..(start + end) * 4].chunks_exact_mut(4) {
                pixel.copy_from_slice(&rgba.to_le_bytes());
            }
        }
        bytes
    }
}

pub fn rasterise(
    contents: &[ShapeEntry],
    (w, h): (u32, u32),
    bounds: (f64, f64, f64, f64),
    t: f64,
    blend: (bool, u32),
) -> Image {
    if w.max(h) > u32::from(u16::MAX) || u64::from(w) * u64::from(h) < 512 * 1024 {
        return Image::Pixels(super::rasterise_contents_in(
            contents, w, h, bounds, t, blend,
        ));
    }
    let mut surface = Surface {
        rows: Some((0..h).map(|_| Row::default()).collect()),
        bytes: Vec::new(),
    };
    super::draw_contents(contents, (w, h), bounds, t, blend, &mut surface);
    if let Some(rows) = &surface.rows {
        if let Some(runs) = encode(rows, w, h) {
            return Image::Spans(Spans {
                width: w,
                height: h,
                runs,
            });
        }
    }
    Image::Pixels(surface.into_bytes(w, h))
}

const BLOCK: usize = 64;
type Pixel = [u8; 4];
enum Block {
    Flat(Pixel),
    Painted(Box<[Pixel; BLOCK]>),
}

impl Block {
    fn pixels(&mut self) -> &mut [Pixel; BLOCK] {
        match self {
            Self::Painted(b) => b,
            Self::Flat(colour) => {
                *self = Self::Painted(Box::new([*colour; BLOCK]));
                self.pixels()
            }
        }
    }
}

#[derive(Default)]
struct Row(Vec<Block>);

impl Row {
    fn block(&mut self, x: usize) -> &mut Block {
        let i = x / BLOCK;
        if i >= self.0.len() {
            self.0.resize_with(i + 1, || Block::Flat([0; 4]));
        }
        &mut self.0[i]
    }

    fn fill(
        &mut self,
        mut x: usize,
        y: usize,
        mut cells: &[f32],
        opaque: Option<Pixel>,
        pixel: &impl Fn(&mut [u8], usize, usize, u8),
    ) {
        while !cells.is_empty() {
            let i = x % BLOCK;
            let (values, rest) = cells.split_at((BLOCK - i).min(cells.len()));
            if let Some(solid) = opaque.filter(|_| values == [1.0; BLOCK]) {
                *self.block(x) = Block::Flat(solid);
            } else if values != [0.0; BLOCK] {
                let block = self.block(x).pixels();
                for ((px, &v), j) in block[i..].iter_mut().zip(values).zip(x..) {
                    let c = crate::mask::scan::coverage(v);
                    if c != 0 {
                        pixel(px, j, y, c);
                    }
                }
            }
            x += values.len();
            cells = rest;
        }
    }

    fn runs(&self, mut emit: impl FnMut(usize, usize, Pixel)) {
        for (i, block) in self.0.iter().enumerate() {
            let start = i * BLOCK;
            match block {
                Block::Flat(c) => {
                    if *c != [0; 4] {
                        emit(start, start + BLOCK, *c);
                    }
                }
                Block::Painted(pixels) => {
                    let mut x = 0;
                    while x < BLOCK {
                        let colour = pixels[x];
                        let first = x;
                        x += 1;
                        while x < BLOCK && pixels[x] == colour {
                            x += 1;
                        }
                        if colour != [0; 4] {
                            emit(start + first, start + x, colour);
                        }
                    }
                }
            }
        }
    }
}

fn encode(rows: &[Row], w: u32, h: u32) -> Option<Vec<[u32; 4]>> {
    let mut runs: Vec<[u32; 4]> = Vec::new();
    let limit = (w as usize * h as usize / 16).min(131072);
    for (y, row) in rows.iter().enumerate() {
        row.runs(|first, end, colour| {
            let rgba = u32::from_le_bytes(colour);
            if let Some(last) = runs.last_mut() {
                if last[1] == y as u32 && last[3] == rgba && last[0] >> 16 == first as u32 {
                    last[0] = (last[0] & 65535) | (end as u32) << 16;
                    return;
                }
            }
            runs.push([
                first as u32 | (end as u32) << 16,
                y as u32,
                w | h << 16,
                rgba,
            ]);
        });
        if runs.len() > limit {
            return None;
        }
    }
    runs.shrink_to_fit();
    Some(runs)
}

#[derive(Default)]
pub(super) struct Surface {
    rows: Option<Vec<Row>>,
    bytes: Vec<u8>,
}

impl Surface {
    pub(super) fn dense(w: u32, h: u32) -> Self {
        Self {
            rows: None,
            bytes: vec![0; w as usize * h as usize * 4],
        }
    }

    pub(super) fn bytes(&mut self, w: u32, h: u32) -> &mut [u8] {
        if let Some(rows) = self.rows.take() {
            self.bytes.resize(w as usize * h as usize * 4, 0);
            for (row, dst) in rows.iter().zip(self.bytes.chunks_exact_mut(w as usize * 4)) {
                row.runs(|start, end, colour| {
                    for px in dst[start * 4..end * 4].chunks_exact_mut(4) {
                        px.copy_from_slice(&colour);
                    }
                });
            }
        }
        &mut self.bytes
    }

    pub(super) fn into_bytes(mut self, w: u32, h: u32) -> Vec<u8> {
        self.bytes(w, h);
        self.bytes
    }

    pub(super) fn fill(
        &mut self,
        paths: &[BezierPath],
        size: (u32, u32),
        scale: (f64, f64),
        gradient: bool,
        opaque: Option<Pixel>,
        pixel: impl Fn(&mut [u8], usize, usize, u8) + Sync,
    ) {
        if gradient
            && self.rows.is_some()
            && super::box_of(paths.iter().flat_map(super::control_points)).is_some_and(
                |(x, y, x1, y1)| (x1 - x) * scale.0 * (y1 - y) * scale.1 >= 512.0 * 1024.0,
            )
        {
            self.bytes(size.0, size.1);
        }
        match &mut self.rows {
            None => crate::mask::scan::paint::<4>(paths, size, scale, true, &mut self.bytes, pixel),
            Some(rows) => {
                crate::mask::scan::rows(paths, size, scale, true, (rows, 1), |r, x, y, c| {
                    r[0].fill(x, y, c, opaque, &pixel);
                    c.fill(0.0);
                })
            }
        }
    }

    pub(super) fn stroke(
        &mut self,
        buffer: &mut StrokeBuffer,
        (w, h): (u32, u32),
        natural: (f64, f64),
        brushes: &[PaintStroke],
    ) {
        let Some(rows) = &mut self.rows else {
            return buffer.paint(&mut self.bytes, (w, h), natural, brushes, 0.0);
        };
        let sx = f64::from(w) / natural.0.max(1.0);
        let sy = f64::from(h) / natural.1.max(1.0);
        for brush in brushes {
            let Some((coverage, (x0, y0, x1, y1))) = buffer.coverage(brush, (w, h), (sx, sy))
            else {
                continue;
            };
            let [r, g, b, a] = crate::pixels::solid_rgba(brush.colour);
            let opacity = (brush.opacity.clamp(0.0, 100.0) / 100.0) as f32;
            for y in y0..=y1 {
                let start = y as usize * w as usize;
                let line = &coverage[start + x0 as usize..=start + x1 as usize];
                let row = &mut rows[y as usize];
                for (i, chunk) in line.chunks(BLOCK).enumerate() {
                    if chunk == [0; BLOCK] {
                        continue;
                    }
                    for (j, &cov) in chunk.iter().enumerate() {
                        if cov != 0 {
                            let alpha = f32::from(cov) / 255.0 * opacity * (f32::from(a) / 255.0);
                            let x = x0 as usize + i * BLOCK + j;
                            crate::pixels::over(
                                &mut row.block(x).pixels()[x % BLOCK],
                                [r, g, b],
                                alpha,
                            );
                        }
                    }
                }
            }
        }
    }
}
