use serde::{Deserialize, Serialize};

use crate::model::FootageItem;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileLayer {
    #[serde(rename = "source_layer")]
    pub place: u32,
    #[serde(
        rename = "source_layer_id",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub id: Option<u32>,
}

impl FileLayer {
    #[must_use]
    pub fn same(a: Option<Self>, b: Option<Self>) -> bool {
        match (a, b) {
            (Some(Self { id: Some(a), .. }), Some(Self { id: Some(b), .. })) => a == b,
            (a, b) => a.map(|l| l.place) == b.map(|l| l.place),
        }
    }
}

impl std::fmt::Display for FileLayer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.place)?;
        match self.id {
            Some(id) => write!(f, ".{id}"),
            None => Ok(()),
        }
    }
}

impl FootageItem {
    #[must_use]
    pub fn file_layer(&self) -> Option<(u32, Option<u32>)> {
        self.source_layer.map(|l| (l.place, l.id))
    }
}
