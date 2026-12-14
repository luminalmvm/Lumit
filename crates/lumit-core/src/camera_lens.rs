use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CameraLens {
    #[serde(default)]
    pub drives: bool,
    #[serde(default)]
    pub lens_model: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kept: Option<(String, String)>,
    #[serde(default = "as_authored")]
    pub character: f32,
}

fn as_authored() -> f32 {
    1.0
}
