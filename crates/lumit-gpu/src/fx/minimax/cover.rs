pub(super) type At = [i32; 2];

const PASS_COST: usize = 2;
const PIECES_MAX: usize = 6;

pub(super) struct Piece {
    pub taps: Vec<At>,
    pub laid: Vec<At>,
}

#[derive(Default)]
pub(super) struct Cover {
    pub pieces: Vec<Piece>,
    pub loose: Vec<At>,
}

fn minus(a: At, b: At) -> At {
    [a[0] - b[0], a[1] - b[1]]
}

pub(super) fn points(along: &[At]) -> Vec<At> {
    let mut all: Vec<At> = along.iter().rev().map(|&at| minus([0; 2], at)).collect();
    all.push([0; 2]);
    all.extend_from_slice(along);
    all.dedup();
    all
}

fn laid(at: &[usize], len: usize, open: &[usize]) -> (usize, Vec<usize>) {
    let points = open.len() - 1;
    let (mut from, mut won, mut picks) = (0, 0, Vec::new());
    for (i, &start) in at.iter().enumerate() {
        let next = at.get(i + 1).copied().unwrap_or(points);
        let begin = from.max(start);
        let end = start + len;
        if begin >= end || (next < end && open[next.max(begin)] == open[begin]) {
            continue;
        }
        let new = open[end] - open[begin];
        if new > 1 {
            won += new - 1;
            picks.push(start);
            from = end;
        }
    }
    (won, picks)
}

pub(super) fn cover(along: &[At]) -> Cover {
    let line = points(along);
    let longest = 2 * line.len().isqrt() + 2;
    let mut places: Vec<(usize, Vec<usize>)> = Vec::new();
    let mut kinds: Vec<At> = Vec::new();
    let steps: Vec<usize> = line
        .windows(2)
        .map(|two| {
            let step = minus(two[1], two[0]);
            kinds.iter().position(|&k| k == step).unwrap_or_else(|| {
                kinds.push(step);
                kinds.len() - 1
            })
        })
        .collect();
    let mut names = vec![0usize; line.len()];
    let mut named = 1;
    for len in 2..=longest.min(line.len()) {
        let mut known = vec![usize::MAX; named * kinds.len()];
        let first = places.len();
        names.truncate(line.len() + 1 - len);
        for (i, name) in names.iter_mut().enumerate() {
            let slot = &mut known[*name * kinds.len() + steps[i + len - 2]];
            if *slot == usize::MAX {
                *slot = places.len() - first;
                places.push((len, Vec::new()));
            }
            *name = *slot;
            places[first + *name].1.push(i);
        }
        named = places.len() - first;
        if len > 12 && len % 4 != 0 {
            places.truncate(first);
        }
    }
    let mut done = vec![false; line.len()];
    let mut pieces = Vec::new();
    while pieces.len() < PIECES_MAX {
        let mut open = vec![0];
        open.extend(done.iter().scan(0, |n, &d| {
            *n += usize::from(!d);
            Some(*n)
        }));
        let mut best = (0, 0, Vec::new());
        for (len, at) in &places {
            if at.len() * (len - 1) <= len + 2 * PASS_COST + best.0 {
                continue;
            }
            let (won, picks) = laid(at, *len, &open);
            let gain = won.saturating_sub(len + 2 * PASS_COST);
            if gain > best.0 {
                best = (gain, *len, picks);
            }
        }
        let (gain, len, picks) = best;
        if gain == 0 {
            break;
        }
        let mid = len / 2;
        pieces.push(Piece {
            taps: line[picks[0]..picks[0] + len]
                .iter()
                .map(|&at| minus(at, line[picks[0] + mid]))
                .collect(),
            laid: picks.iter().map(|&i| line[i + mid]).collect(),
        });
        for i in picks {
            done[i..i + len].fill(true);
        }
    }
    let loose = line
        .iter()
        .zip(&done)
        .filter(|(_, d)| !**d)
        .map(|(at, _)| *at);
    Cover {
        pieces,
        loose: loose.collect(),
    }
}
