use crate::api::BridgeError;
use lumit_core::{
    model::{Document, FootageItem, ProjectItem},
    sequence::{placement::SourceSpan, ClipSource},
    time::{FrameRate, Rational},
};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};
use uuid::Uuid;

#[derive(Default)]
pub(crate) struct Source<'a> {
    pub name: &'a str,
    pub span: SourceSpan,
    rate: Option<FrameRate>,
    #[cfg(feature = "media")]
    probe: Option<std::sync::Arc<lumit_media::probe::MediaProbe>>,
}

impl<'a> Source<'a> {
    pub fn footage(path: Option<&Path>, item: &'a FootageItem) -> Self {
        #[cfg(feature = "media")]
        if let Some(media) = crate::api::footage::FootageReference::source_at(path, item)
            .and_then(crate::probe::held_or_probed)
        {
            return Self::probed(&item.name, media);
        }
        #[cfg(not(feature = "media"))]
        let _ = path;
        Self {
            name: &item.name,
            ..Self::default()
        }
    }

    fn drawn(path: Option<&Path>, item: &'a FootageItem) -> Self {
        #[cfg(feature = "media")]
        if let Some(media) = crate::probe::drawn(path, item) {
            return Self::probed(&item.name, media);
        }
        #[cfg(not(feature = "media"))]
        let _ = path;
        Self {
            name: &item.name,
            ..Self::default()
        }
    }

    #[cfg(feature = "media")]
    pub(crate) fn probed(
        name: &'a str,
        media: std::sync::Arc<lumit_media::probe::MediaProbe>,
    ) -> Self {
        Self {
            span: crate::probe::editorial_span(&media),
            name,
            rate: media.video.as_ref().and_then(|video| {
                FrameRate::new(
                    video.fps_num.try_into().ok()?,
                    video.fps_den.try_into().ok()?,
                )
                .ok()
            }),
            probe: Some(media),
        }
    }

    pub fn read(path: Option<&Path>, doc: &'a Document, source: ClipSource) -> Self {
        match doc.item(source.id()) {
            Some(ProjectItem::Footage(item)) => Self::footage(path, item),
            Some(ProjectItem::Composition(c)) => Self {
                name: &c.name,
                span: SourceSpan::composition(c),
                rate: Some(c.frame_rate),
                #[cfg(feature = "media")]
                probe: None,
            },
            item if matches!(source, ClipSource::Solid(_) | ClipSource::Adjustment) => Self {
                name: item.map_or("", ProjectItem::name),
                span: SourceSpan::Open,
                ..Self::default()
            },
            Some(item) => Self {
                name: item.name(),
                ..Self::default()
            },
            None => Self::default(),
        }
    }

    pub fn known(&self) -> bool {
        #[cfg(feature = "media")]
        return self.probe.is_some();
        #[cfg(not(feature = "media"))]
        false
    }

    pub fn picture(&self) -> bool {
        #[cfg(feature = "media")]
        if let Some(p) = &self.probe {
            return p.has_picture();
        }
        true
    }

    pub fn sound(&self) -> bool {
        #[cfg(feature = "media")]
        if let Some(p) = &self.probe {
            return p.audio.is_some();
        }
        false
    }

    pub fn accepts_sound(&self) -> bool {
        #[cfg(feature = "media")]
        if let Some(p) = &self.probe {
            return p.audio_streams().next().is_some();
        }
        true
    }

    pub fn still(&self) -> bool {
        self.span == SourceSpan::Open
    }

    pub fn runs(&self) -> bool {
        #[cfg(feature = "media")]
        if let Some(p) = &self.probe {
            return p.runs_as_video();
        }
        false
    }

    pub fn streams(&self) -> Vec<crate::streams::Stream> {
        #[cfg(feature = "media")]
        if let Some(p) = &self.probe {
            return crate::streams::described(p);
        }
        Vec::new()
    }

    pub fn span_and_size(&self, comp: &lumit_core::model::Composition) -> (Rational, f64, f64) {
        let w = f64::from(comp.width);
        let h = f64::from(comp.height);
        #[cfg(feature = "media")]
        if let Some(p) = &self.probe {
            let end = if self.still() {
                comp.duration.0
            } else {
                let frames = self.span.duration().map_or(1, |d| {
                    comp.frame_rate
                        .nearest_frame_at(lumit_core::time::CompTime(d))
                });
                comp.frame_rate
                    .time_of_frame(frames.max(1))
                    .map(|t| t.0)
                    .unwrap_or(comp.duration.0)
            };
            let (w, h) = match &p.video {
                Some(v) if v.width > 0 && v.height > 0 => (f64::from(v.width), f64::from(v.height)),
                _ => (w, h),
            };
            return (end, w, h);
        }
        (comp.duration.0, w, h)
    }

    pub fn every_frame_speed(&self, composition: FrameRate) -> Option<f64> {
        let source = self.rate?.fps();
        let fps = composition.fps();
        (source > fps * 1.005).then_some(100. * fps / source)
    }
}

pub(crate) fn edit_span(
    project: &std::sync::RwLock<crate::api::state::LumitBridgeState>,
    base: Option<&std::sync::Arc<Document>>,
    source: ClipSource,
) -> Result<SourceSpan, BridgeError> {
    let state = project.read().map_err(|_| BridgeError::ReadFailed)?;
    let doc = base.cloned().unwrap_or_else(|| state.store.snapshot());
    let file = state.path.clone();
    drop(state);
    Ok(Source::read(file.as_deref(), &doc, source).span)
}

pub(crate) struct Sources<'a> {
    file: Option<PathBuf>,
    drawn: bool,
    seen: BTreeMap<Uuid, Source<'a>>,
}

impl<'a> Sources<'a> {
    pub fn new(file: Option<PathBuf>) -> Self {
        Self {
            file,
            drawn: false,
            seen: BTreeMap::new(),
        }
    }

    pub fn drawn(file: Option<PathBuf>) -> Self {
        Self {
            drawn: true,
            ..Self::new(file)
        }
    }

    pub fn rates(&self) -> impl Iterator<Item = (Uuid, FrameRate)> + '_ {
        self.seen
            .iter()
            .filter_map(|(&id, item)| Some((id, item.rate?)))
    }

    pub fn get(&mut self, doc: &'a Document, source: ClipSource) -> &Source<'a> {
        self.seen
            .entry(source.id())
            .or_insert_with(|| match doc.item(source.id()) {
                Some(ProjectItem::Footage(item)) if self.drawn => {
                    Source::drawn(self.file.as_deref(), item)
                }
                _ => Source::read(self.file.as_deref(), doc, source),
            })
    }
}

pub(crate) fn picture_size(
    project: Uuid,
    doc: &Document,
    comp: &lumit_core::model::Composition,
    item: Uuid,
) -> Result<(u32, u32), BridgeError> {
    match doc.item(item) {
        Some(ProjectItem::Composition(c)) => Ok((c.width, c.height)),
        Some(ProjectItem::Footage(footage)) => {
            let holder = crate::api::composition::CompositionReference::new(project, comp.id);
            let state = holder.project()?;
            let state = state.read().map_err(|_| BridgeError::ReadFailed)?;
            let file = state.path.clone();
            drop(state);
            let (_, w, h) = Source::footage(file.as_deref(), footage).span_and_size(comp);
            Ok((w.round().max(0.0) as u32, h.round().max(0.0) as u32))
        }
        _ => Ok((0, 0)),
    }
}
