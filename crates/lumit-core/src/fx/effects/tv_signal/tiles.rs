pub const ENTRY_LIMIT: u64 = 4 << 20;
pub const FIRST_SIDE: u32 = 32;
const LAST_SIDE: u32 = 65_536;

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Tiles {
    pub side: u32,
    pub across: u32,
    pub down: u32,
    pub spans: Vec<[i32; 2]>,
    pub entries: Vec<i32>,
}

fn cover(r: &[i32; 4], side: u32, w: u32, h: u32) -> Option<[u32; 4]> {
    let [l, t] = [r[0].max(0) as u32, r[1].max(0) as u32];
    let [right, bottom] = [r[2].clamp(0, w as i32), r[3].clamp(0, h as i32)].map(|v| v as u32);
    (l < right && t < bottom).then(|| {
        [
            l / side,
            t / side,
            right.div_ceil(side),
            bottom.div_ceil(side),
        ]
    })
}

impl Tiles {
    #[must_use]
    pub fn new(sets: &[Vec<[i32; 4]>], w: u32, h: u32) -> Self {
        let mut side = FIRST_SIDE;
        let wanted = |side: u32| -> u64 {
            let covers = sets.iter().flatten().filter_map(|r| cover(r, side, w, h));
            covers
                .map(|c| u64::from(c[2] - c[0]) * u64::from(c[3] - c[1]))
                .sum()
        };
        while side < LAST_SIDE && wanted(side) > ENTRY_LIMIT {
            side *= 2;
        }
        let (across, down) = (w.div_ceil(side), h.div_ceil(side));
        let cells = (across * down) as usize;
        let mut out = Self {
            side,
            across,
            down,
            spans: Vec::with_capacity(cells * sets.len()),
            entries: Vec::new(),
        };
        for rects in sets {
            out.add(rects, w, h, cells);
        }
        out
    }

    fn add(&mut self, rects: &[[i32; 4]], w: u32, h: u32, cells: usize) {
        let across = self.across;
        let side = self.side;
        let each = |put: &mut dyn FnMut(usize, usize)| {
            for (i, r) in rects.iter().enumerate() {
                let Some([l, t, right, bottom]) = cover(r, side, w, h) else {
                    continue;
                };
                for y in t..bottom {
                    for x in l..right {
                        put(i, (y * across + x) as usize);
                    }
                }
            }
        };
        let mut next = vec![0usize; cells];
        each(&mut |_, tile| next[tile] += 1);
        let mut at = self.entries.len();
        for n in &mut next {
            self.spans.push([at as i32, *n as i32]);
            at += std::mem::replace(n, at);
        }
        self.entries.resize(at, 0);
        each(&mut |i, tile| {
            self.entries[next[tile]] = i as i32;
            next[tile] += 1;
        });
    }

    #[must_use]
    pub fn at(&self, set: usize, x: i32, y: i32) -> &[i32] {
        let tile = y as u32 / self.side * self.across + x as u32 / self.side;
        let cells = (self.across * self.down) as usize;
        let [first, count] = self.spans[set * cells + tile as usize];
        &self.entries[first as usize..(first + count) as usize]
    }
}
