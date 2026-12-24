use std::cell::RefCell;
use std::collections::HashMap;

use uuid::Uuid;

use super::ProjectItem;

const QUICKER_TO_READ_THROUGH: usize = 16;
const MOST: usize = 1 << 16;

thread_local! {
    static PLACES: RefCell<HashMap<Uuid, usize>> = RefCell::new(HashMap::new());
}

pub(super) fn place(items: &[ProjectItem], id: Uuid) -> Option<usize> {
    let read = || items.iter().position(|i| i.id() == id);
    if items.len() <= QUICKER_TO_READ_THROUGH {
        return read();
    }
    let was = PLACES.with_borrow(|p| p.get(&id).copied());
    if was.is_some_and(|at| items.get(at).is_some_and(|i| i.id() == id)) {
        return was;
    }
    let at = read()?;
    PLACES.with_borrow_mut(|p| {
        if p.len() >= MOST {
            p.clear();
        }
        p.insert(id, at);
    });
    Some(at)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::model::{Document, Folder};

    #[test]
    fn an_item_is_found_wherever_the_list_moves_it() {
        let folder = |n: u128| {
            ProjectItem::Folder(Folder {
                id: Uuid::from_u128(n),
                name: n.to_string(),
                children: Vec::new(),
                extra: serde_json::Map::new(),
            })
        };
        let mut doc = Document::new();
        doc.items = (0..40).map(folder).collect();
        let name =
            |doc: &Document, n: u128| doc.item(Uuid::from_u128(n)).map(|i| i.name().to_owned());
        for _ in 0..2 {
            assert_eq!(name(&doc, 30).as_deref(), Some("30"));
        }
        doc.items.swap(30, 2);
        assert_eq!(name(&doc, 30).as_deref(), Some("30"));
        doc.items.remove(0);
        assert_eq!(name(&doc, 30).as_deref(), Some("30"));
        assert_eq!(name(&doc, 0), None);
        doc.items.truncate(20);
        assert_eq!(name(&doc, 39), None);
    }
}
