use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, Hash, PartialEq, Eq, Serialize, Deserialize)]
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
    #[serde(
        rename = "source_artboard",
        default,
        skip_serializing_if = "first_artboard"
    )]
    pub artboard: u32,
    #[serde(
        rename = "source_ai_part",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub ai: Option<AiPart>,
}

#[derive(Debug, Clone, Copy, Hash, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AiPart {
    BlendRun(u32),
    Piece { index: u32, groups: bool },
}

impl std::fmt::Display for AiPart {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::BlendRun(n) => write!(f, "r{n}"),
            Self::Piece {
                index,
                groups: true,
            } => write!(f, "g{index}"),
            Self::Piece {
                index,
                groups: false,
            } => write!(f, "s{index}"),
        }
    }
}

fn first_artboard(artboard: &u32) -> bool {
    *artboard == 0
}

impl FileLayer {
    #[must_use]
    pub fn same(a: Option<Self>, b: Option<Self>) -> bool {
        if a.map(|l| l.matted) != b.map(|l| l.matted) {
            return false;
        }
        if a.map(|l| (l.artboard, l.ai)) != b.map(|l| (l.artboard, l.ai)) {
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
        if self.artboard != 0 {
            write!(f, "a{}", self.artboard)?;
        }
        if let Some(part) = self.ai {
            write!(f, "{part}")?;
        }
        Ok(())
    }
}
