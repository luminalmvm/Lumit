pub(super) fn shelves(sizes: &[[f32; 2]], most: f32) -> (Vec<[f32; 2]>, [f32; 2]) {
    let covers: f32 = sizes.iter().map(|[w, h]| w * h).sum();
    let widest = sizes.iter().map(|s| s[0]).fold(1.0, f32::max);
    let room = (covers.sqrt() * 1.1).max(widest).min(most.max(widest));
    let mut order: Vec<usize> = (0..sizes.len()).collect();
    order.sort_by(|a, b| sizes[*b][1].total_cmp(&sizes[*a][1]));
    let mut places = vec![[0.0; 2]; sizes.len()];
    let (mut x, mut y, mut tall, mut wide) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
    for i in order {
        let [w, h] = sizes[i];
        if x > 0.0 && x + w > room {
            (x, y, tall) = (0.0, y + tall, 0.0);
        }
        places[i] = [x, y];
        x += w.ceil();
        tall = tall.max(h.ceil());
        wide = wide.max(x);
    }
    (places, [wide.max(1.0), (y + tall).max(1.0)])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_overlaps_and_all_of_it_is_inside() {
        let sizes: Vec<[f32; 2]> = (0..40)
            .map(|k| [20.0 + (k * 37 % 90) as f32, 10.5 + (k * 53 % 70) as f32])
            .collect();
        let (places, size) = shelves(&sizes, 400.0);
        assert!(size[0] <= 400.0);
        let ends = |i: usize| [places[i][0] + sizes[i][0], places[i][1] + sizes[i][1]];
        for i in 0..sizes.len() {
            assert!(ends(i)[0] <= size[0] && ends(i)[1] <= size[1]);
            for j in 0..i {
                let apart =
                    (0..2).any(|k| ends(i)[k] <= places[j][k] || ends(j)[k] <= places[i][k]);
                assert!(apart, "{i} lies over {j}");
            }
        }
    }
}
