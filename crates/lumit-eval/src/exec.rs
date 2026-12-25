//! The demand-pull pixel-pass executor and its trait seams
//! (docs/05-ARCHITECTURE.md §1.1, docs/06-RENDER-PIPELINE.md §1.1).
//!
//! In plain terms: [`crate::graph`] compiles a composition into a wiring
//! diagram; this module *walks* it. Starting from the final "comp output"
//! box it works backwards — to blend a layer you first need that layer's
//! transformed pixels, to transform them you first need the source frame —
//! producing each box's picture exactly once (two layers sharing a source
//! share the one fetched frame) and handing the actual pixel work to
//! pluggable parts through three sockets:
//!
//! - [`FrameSource`] — "give me this source's frame" (media decode, a solid,
//!   text rasterisation — whatever the source is);
//! - [`KernelExecutor`] — "run this one step" (a transform, a blend, a mask)
//!   on already-produced inputs;
//! - [`CacheStore`] — "have we rendered this exact frame before?" keyed by
//!   the content hash, checked before any work and filled after.
//!
//! The sockets are traits *defined here* so the executor unit-tests against
//! fakes with no GPU, no codecs and no disk — the same seam
//! 05-ARCHITECTURE §1.1 specifies. The real implementations live app-side
//! (GPU kernels in `lumit-gpu`, decode in `lumit-media`, the cache in
//! `lumit-cache`) and are wired in by the shell; frames are passed between
//! them as opaque [`FrameHandle`]s the implementor mints.
//!
//! Cancellation follows docs/impl/playback-scheduler.md §1: the walk checks
//! its [`EpochToken`] between nodes and unwinds quietly with
//! [`ExecError::Cancelled`]; implementors are handed the token so long
//! kernels can check it mid-step too.

use crate::epoch::{Cancelled, EpochToken};
use crate::graph::{EvalGraph, NodeId, NodeKind, SourceRef};
use crate::FrameKey;

/// An opaque reference to one produced frame. The implementor mints these —
/// a texture-pool index, a buffer id — and is the only party that can look
/// inside; the executor just routes them from producers to consumers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FrameHandle(pub u64);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExecError {
    Cancelled,
    Node { node: NodeId, message: String },
}

impl std::fmt::Display for ExecError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Cancelled => f.write_str("cancelled"),
            Self::Node { node, message } => write!(f, "node {node}: {message}"),
        }
    }
}

impl std::error::Error for ExecError {}

impl From<Cancelled> for ExecError {
    fn from(_: Cancelled) -> Self {
        Self::Cancelled
    }
}

/// Supplies source pixels: media frames, solids, rasterised text, nested
/// comps. `t` is comp time; the implementor holds the document snapshot and
/// resolves the layer-local / retimed source time itself, exactly as the
/// shipped renderer does.
pub trait FrameSource {
    fn source_frame(
        &mut self,
        source: &SourceRef,
        t: f64,
        token: &EpochToken,
    ) -> Result<FrameHandle, ExecError>;
}

pub trait KernelExecutor {
    fn run(
        &mut self,
        node: NodeId,
        kind: &NodeKind,
        inputs: &[FrameHandle],
        t: f64,
        token: &EpochToken,
    ) -> Result<FrameHandle, ExecError>;
}

/// The rendered-frame cache, keyed by content hash (docs/06 §5.2). `get`
/// before any work; `put` after a completed render — including one that
/// turns out stale, because the work is already paid for (docs/06 §6.3).
pub trait CacheStore {
    fn get(&mut self, key: FrameKey) -> Option<FrameHandle>;
    fn put(&mut self, key: FrameKey, frame: FrameHandle);
}

/// Render one comp frame by demand-pulling `graph` from its output node.
///
/// `key` is the frame's content-hash key when the frame is keyable
/// ([`crate::comp_frame_key`]); `None` renders live without touching the
/// cache. Each node is produced exactly once per call (shared sources are
/// fetched once); inputs always run before the node that needs them, bottom
/// composite before the one above it. The token is checked between every
/// node, so a bumped epoch abandons the walk within one node's work.
pub fn render_frame(
    graph: &EvalGraph,
    t: f64,
    key: Option<FrameKey>,
    source: &mut dyn FrameSource,
    kernels: &mut dyn KernelExecutor,
    cache: &mut dyn CacheStore,
    token: &EpochToken,
) -> Result<FrameHandle, ExecError> {
    token.check()?;
    if let Some(k) = key {
        if let Some(hit) = cache.get(k) {
            return Ok(hit);
        }
    }

    let mut memo: Vec<Option<FrameHandle>> = vec![None; graph.len()];
    // Iterative post-order walk (no recursion — comp depth must never be a
    // stack-overflow panic path, docs/14 §4). An entry is (node, expanded):
    // first visit pushes the node back with expanded = true underneath its
    // pending inputs, so by the time it pops again every input is in `memo`.
    let mut stack: Vec<(NodeId, bool)> = vec![(graph.output, false)];
    while let Some((id, expanded)) = stack.pop() {
        if memo.get(id).copied().flatten().is_some() {
            continue;
        }
        let Some(node) = graph.nodes.get(id) else {
            return Err(ExecError::Node {
                node: id,
                message: "node id out of range (malformed graph)".into(),
            });
        };
        if expanded {
            token.check()?;
            let mut inputs = Vec::with_capacity(node.inputs.len());
            for &input in &node.inputs {
                match memo.get(input).copied().flatten() {
                    Some(handle) => inputs.push(handle),
                    None => {
                        return Err(ExecError::Node {
                            node: id,
                            message: "input not produced (malformed graph)".into(),
                        })
                    }
                }
            }
            let produced = match &node.kind {
                NodeKind::Source { source: sref } => source.source_frame(sref, t, token)?,
                kind => kernels.run(id, kind, &inputs, t, token)?,
            };
            if let Some(slot) = memo.get_mut(id) {
                *slot = Some(produced);
            }
        } else {
            stack.push((id, true));
            for &input in &node.inputs {
                // compile() mints ids in push order, so a well-formed graph
                // only ever points a node at earlier nodes. Rejecting the
                // other direction makes the walk provably terminate even on
                // a hand-built malformed graph (no cycle can hang us).
                if input >= id {
                    return Err(ExecError::Node {
                        node: id,
                        message: "input does not precede node (malformed graph)".into(),
                    });
                }
                if memo.get(input).copied().flatten().is_none() {
                    stack.push((input, false));
                }
            }
        }
    }

    let out = memo
        .get(graph.output)
        .copied()
        .flatten()
        .ok_or(ExecError::Node {
            node: graph.output,
            message: "output not produced (malformed graph)".into(),
        })?;
    if let Some(k) = key {
        cache.put(k, out);
    }
    Ok(out)
}
