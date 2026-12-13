use std::path::Path;

use lumit_core::model::{Document, Folder, ProjectItem};
use lumit_core::ops::Op;
use lumit_core::time::{FrameRate, Rational};
use lumit_media::ai::AiArtboard;
use lumit_media::sequence::MediaSource;
use uuid::Uuid;

use super::illustrator::ai_ops;
use super::{psd_ops, stem, AiShapes, Layered};
use crate::api::composition::BridgeCompSettings;
use crate::api::project::{BridgeAiImport, ProjectReference};
use crate::api::BridgeError;

struct Made {
    id: Uuid,
    ops: Vec<Op>,
    size: (u32, u32),
    rate: FrameRate,
    out: Rational,
}

fn comp(doc: &Document, name: String, (width, height): (u32, u32)) -> Result<Made, BridgeError> {
    let settings = BridgeCompSettings {
        width,
        height,
        ..BridgeCompSettings::defaults()
    };
    let engine = settings.to_engine().ok_or(BridgeError::InvalidFrameRate)?;
    let (id, ops) = ProjectReference::new_comp_ops(doc, name, Some(settings), None)?;
    Ok(Made {
        id,
        ops,
        size: (width.clamp(16, 16384), height.clamp(16, 16384)),
        rate: engine.frame_rate,
        out: engine.duration.0,
    })
}

fn added(ops: &[Op]) -> usize {
    ops.iter()
        .filter(|o| matches!(o, Op::AddItem { .. }))
        .count()
}

fn one(
    doc: &Document,
    name: String,
    size: (u32, u32),
    fill: impl FnOnce(&Made, usize) -> (Vec<Op>, u32),
) -> Result<(Vec<Op>, u32), BridgeError> {
    let mut made = comp(doc, name, size)?;
    let (more, left_out) = fill(&made, doc.items.len() + added(&made.ops));
    made.ops.extend(more);
    Ok((made.ops, left_out))
}

fn artboards(
    doc: &Document,
    path: &Path,
    name: String,
    boards: &[AiArtboard],
    how: (BridgeAiImport, &AiShapes),
) -> Result<(Vec<Op>, u32), BridgeError> {
    let mut ops = Vec::new();
    let mut children = Vec::new();
    for (at, board) in (0u32..).zip(boards) {
        let named = format!("{name} artboard {}", at + 1);
        let made = comp(doc, named.clone(), (board.width, board.height))?;
        let index = doc.items.len() + added(&ops);
        ops.extend(made.ops.into_iter().find_map(|op| match op {
            Op::AddItem { item, .. } if matches!(*item, ProjectItem::Composition(_)) => {
                Some(Op::AddItem { index, item })
            }
            _ => None,
        }));
        let first = doc.items.len() + added(&ops);
        let more = ai_ops(
            (board, at),
            (path, &named),
            how,
            made.id,
            made.size,
            (made.rate, made.out),
            first,
        );
        children.push(made.id);
        children.extend(more.iter().filter_map(|op| match op {
            Op::AddItem { item, .. } => match item.as_ref() {
                ProjectItem::Folder(folder) => Some(folder.id),
                _ => None,
            },
            _ => None,
        }));
        ops.extend(more);
    }
    let folder = Uuid::now_v7();
    ops.push(Op::AddItem {
        index: doc.items.len() + added(&ops),
        item: Box::new(ProjectItem::Folder(Folder {
            id: folder,
            name,
            children: Vec::new(),
            extra: serde_json::Map::new(),
        })),
    });
    ops.push(Op::SetFolderChildren { folder, children });
    Ok((ops, 0))
}

impl Layered {
    pub(crate) fn place(&self, doc: &Document, path: &Path) -> Result<(Vec<Op>, u32), BridgeError> {
        let name = stem(path);
        match self {
            Self::Psd(psd) => one(doc, name, (psd.width, psd.height), |made, first| {
                psd_ops(psd, path, made.id, made.size, made.rate, made.out, first)
            }),
            Self::Ai(ai, how, shapes) => match ai.artboards.as_slice() {
                [board] => one(
                    doc,
                    name.clone(),
                    (board.width, board.height),
                    |made, first| {
                        let board = (board, 0);
                        let named = (path, name.as_str());
                        let timing = (made.rate, made.out);
                        let how = (*how, shapes);
                        let ops = ai_ops(board, named, how, made.id, made.size, timing, first);
                        (ops, 0)
                    },
                ),
                boards => artboards(doc, path, name, boards, (*how, shapes)),
            },
        }
    }

    pub(crate) fn sources(&self, path: &Path) -> Vec<MediaSource> {
        let boards = match self {
            Self::Psd(_) => 1,
            Self::Ai(ai, ..) => ai.artboards.len(),
        };
        (0u32..)
            .take(boards)
            .map(|at| MediaSource {
                path: path.to_path_buf(),
                source_layer: Some(lumit_core::file_layer::FileLayer {
                    artboard: at,
                    ..Default::default()
                }),
                ..MediaSource::default()
            })
            .collect()
    }
}
