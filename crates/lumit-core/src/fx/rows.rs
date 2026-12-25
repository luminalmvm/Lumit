use crate::model::{EffectParam, EffectValue};
use std::cell::{Cell, OnceCell};
use std::collections::HashMap;

const SCANNED: usize = 64;

pub(super) struct Rows<'a> {
    params: &'a [EffectParam],
    next: Cell<usize>,
    index: OnceCell<HashMap<&'a str, usize>>,
}

impl<'a> Rows<'a> {
    pub(super) fn of(params: &'a [EffectParam]) -> Self {
        Self {
            params,
            next: Cell::new(0),
            index: OnceCell::new(),
        }
    }

    pub(super) fn value(&self, id: &str) -> Option<&'a EffectValue> {
        let at = self.at(id)?;
        self.next.set(at + 1);
        self.params.get(at).map(|p| &p.value)
    }

    fn at(&self, id: &str) -> Option<usize> {
        let next = self.next.get();
        if self.params.get(next).is_some_and(|p| p.id == id) {
            return Some(next);
        }
        if self.params.len() <= SCANNED {
            return self.params.iter().position(|p| p.id == id);
        }
        let index = self.index.get_or_init(|| {
            let rows = self.params.iter().enumerate().rev();
            rows.map(|(i, p)| (p.id.as_str(), i)).collect()
        });
        index.get(id).copied()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn rows(n: usize) -> Vec<EffectParam> {
        (0..n)
            .map(|i| EffectParam {
                id: format!("row{i}"),
                value: EffectValue::Choice(i as u32),
                seed_keys: None,
                extra: serde_json::Map::new(),
            })
            .collect()
    }

    #[test]
    fn a_row_is_found_in_any_order_and_a_missing_one_is_not() {
        for n in [1, SCANNED, SCANNED + 9] {
            let params = rows(n);
            let found = Rows::of(&params);
            for i in (0..n).chain((0..n).rev()).chain([0, n / 2, n / 2]) {
                let want = Some(&EffectValue::Choice(i as u32));
                assert_eq!(found.value(&format!("row{i}")), want);
                assert_eq!(found.value("nowhere"), None);
            }
        }
    }
}
