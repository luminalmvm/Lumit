use super::cover::At;

pub(super) struct Level {
    pub half: i32,
    pub at: Vec<At>,
}

fn half_width(radius: i32, dy: i32) -> i32 {
    (radius * radius + radius - dy * dy).max(0).isqrt()
}

fn place(levels: &mut [Level], [x, y]: At) -> Option<(i32, At)> {
    let level = levels.iter_mut().rev().find(|l| l.half <= x.min(y))?;
    let at = [x - level.half, y - level.half];
    level.at.push(at);
    Some((level.half, at))
}

pub(super) fn disc(radius: u32) -> Vec<Level> {
    let radius = radius as i32;
    let halves = std::iter::successors(Some(1), |half| Some(3 * half + 1));
    let mut levels: Vec<Level> = halves
        .take_while(|&half| half <= radius)
        .map(|half| Level { half, at: vec![] })
        .collect();
    for dy in 0..=radius {
        let wide = half_width(radius, dy);
        if dy < radius && half_width(radius, dy + 1) == wide {
            continue;
        }
        let Some((half, [x, y])) = place(&mut levels, [wide, dy]) else {
            continue;
        };
        let middle = match (wide == radius && y > half, dy == radius && x > half) {
            (true, _) => [x, 0],
            (_, true) => [0, y],
            _ => continue,
        };
        if let Some(level) = levels.iter_mut().find(|l| l.half == half) {
            level.at.push(middle);
        }
    }
    let inner = (0..=radius).rev().find(|&d| half_width(radius, d) >= d);
    let inner = inner.unwrap_or(0);
    if let Some(level) = levels.iter_mut().rev().find(|l| l.half <= inner) {
        let far = inner - level.half;
        let steps = (far + level.half) / (2 * level.half + 1);
        let across = || (0..=steps).map(|i| (far - i * (2 * level.half + 1)).max(0));
        for y in across() {
            level.at.extend(across().map(|x| [x, y]));
        }
    }
    for level in &mut levels {
        level.at.sort_unstable();
        level.at.dedup();
    }
    levels.retain(|l| !l.at.is_empty());
    levels
}
