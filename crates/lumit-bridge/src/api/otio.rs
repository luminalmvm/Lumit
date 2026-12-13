use crate::api::composition::{BridgeCompSettings, CompositionReference};
use crate::api::effect::BridgeRational;
use crate::api::project::ProjectReference;
use crate::api::BridgeError;
use crate::frb_generated::StreamSink;
use crate::otio::{self, Error, Issue, Issues, Progress};
use flutter_rust_bridge::frb;
use lumit_core::model::ProjectItem;
use lumit_core::ops::Op;
use lumit_core::time::CompTime;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

#[frb(non_opaque)]
pub enum BridgeOtioIssueKind {
    Media,
    Feature,
    Transition,
    Settings,
    Picture,
    Mix,
    Retime,
    Placeholder,
    Omitted,
}

#[frb(non_opaque)]
pub struct BridgeOtioIssue {
    pub kind: BridgeOtioIssueKind,
    pub name: String,
}

#[frb(non_opaque)]
pub struct BridgeOtioImport {
    pub composition: CompositionReference,
    pub issues: Vec<BridgeOtioIssue>,
}

#[frb(non_opaque)]
pub struct BridgeOtioExport {
    pub issues: Vec<BridgeOtioIssue>,
    pub timeline: OtioTimeline,
}

#[frb(opaque)]
pub struct OtioTimeline {
    data: Vec<u8>,
}

#[frb(opaque)]
pub struct OtioTransfer {
    cancelled: AtomicBool,
}

impl OtioTransfer {
    #[frb(sync)]
    pub fn new() -> Self {
        Self {
            cancelled: AtomicBool::new(false),
        }
    }

    #[frb(sync)]
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
    }

    pub fn read_timeline(
        &self,
        project: &ProjectReference,
        path: String,
        on_progress: Option<StreamSink<f64>>,
    ) -> Result<Option<BridgeOtioImport>, BridgeError> {
        let path = timeline_path(&path)?;
        let mut tell = |fraction| report_progress(&on_progress, fraction);
        let mut progress = Progress::new(&self.cancelled, &mut tell);
        let Some(imported) = answer(otio::read::read(path, &mut progress))? else {
            return Ok(None);
        };
        let mut settings = BridgeCompSettings::defaults();
        (settings.width, settings.height) = imported.dimensions;
        settings.fps_num = imported.rate.num();
        settings.fps_den = imported.rate.den();
        settings.duration = BridgeRational {
            num: imported.duration.num(),
            den: imported.duration.den(),
        };
        let name = if imported.name.trim().is_empty() {
            path.file_stem()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default()
        } else {
            imported.name
        };
        if self.cancelled.load(Ordering::Acquire) {
            return Ok(None);
        }
        let state = project.state()?;
        let state = state.write().map_err(|_| BridgeError::WriteFailed)?;
        if self.cancelled.load(Ordering::Acquire) {
            return Ok(None);
        }
        let doc = state.store.snapshot();
        let (id, mut comp_ops) = ProjectReference::new_comp_ops(&doc, name, Some(settings), None)?;
        for op in &mut comp_ops {
            if let Op::AddItem { item, .. } = op {
                if let ProjectItem::Composition(comp) = item.as_mut() {
                    let comp = std::sync::Arc::make_mut(comp);
                    comp.set_timeline(true);
                    comp.set_start_timecode(CompTime(imported.start));
                    comp.layers = imported.layers;
                    comp.markers = imported.markers;
                    break;
                }
            }
        }
        let mut ops: Vec<Op> = imported
            .media
            .into_iter()
            .enumerate()
            .map(|(index, item)| Op::AddItem {
                index: doc.items.len() + index,
                item: Box::new(ProjectItem::Footage(item)),
            })
            .collect();
        ops.extend(comp_ops);
        state
            .store
            .commit(Op::Batch { ops })
            .map_err(BridgeError::OpError)?;
        drop(state);
        report_progress(&on_progress, 1.0);
        Ok(Some(BridgeOtioImport {
            composition: CompositionReference::new(project.id, id),
            issues: bridge_issues(imported.issues),
        }))
    }

    pub fn prepare_timeline(
        &self,
        composition: &CompositionReference,
        on_progress: Option<StreamSink<f64>>,
    ) -> Result<Option<BridgeOtioExport>, BridgeError> {
        let doc = composition.document()?;
        let comp = doc.comp(composition.id).ok_or(BridgeError::InvalidComp)?;
        let mut tell = |fraction| report_progress(&on_progress, fraction);
        let mut progress = Progress::new(&self.cancelled, &mut tell);
        let Some((data, issues)) = answer(otio::write::prepare(&doc, comp, &mut progress))? else {
            return Ok(None);
        };
        report_progress(&on_progress, 1.0);
        Ok(Some(BridgeOtioExport {
            issues: bridge_issues(issues),
            timeline: OtioTimeline { data },
        }))
    }

    pub fn write_timeline(
        &self,
        timeline: &OtioTimeline,
        path: String,
        on_progress: Option<StreamSink<f64>>,
    ) -> Result<bool, BridgeError> {
        let path = timeline_path(&path)?;
        let mut tell = |fraction| report_progress(&on_progress, fraction);
        let mut progress = Progress::new(&self.cancelled, &mut tell);
        match otio::write::save(&timeline.data, path, &mut progress) {
            Ok(()) => {
                report_progress(&on_progress, 1.0);
                Ok(true)
            }
            Err(Error::Cancelled) => Ok(false),
            Err(_) => Err(BridgeError::WriteFailed),
        }
    }
}

impl Default for OtioTransfer {
    fn default() -> Self {
        Self::new()
    }
}

fn timeline_path(path: &str) -> Result<&Path, BridgeError> {
    let path = Path::new(path);
    if path
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("otio"))
    {
        Ok(path)
    } else {
        Err(BridgeError::ReadFailed)
    }
}

fn report_progress(sink: &Option<StreamSink<f64>>, fraction: f64) {
    if let Some(sink) = sink {
        let _ = sink.add(fraction);
    }
}

fn answer<T>(result: Result<T, Error>) -> Result<Option<T>, BridgeError> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(Error::Cancelled) => Ok(None),
        Err(Error::Time(_)) => Err(BridgeError::InvalidTime),
        Err(_) => Err(BridgeError::ReadFailed),
    }
}

fn bridge_issues(issues: Issues) -> Vec<BridgeOtioIssue> {
    issues
        .into_iter()
        .map(|(kind, name)| BridgeOtioIssue {
            kind: match kind {
                Issue::Media => BridgeOtioIssueKind::Media,
                Issue::Feature => BridgeOtioIssueKind::Feature,
                Issue::Transition => BridgeOtioIssueKind::Transition,
                Issue::Settings => BridgeOtioIssueKind::Settings,
                Issue::Picture => BridgeOtioIssueKind::Picture,
                Issue::Mix => BridgeOtioIssueKind::Mix,
                Issue::Retime => BridgeOtioIssueKind::Retime,
                Issue::Placeholder => BridgeOtioIssueKind::Placeholder,
                Issue::Omitted => BridgeOtioIssueKind::Omitted,
            },
            name,
        })
        .collect()
}
