use std::cell::Cell;

const KEPT: usize = 1 << 20;

pub fn feed_json(hasher: &mut blake3::Hasher, value: &(impl serde::Serialize + ?Sized)) {
    thread_local! {
        static TEXT: Cell<Vec<u8>> = const { Cell::new(Vec::new()) };
    }
    let mut text = TEXT.take();
    text.clear();
    let _ = serde_json::to_writer(&mut text, value);
    hasher.update(&text);
    if text.capacity() <= KEPT {
        TEXT.set(text);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_value_names_the_same_as_when_it_is_written_piece_by_piece() {
        let value = serde_json::json!({"a": [1, 2.5, null], "b": "two\nlines"});
        let (mut whole, mut pieces) = (blake3::Hasher::new(), blake3::Hasher::new());
        for _ in 0..2 {
            super::feed_json(&mut whole, &value);
            assert!(serde_json::to_writer(&mut pieces, &value).is_ok());
        }
        assert_eq!(whole.finalize(), pieces.finalize());
    }
}
