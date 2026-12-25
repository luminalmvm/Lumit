use super::modifier::ShapeEntry;
use crate::mask::scan::Scratch;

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
            contents, w, h, bounds, t, blend, false,
        ));
    }
    let mut rows: Vec<_> = (0..h).map(|_| Row::default()).collect();
    let mut scratch = Scratch::new(w);
    super::draw::batches(contents, (w, h), bounds, t, blend, |jobs| {
        for job in jobs {
            job.sparse(&mut rows, &mut scratch);
        }
    });
    if let Some(runs) = encode(&rows, w, h) {
        return Image::Spans(Spans {
            width: w,
            height: h,
            runs,
        });
    }
    let mut pixels = vec![0; w as usize * h as usize * 4];
    for (row, dst) in rows.iter().zip(pixels.chunks_exact_mut(w as usize * 4)) {
        row.runs(|first, end, colour| {
            for px in dst[first * 4..end * 4].chunks_exact_mut(4) {
                px.copy_from_slice(&colour);
            }
        });
    }
    Image::Pixels(pixels)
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
pub(super) struct Row(Vec<Block>);

impl Row {
    fn block(&mut self, x: usize) -> &mut Block {
        let i = x / BLOCK;
        if i >= self.0.len() {
            self.0.resize_with(i + 1, || Block::Flat([0; 4]));
        }
        &mut self.0[i]
    }

    pub(super) fn fill(
        &mut self,
        mut x: usize,
        y: usize,
        mut cells: &[u8],
        opaque: Option<Pixel>,
        pixel: &impl Fn(&mut [u8], usize, usize, u8),
    ) {
        while !cells.is_empty() {
            let i = x % BLOCK;
            let (values, rest) = cells.split_at((BLOCK - i).min(cells.len()));
            if let Some(solid) = opaque.filter(|_| values == [255; BLOCK]) {
                *self.block(x) = Block::Flat(solid);
            } else if values != [0; BLOCK] {
                let block = self.block(x).pixels();
                for ((px, &v), j) in block[i..].iter_mut().zip(values).zip(x..) {
                    let c = v;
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
