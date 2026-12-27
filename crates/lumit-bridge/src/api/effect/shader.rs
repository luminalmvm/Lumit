use super::*;

#[frb(ignore)]
fn bridge_shader_ty(ty: lumit_core::fx::shader::graph::GraphTy) -> BridgeShaderTy {
    use lumit_core::fx::shader::graph::GraphTy;
    match ty {
        GraphTy::F32 => BridgeShaderTy::F32,
        GraphTy::Vec2 => BridgeShaderTy::Vec2,
        GraphTy::Vec3 => BridgeShaderTy::Vec3,
        GraphTy::Vec4 => BridgeShaderTy::Vec4,
        GraphTy::Picture => BridgeShaderTy::Picture,
    }
}

#[frb(ignore)]
pub(super) fn shader_graph_view(graph: String) -> BridgeShaderGraphView {
    use lumit_core::fx::shader::graph::{ports_of, ShaderGraph};
    let parsed: Result<ShaderGraph, _> = serde_json::from_str(&graph);
    let Ok(g) = parsed else {
        return BridgeShaderGraphView {
            nodes: Vec::new(),
            error: Some(BridgeShaderFault::Unreadable.into()),
        };
    };
    let error = lumit_core::fx::shader::compile::compile(&g)
        .err()
        .map(Into::into);
    let nodes = g
        .nodes
        .iter()
        .map(|node| {
            let (inputs, outputs) = ports_of(node);
            let port = |(id, ty): &(&'static str, lumit_core::fx::shader::graph::GraphTy)| {
                BridgeShaderPort {
                    id: (*id).to_owned(),
                    ty: bridge_shader_ty(*ty),
                }
            };
            BridgeShaderGraphNode {
                id: node.id,
                kind: node.kind.clone(),
                label: node
                    .settings
                    .get("label")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.trim().is_empty())
                    .map(str::to_owned)
                    .or_else(|| {
                        (node.kind == "param").then(|| {
                            let id = node.settings.get("id").and_then(|v| v.as_str());
                            id.unwrap_or("?").to_owned()
                        })
                    }),
                inputs: inputs.iter().map(port).collect(),
                outputs: outputs.iter().map(port).collect(),
            }
        })
        .collect();
    BridgeShaderGraphView { nodes, error }
}

#[frb(ignore)]
pub(super) fn shader_error(effect: &EffectInstance) -> Option<String> {
    use lumit_core::fx::effects::custom_shader as cs;
    // The graph is master when it is there (§4.1, CS4): the sentence the badge
    // wears is about what will actually render, which is the graph's compile —
    // never the cached text beside it.
    let source: &str = match cs::graph_of(effect) {
        Some(graph) => match lumit_core::fx::shader::compile::source_for(graph) {
            Ok(text) => text,
            Err(why) => return Some(why.to_owned()),
        },
        None => cs::source_of(effect)?,
    };
    if source.trim().is_empty() {
        return None;
    }
    let program = match lumit_core::fx::shader::program_for(source) {
        Ok(program) => program,
        Err(refusal) => return Some(refusal.to_string()),
    };
    validated(program).clone()
}

/// Whether an assembled module compiles, answered once per distinct source.
///
/// The read model rebuilds on every document change and asks this per Custom
/// shader instance; a naga parse and validation is milliseconds, which is a
/// frame's whole budget, so a stack of two instances sharing a source would pay
/// it twice per refresh for an answer that cannot have moved. Keyed by the
/// source hash, exactly as the pipeline cache is (§3.1).
///
/// ponytail: never evicts, one small entry per distinct source this session —
/// the same ceiling `program_for`'s own parse cache carries, and it is bounded
/// by the same thing (how many shaders one sitting types). Bound the two
/// together if a heap profile ever names either.
#[frb(ignore)]
fn validated(program: &lumit_core::fx::shader::ShaderProgram) -> &'static Option<String> {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};

    static SEEN: OnceLock<Mutex<HashMap<u64, &'static Option<String>>>> = OnceLock::new();
    let seen = SEEN.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(map) = seen.lock() {
        if let Some(hit) = map.get(&program.source_hash) {
            return hit;
        }
    }
    let answer: &'static Option<String> = Box::leak(Box::new(
        lumit_gpu::fx::custom_shader::validate(&program.assembled)
            .err()
            .map(|message| program.remap_error(&message)),
    ));
    if let Ok(mut map) = seen.lock() {
        map.insert(program.source_hash, answer);
    }
    answer
}
