use std::sync::Arc;

use lumit_cache::ByteSized;
use lumit_core::fx::effects::film_strip::film::{Shape, SUPER_8};
use lumit_core::fx::effects::film_strip::reel::Reel;
use lumit_core::fx::effects::film_strip::FilmStrip;
use lumit_core::model::LinearColour;
use lumit_core::text::{ParagraphStyle, TextStyle};
use lumit_gpu::fx::film_strip::Lettering;

use crate::extrude::{kept, name_of, Kept, Shelf};

const BYTES: usize = 32 << 20;
const LONGEST: f32 = 4096.0;
const NUMBERS: i32 = 48;
const BASELINE: f32 = 0.267;
const MIDDLE: f32 = 0.54;

static SHEETS: Shelf<Lettering> = std::sync::Mutex::new(None);
static WORDS: Shelf<Word> = std::sync::Mutex::new(None);

impl ByteSized for Kept<Lettering> {
    fn byte_size(&self) -> usize {
        self.0.cover.len() + 64
    }
}

#[derive(Default)]
struct Word {
    width: usize,
    cover: Vec<u8>,
    baseline: f32,
    left: f32,
    right: f32,
}

impl ByteSized for Kept<Word> {
    fn byte_size(&self) -> usize {
        self.0.cover.len() + 64
    }
}

fn word(text: &str, size: f32) -> Arc<Word> {
    let size = (size * 8.0).round().max(8.0) / 8.0;
    let mut h = blake3::Hasher::new();
    h.update(b"film-strip-word/1/");
    h.update(&lumit_text::fonts::epoch().to_le_bytes());
    h.update(&size.to_le_bytes());
    h.update(text.as_bytes());
    kept(&WORDS, BYTES, name_of(&h), || {
        let mut runs = lumit_text::covering::runs(lumit_text::fonts::INTERFACE, text).into_iter();
        let set = |(family, at): (String, std::ops::Range<usize>)| {
            in_one_font(text.get(at).unwrap_or_default(), size, family)
        };
        let first = runs.next().map_or_else(Word::default, set);
        runs.map(set).fold(first, Word::then)
    })
}

fn in_one_font(text: &str, size: f32, family: String) -> Word {
    let style = TextStyle {
        family,
        ..TextStyle::default()
    };
    let block = lumit_text::TextBlock {
        text,
        size,
        fill: LinearColour([1.0; 4]),
        style: &style,
        paragraph: &ParagraphStyle::default(),
        boxed: false,
    };
    let drawn = lumit_text::rasterise(&block, &[]);
    let laid = lumit_text::layout(&block, false);
    let line = laid.lines.first();
    let ends = line.map(|line| {
        let low = line.carets.iter().copied().fold(f32::MAX, f32::min);
        (low, line.carets.iter().copied().fold(low, f32::max))
    });
    let (left, right) = ends
        .filter(|(low, high)| high > low)
        .unwrap_or((laid.left, laid.right));
    Word {
        width: drawn.width as usize,
        cover: drawn.rgba.iter().skip(3).step_by(4).copied().collect(),
        baseline: line.map_or(0.0, |line| line.baseline),
        left,
        right,
    }
}

impl Word {
    fn height(&self) -> usize {
        self.cover.len().checked_div(self.width).unwrap_or(0)
    }

    fn then(self, next: Self) -> Self {
        let above = self.baseline.max(next.baseline);
        let places = [(&self, 0.0), (&next, (self.right - next.left).max(0.0))].map(|(word, x)| {
            (
                word,
                x.round() as usize,
                (above - word.baseline).round() as usize,
            )
        });
        let side = |of: fn(&Word) -> usize, at: fn(&(&Word, usize, usize)) -> usize| {
            places.iter().map(|p| at(p) + of(p.0)).max().unwrap_or(0)
        };
        let width = side(|w| w.width, |p| p.1);
        let height = side(Word::height, |p| p.2);
        let mut cover = vec![0u8; width * height];
        for (word, x, y) in places {
            for (j, line) in word.cover.chunks_exact(word.width.max(1)).enumerate() {
                let start = (y + j) * width + x;
                if let Some(under) = cover.get_mut(start..start + line.len()) {
                    for (to, from) in under.iter_mut().zip(line) {
                        *to = (*to).max(*from);
                    }
                }
            }
        }
        Self {
            width,
            cover,
            baseline: above,
            left: self.left,
            right: places[1].1 as f32 + next.right,
        }
    }
}

#[derive(Clone, Copy)]
enum From {
    Left,
    Middle,
    Right,
}

struct Sheet {
    width: usize,
    row: usize,
    rows: usize,
    cover: Vec<u8>,
    detail: f32,
    band: f32,
}

impl Sheet {
    fn add(&mut self, row: usize, x: i64, y: i64, cover: u8) {
        if x >= 0 && y >= 0 && (x as usize) < self.width && (y as usize) < self.row {
            let at = (row * self.row + y as usize) * self.width + x as usize;
            if let Some(px) = self.cover.get_mut(at) {
                *px = (*px).max(cover);
            }
        }
    }

    fn say(&mut self, row: usize, text: &str, (at, from): (f32, From), size: f32, room: f32) {
        let full = size * self.band * self.detail;
        let long = |w: &Word| w.right - w.left;
        let mut drawn = word(text, full);
        let mut tall = full;
        let room = room * self.detail;
        if long(&drawn) > room {
            tall = full * room / long(&drawn).max(1.0);
            drawn = word(text, tall);
        }
        if drawn.width == 0 {
            return;
        }
        let start = match from {
            From::Left => at * self.detail,
            From::Middle => at * self.detail - long(&drawn) / 2.0,
            From::Right => at * self.detail - long(&drawn),
        };
        let x = (start - drawn.left).round() as i64;
        let base = MIDDLE * self.band * self.detail + BASELINE * tall;
        let y = (base - drawn.baseline).round() as i64;
        for (j, line) in drawn.cover.chunks_exact(drawn.width).enumerate() {
            for (i, &cover) in line.iter().enumerate().filter(|(_, c)| **c > 0) {
                self.add(row, x + i as i64, y + j as i64, cover);
            }
        }
    }

    fn mark(&mut self, row: usize, [top, low]: [f32; 2], ends: impl Fn(f32) -> [f32; 2]) {
        const FINE: usize = 4;
        let [top, low] = [top, low].map(|v| v * self.band * self.detail);
        for y in top.floor() as i64..low.ceil() as i64 {
            let mut line = std::collections::BTreeMap::<i64, f32>::new();
            for k in 0..FINE {
                let at = y as f32 + (k as f32 + 0.5) / FINE as f32;
                if at < top || at > low {
                    continue;
                }
                let [left, right] = ends((at - top) / (low - top)).map(|v| v * self.detail);
                for x in left.floor() as i64..right.ceil() as i64 {
                    let part = right.min(x as f32 + 1.0) - left.max(x as f32);
                    *line.entry(x).or_default() += part.clamp(0.0, 1.0) / FINE as f32;
                }
            }
            for (x, cover) in line {
                self.add(row, x, y, (cover * 255.0).round() as u8);
            }
        }
    }

    fn bars(&mut self, row: usize, [at, long]: [f32; 2], seed: i32) {
        let unit = long / 150.0;
        let mut r = (seed as u32).wrapping_mul(7919).wrapping_add(13);
        let mut p = at;
        while p < at + long {
            r = r.wrapping_mul(1_103_515_245).wrapping_add(12345) & 0x7fff_ffff;
            let [ink, gap] = [(r >> 8) % 3, (r >> 12) % 3].map(|v| (v + 1) as f32 * unit);
            self.mark(row, [0.26, 0.74], |_| [p, p + ink]);
            p += ink + gap;
        }
    }

    fn arrow(&mut self, row: usize, middle: f32, size: f32) {
        let half = size * self.band * 0.17;
        let tall = size * 0.305;
        let ends = |y: f32| {
            let reach = 1.0 - (y * 2.0 - 1.0).abs();
            [middle - half, middle - half + 2.0 * half * reach]
        };
        self.mark(row, [0.5 - tall, 0.5 + tall], ends);
    }

    fn number(&mut self, row: usize, id: &str, middle: f32, size: f32) {
        let em = size * self.band;
        let drawn = word(id, em * self.detail);
        let long = (drawn.right - drawn.left) / self.detail;
        let start = middle - (long + 0.64 * em) / 2.0;
        self.arrow(row, start + 0.17 * em, size);
        self.say(row, id, (start + 0.64 * em, From::Left), size, long * 2.0);
    }
}

fn print_frame(sheet: &mut Sheet, strip: &FilmStrip, shape: &Shape, i: usize, n: i32) {
    let (left, right) = (i, i + sheet.rows / 2);
    let text = strip.text.as_str();
    let across = strip.across();
    let (p, film) = (shape.pitch, &shape.film);
    let id = (n + 1).to_string();
    let hole = film.hole[1];
    if film.holes == 1 {
        if strip.format == SUPER_8 && !across {
            sheet.say(left, &id, (p * 0.76, From::Left), 0.62, p);
            return;
        }
        let pad = if film.hole_phase > 0.0 {
            hole
        } else {
            hole * 0.85
        };
        let (at, room) = match across {
            true => (
                film.hole_phase * film.hole_pitch + hole * 0.9,
                film.hole_pitch - hole * 1.8,
            ),
            false => (pad, p - pad * 2.0),
        };
        let dots = if n % 2 != 0 { " •" } else { " ••" };
        sheet.say(left, text, (at, From::Left), 0.60, room);
        sheet.say(right, &(id + dots), (at * 1.2, From::Left), 0.62, p);
    } else if across {
        sheet.number(right, &id, p * 0.5, 0.80);
        sheet.say(right, &(id + "A"), (p * 0.985, From::Right), 0.62, p);
        sheet.say(left, text, (p * 0.10, From::Left), 0.70, p * 0.54);
        sheet.bars(left, [p * 0.66, p * 0.24], n);
    } else {
        match n % 2 {
            0 => sheet.bars(left, [p * 0.14, p * 0.5], n),
            _ => sheet.say(left, text, (p * 0.06, From::Left), 0.74, p * 0.9),
        }
        sheet.say(right, &id, (p * 0.5, From::Middle), 0.86, p);
        sheet.arrow(right, p * 0.78, 0.60);
    }
}

pub(super) fn sheet(strip: &FilmStrip, reel: &Reel, detail: f32, most: u32) -> Arc<Lettering> {
    let shape = strip.shape();
    let band = shape.film.band[1];
    let rows = 2 * reel.count as usize;
    let most = (most as f32).min(LONGEST * 2.0);
    let widest = LONGEST.min(most) / shape.pitch;
    let tallest = most / (rows as f32 * band);
    let steps = (detail.max(0.1).log2() * 4.0).ceil() / 4.0;
    let detail = steps.exp2().min(widest).min(tallest);
    let row = (band * detail).round().max(1.0);
    let detail = row / band;
    let first = (reel.base + reel.low).rem_euclid(NUMBERS);
    let mut h = blake3::Hasher::new();
    h.update(b"film-strip/1/");
    h.update(&lumit_text::fonts::epoch().to_le_bytes());
    for v in [strip.format, strip.direction, reel.count, first as u32] {
        h.update(&v.to_le_bytes());
    }
    h.update(&shape.pitch.to_le_bytes());
    h.update(&row.to_le_bytes());
    h.update(strip.text.as_str().as_bytes());
    kept(&SHEETS, BYTES, name_of(&h), || {
        let width = (shape.pitch * detail).round().max(1.0) as usize;
        let mut sheet = Sheet {
            width,
            row: row as usize,
            rows,
            cover: vec![0; width * row as usize * rows],
            detail,
            band,
        };
        for i in 0..reel.count as usize {
            let n = (first + i as i32) % NUMBERS;
            print_frame(&mut sheet, strip, &shape, i, n);
        }
        Lettering {
            width: width as u32,
            height: (sheet.row * rows) as u32,
            cover: sheet.cover,
        }
    })
}
