use lumit_core::shape::ink::{Eight, Ink, Sixteen};

#[must_use]
pub fn crossfade(a: Vec<u8>, b: &[u8], w: f32, deep: bool) -> Vec<u8> {
    if deep {
        faded::<Sixteen, 8>(a, b, w)
    } else {
        faded::<Eight, 4>(a, b, w)
    }
}

fn faded<I: Ink<N>, const N: usize>(mut a: Vec<u8>, b: &[u8], w: f32) -> Vec<u8> {
    for (px, other) in a.chunks_exact_mut(N).zip(b.chunks_exact(N)) {
        let (from, to) = (I::read(px), I::read(other));
        let (ka, kb) = (from[3] * (1.0 - w), to[3] * w);
        let alpha = ka + kb;
        let mix = |c: usize| (from[c] * ka + to[c] * kb) / alpha;
        let mixed = if alpha > 0.0 {
            [mix(0), mix(1), mix(2), alpha]
        } else {
            [0.0; 4]
        };
        I::write(px, mixed);
    }
    a
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fade_mixes_two_words_by_their_cover() {
        let ink = [200, 100, 50, 255];
        let (a, b) = ([ink, [0; 4]].concat(), [ink, ink].concat());
        let mixed = crossfade(a.clone(), &b, 0.5, false);
        assert_eq!(mixed[..4], ink);
        assert_eq!(mixed[4..], [200, 100, 50, 128]);
        assert_eq!(crossfade(a.clone(), &b, 0.0, false), a);
    }
}
