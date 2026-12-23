use serde::de::DeserializeOwned;

const GUESSES: usize = 16;

pub(crate) fn read_with_blank_numbers_as_zero<T: DeserializeOwned>(
    text: &str,
) -> Result<T, serde_json::Error> {
    let mut error = match serde_json::from_str(text) {
        Err(e) if blank_number(text.as_bytes(), &e).is_some() => e,
        read => return read,
    };
    let mut text = text.as_bytes().to_vec();
    'blank: while let Some(at) = blank_number(&text, &error) {
        let mut attempts = Vec::new();
        let start = object_before(&text, at);
        let mut before = at;
        while attempts.len() < GUESSES {
            let within = text[start..before].windows(4);
            let Some(null) = within.rev().position(|w| w == b"null") else {
                break;
            };
            before -= null + 4;
            attempts.push(vec![before]);
        }
        if attempts.len() > 1 {
            attempts.push(blanks_between(&text, start, at));
        }
        for blanks in attempts {
            for null in &blanks {
                text[*null..null + 4].copy_from_slice(b"0.00");
            }
            match serde_json::from_slice(&text) {
                Ok(read) => return Ok(read),
                Err(e) if blank_number(&text, &e).is_some_and(|next| next > at) => {
                    error = e;
                    continue 'blank;
                }
                Err(_) => {}
            }
            for null in blanks {
                text[null..null + 4].copy_from_slice(b"null");
            }
        }
        break;
    }
    Err(error)
}

fn object_before(text: &[u8], at: usize) -> usize {
    let mut depth = 0;
    let start = text[..at].iter().rposition(|byte| {
        depth += i32::from(*byte == b'}') - i32::from(*byte == b'{');
        *byte == b'{' && depth <= 0
    });
    start.unwrap_or(at)
}

fn blanks_between(text: &[u8], start: usize, at: usize) -> Vec<usize> {
    let nulls = text[start..at].windows(4).enumerate();
    nulls
        .filter(|(_, word)| *word == b"null")
        .map(|(offset, _)| start + offset)
        .filter(|null| {
            let key = text[start..*null].trim_ascii_end();
            !key.ends_with(b"\"fill\":") && !key.ends_with(b"\"stroke\":")
        })
        .collect()
}

fn blank_number(text: &[u8], error: &serde_json::Error) -> Option<usize> {
    let said = error.to_string();
    if !said.starts_with("invalid type: null, expected f")
        && !said.starts_with("data did not match any variant")
    {
        return None;
    }
    if error.line() == 0 {
        return Some(text.len());
    }
    let above: usize = text
        .split_inclusive(|b| *b == b'\n')
        .take(error.line().saturating_sub(1))
        .map(<[u8]>::len)
        .sum();
    Some((above + error.column()).min(text.len()))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::panic)]
mod tests {
    use crate::{fixtures, open, save, JournalFile};
    use lumit_core::anim::{Animation, Keyframe, SideInterp};
    use lumit_core::mask::Mask;
    use lumit_core::model::{ProjectItem, TransformProp};
    use lumit_core::ops::Op;
    use lumit_core::time::Rational;
    use std::sync::Arc;

    #[test]
    fn numbers_that_are_not_finite_still_open() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("edit.lum");
        let mut doc = fixtures::stress_document(&fixtures::StressParams::TINY);
        let comp = doc
            .items
            .iter_mut()
            .find_map(|item| match item {
                ProjectItem::Composition(comp) if comp.layers.len() > 1 => Some(comp),
                _ => None,
            })
            .unwrap();
        let comp = Arc::make_mut(comp);
        comp.layers[0].transform.opacity.animation = Animation::Static(f64::NAN);
        comp.layers[1].transform.rotation.animation = Animation::Static(f64::INFINITY);
        let key = |time| Keyframe {
            time: Rational::new(time, 1).unwrap(),
            value: f64::NAN,
            interp_in: SideInterp::Linear,
            interp_out: SideInterp::Linear,
        };
        let mut mask = Mask::rectangle(0.0, 0.0, 10.0, 10.0);
        mask.feather.animation = Animation::Static(f64::NAN);
        mask.opacity.animation = Animation::Keyframed(vec![key(0), key(1)]);
        comp.layers[0].masks = vec![mask];
        let (id, layer) = (comp.id, comp.layers[1].id);
        save(&doc, &path).unwrap();
        let (back, _) = open(&path).unwrap();
        let layers = &back.comp(id).unwrap().layers;
        let zero = Animation::Static(0.0);
        assert_eq!(layers[0].transform.opacity.animation, zero);
        assert_eq!(layers[1].transform.rotation.animation, zero);
        assert_eq!(layers[0].masks[0].feather.animation, zero);
        assert_eq!(layers[0].masks[0].opacity.value_at(0.5), 0.0);

        let journal = JournalFile::at_path(dir.path().join("edit.journal"));
        for value in [f64::NAN, 7.0] {
            journal
                .append(&Op::SetTransformProperty {
                    comp: id,
                    layer,
                    prop: TransformProp::Rotation,
                    animation: Animation::Static(value),
                })
                .unwrap();
        }
        assert_eq!(journal.read().unwrap().len(), 2);
    }
}
