use serde_json::{json, Value};

use super::Chunk;

pub(super) fn with_points(mut path: Value, inside: &[Chunk<'_>]) -> Value {
    let points: Vec<Value> = inside
        .iter()
        .filter(|chunk| chunk.id == *b"fth5")
        .flat_map(|chunk| chunk.body.chunks_exact(32))
        .filter_map(|record| {
            let seg = u32::from_le_bytes(record.get(..4)?.try_into().ok()?);
            let rel = f64::from_be_bytes(record.get(8..16)?.try_into().ok()?);
            let radius = f64::from_be_bytes(record.get(16..24)?.try_into().ok()?);
            Some(json!([seg, rel, radius]))
        })
        .collect();
    if let (false, Some(map)) = (points.is_empty(), path.as_object_mut()) {
        map.insert("feather_points".to_string(), Value::Array(points));
    }
    path
}
