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
    #[serde(
        rename = "source_layer_matted",
        default,
        skip_serializing_if = "std::ops::Not::not"
    )]
    pub matted: bool,
}

impl FileLayer {
    #[must_use]
    pub fn same(a: Option<Self>, b: Option<Self>) -> bool {
        if a.map(|l| l.matted) != b.map(|l| l.matted) {
            return false;
        }
        match (a, b) {
            (Some(Self { id: Some(a), .. }), Some(Self { id: Some(b), .. })) => a == b,
            (a, b) => a.map(|l| l.place) == b.map(|l| l.place),
        }
    }
}

impl std::fmt::Display for FileLayer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.place)?;
        if let Some(id) = self.id {
            write!(f, ".{id}")?;
        }
        if self.matted {
            write!(f, "m")?;
        }
        Ok(())
    }
}

impl FootageItem {
    #[must_use]
    pub fn file_layer(&self) -> Option<(u32, Option<u32>, bool)> {
        self.source_layer.map(|l| (l.place, l.id, l.matted))
    }
}
