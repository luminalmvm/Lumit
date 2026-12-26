use super::*;
use std::path::PathBuf;

#[frb(non_opaque)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BridgeRecordingError {
    NoDevice,
    Busy,
    Device,
    File,
    Empty,
    Target,
    Unsupported,
}

#[cfg(all(feature = "media", not(target_arch = "wasm32")))]
impl From<lumit_audio::recording::CaptureError> for BridgeRecordingError {
    fn from(error: lumit_audio::recording::CaptureError) -> Self {
        use lumit_audio::recording::CaptureError;
        match error {
            CaptureError::NoDevice => Self::NoDevice,
            CaptureError::Busy => Self::Busy,
            CaptureError::Device => Self::Device,
            CaptureError::File => Self::File,
            CaptureError::Empty => Self::Empty,
        }
    }
}

#[frb(opaque)]
pub struct CutRecording {
    #[cfg(all(feature = "media", not(target_arch = "wasm32")))]
    capture: Mutex<Option<lumit_audio::recording::Capture>>,
    #[cfg(all(feature = "media", not(target_arch = "wasm32")))]
    alignment: Alignment,
    path: PathBuf,
}

#[frb(non_opaque)]
pub struct BridgeRecordingMeter {
    pub frames: i64,
    pub rate: u32,
    pub level: f32,
    pub interrupted: bool,
}

#[frb(opaque)]
pub struct RecordedAudio {
    item: FootageItem,
    start: Option<Rational>,
    frames: i64,
    rate: u32,
    interrupted: bool,
}

#[frb(non_opaque)]
pub struct BridgeRecordingPlacement {
    pub layer: LayerReference,
    pub different_layer: bool,
    pub interrupted: bool,
    pub end_frame: i64,
}

impl CutRecording {
    #[frb(sync)]
    pub fn file_path(&self) -> String {
        self.path.to_string_lossy().into_owned()
    }

    #[frb(sync)]
    pub fn meter(&self) -> Option<BridgeRecordingMeter> {
        #[cfg(all(feature = "media", not(target_arch = "wasm32")))]
        {
            let capture = self.capture.lock().ok()?;
            let capture = capture.as_ref()?;
            self.alignment.observe(capture);
            Some(BridgeRecordingMeter {
                frames: i64::try_from(capture.frames()).ok()?,
                rate: capture.rate(),
                level: capture.level(),
                interrupted: capture.interrupted(),
            })
        }
        #[cfg(not(all(feature = "media", not(target_arch = "wasm32"))))]
        None
    }

    pub fn finish(&self) -> Result<RecordedAudio, BridgeRecordingError> {
        #[cfg(all(feature = "media", not(target_arch = "wasm32")))]
        {
            let capture = self
                .capture
                .lock()
                .map_err(|_| BridgeRecordingError::Device)?
                .take()
                .ok_or(BridgeRecordingError::Empty)?;
            self.alignment.observe(&capture);
            let take = capture.finish()?;
            Ok(RecordedAudio {
                item: ProjectReference::footage_from_disk(&self.file_path())
                    .map_err(|_| BridgeRecordingError::File)?,
                start: self.alignment.start.get().copied(),
                frames: i64::try_from(take.frames).map_err(|_| BridgeRecordingError::File)?,
                rate: take.rate,
                interrupted: take.interrupted,
            })
        }
        #[cfg(not(all(feature = "media", not(target_arch = "wasm32"))))]
        Err(BridgeRecordingError::Unsupported)
    }
}

pub fn audio_input_devices() -> Vec<String> {
    #[cfg(all(feature = "media", not(target_arch = "wasm32")))]
    return lumit_audio::recording::input_devices();
    #[cfg(not(all(feature = "media", not(target_arch = "wasm32"))))]
    Vec::new()
}

impl CompositionReference {
    pub fn start_cut_recording(
        &self,
        target: LayerReference,
        device: Option<String>,
    ) -> Result<CutRecording, BridgeRecordingError> {
        #[cfg(all(feature = "media", not(target_arch = "wasm32")))]
        {
            if target.project_id() != self.project_id() || target.comp_id() != self.id() {
                return Err(BridgeRecordingError::Target);
            }
            let layer = target.item().map_err(|_| BridgeRecordingError::Target)?;
            if !layer.audio_only
                || layer.switches.locked
                || !matches!(layer.kind, LayerKind::Sequence { .. })
            {
                return Err(BridgeRecordingError::Target);
            }
            let project = self.project().map_err(|_| BridgeRecordingError::Target)?;
            let (path, id) = {
                let state = project.read().map_err(|_| BridgeRecordingError::Target)?;
                (state.path.clone(), state.store.snapshot().id)
            };
            let directory = path
                .as_deref()
                .and_then(|path| {
                    let mut name = path.file_stem()?.to_os_string();
                    name.push(".recordings");
                    Some(path.parent()?.join(name))
                })
                .or_else(|| lumit_project::recordings_dir().map(|dir| dir.join(id.to_string())))
                .ok_or(BridgeRecordingError::File)?;
            std::fs::create_dir_all(&directory).map_err(|_| BridgeRecordingError::File)?;
            let path = directory.join(format!("{}.wav", Uuid::now_v7()));
            let capture = lumit_audio::recording::Capture::start(path.clone(), device)?;
            Ok(CutRecording {
                path,
                capture: Mutex::new(Some(capture)),
                alignment: Alignment {
                    doc: id,
                    comp: self.id(),
                    armed: lumit_audio::transport::now(),
                    start: Default::default(),
                },
            })
        }
        #[cfg(not(all(feature = "media", not(target_arch = "wasm32"))))]
        {
            let _ = (target, device);
            Err(BridgeRecordingError::Unsupported)
        }
    }

    #[frb(sync)]
    pub fn cut_place_recording(
        &self,
        take: &RecordedAudio,
        target: LayerReference,
        at_frame: i64,
        name: String,
    ) -> Result<BridgeRecordingPlacement, BridgeError> {
        if target.project_id() != self.project_id() || target.comp_id() != self.id() {
            return Err(BridgeError::InvalidLayer);
        }
        if take.frames <= 0 {
            return Err(BridgeError::InvalidTime);
        }
        let mut edit = Edit::open(self).map_err(|_| BridgeError::InvalidComp)?;
        let at = edit
            .time(at_frame.max(0))
            .map_err(|_| BridgeError::InvalidTime)?;
        let rate = i64::from(take.rate);
        let (at, from) = take_origin(at, take.start, rate, take.frames)?;
        let out = Rational::new(take.frames, rate).map_err(|_| BridgeError::InvalidTime)?;
        let length = out
            .checked_sub(from)
            .map_err(|_| BridgeError::InvalidTime)?;
        let end = at
            .checked_add(length)
            .map_err(|_| BridgeError::InvalidTime)?;
        let end_frame = edit.frame_up(end).map_err(|_| BridgeError::InvalidTime)?;
        let clocks = GroupClocks::new(&edit.comp);
        let row = edit
            .row_of(target.id())
            .filter(|&r| {
                let row = &edit.rows[r];
                let Ok(start) = edit.on_clock(&clocks, None, row.id, at) else {
                    return false;
                };
                let Ok(until) = start.checked_add(length) else {
                    return false;
                };
                row.audio_only
                    && !row.locked
                    && !row.clips.iter().any(|clip| covers(clip, start, until))
            })
            .or_else(|| edit.sound_landing(None, at, end, false, &[]))
            .unwrap_or_else(|| {
                edit.add_row(
                    None,
                    true,
                    f64::from(edit.comp.width),
                    f64::from(edit.comp.height),
                )
            });
        let at = edit
            .on_clock(&GroupClocks::new(&edit.comp), None, edit.rows[row].id, at)
            .map_err(|_| BridgeError::InvalidTime)?;
        let doc = self.document()?;
        if doc.item(take.item.id).is_some() {
            return Err(BridgeError::InvalidItem);
        }
        let mut item = take.item.clone();
        let prefix = format!("{name} ");
        let next = doc
            .items
            .iter()
            .filter_map(|item| item.name().strip_prefix(&prefix)?.parse::<u64>().ok())
            .max()
            .unwrap_or(0)
            .saturating_add(1);
        item.name = format!("{prefix}{next}");
        let source = ClipSource::Footage(item.id);
        edit.first.push(Op::AddItem {
            index: doc.items.len(),
            item: Box::new(ProjectItem::Footage(item)),
        });
        edit.rows[row]
            .clips
            .push(Clip::new(source, from, out, at, length));
        let layer = LayerReference::new(self.project_id(), self.id(), edit.rows[row].id);
        edit.commit().map_err(|error| match error {
            Stop::Failed(error) => error,
            Stop::Refused(_) | Stop::Locked(_) => BridgeError::InvalidTime,
        })?;
        Ok(BridgeRecordingPlacement {
            layer: layer.clone(),
            different_layer: layer.id() != target.id(),
            interrupted: take.interrupted,
            end_frame,
        })
    }
}

#[cfg(all(feature = "media", not(target_arch = "wasm32")))]
struct Alignment {
    doc: Uuid,
    comp: Uuid,
    armed: u64,
    start: std::sync::OnceLock<Rational>,
}

#[cfg(all(feature = "media", not(target_arch = "wasm32")))]
impl Alignment {
    fn observe(&self, capture: &lumit_audio::recording::Capture) {
        if self.start.get().is_some() {
            return;
        }
        let Some(first) = capture.first_sample() else {
            return;
        };
        if let Some(start) = crate::audio::transport::for_mix(self.doc, self.comp)
            .and_then(|clock| clock.recording(self.armed, first))
        {
            let _ = self.start.set(start);
        }
    }
}

fn take_origin(
    at: Rational,
    first: Option<Rational>,
    rate: i64,
    frames: i64,
) -> Result<(Rational, Rational), BridgeError> {
    let Some(first) = first else {
        return Ok((at, Rational::ZERO));
    };
    let dt = at
        .checked_sub(first)
        .map_err(|_| BridgeError::InvalidTime)?;
    let num = i128::from(dt.num()) * i128::from(rate);
    let den = i128::from(dt.den());
    let samples = (num.abs() + den / 2) / den;
    if samples >= i128::from(frames) && num >= 0 {
        return Ok((at, Rational::ZERO));
    }
    let offset =
        Rational::from_i128(samples, i128::from(rate)).map_err(|_| BridgeError::InvalidTime)?;
    if num < 0 {
        Ok((
            at.checked_add(offset)
                .map_err(|_| BridgeError::InvalidTime)?,
            Rational::ZERO,
        ))
    } else {
        Ok((at, offset))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_recorded_take_keeps_its_clock_and_never_overwrites_another_clip(
    ) -> Result<(), Box<dyn std::error::Error>> {
        let project = crate::api::state::LumitBridgeState::new_project(None)?;
        let comp = project.new_composition("Edit".into(), None)?;
        let target = comp.add_empty_audio_layer(None)?;
        let recording = |frames, start| {
            Ok::<_, BridgeError>(RecordedAudio {
                start,
                item: ProjectReference::footage_from_disk("unused recording.wav")?,
                frames,
                rate: 48000,
                interrupted: false,
            })
        };
        let at = comp.composition()?.frame_rate.time_of_frame(4)?.0;
        let first = recording(48_001, at.checked_sub(Rational::new(17, 48000)?).ok())?;
        let action = comp.cut_place_recording(&first, target.clone(), 4, "Recording".into())?;
        assert_eq!(action.layer.id(), target.id());
        let clip = match target.item()?.kind {
            LayerKind::Sequence { clips } => clips[0].clone(),
            _ => return Err("expected sequence".into()),
        };
        assert_eq!(clip.source_in, Rational::new(17, 48_000)?);
        assert_eq!(clip.source_out, Rational::new(48_001, 48_000)?);
        assert_eq!(
            clip.place_start,
            comp.composition()?.frame_rate.time_of_frame(4)?.0
        );
        let second = recording(36_000, None)?;
        let placed = comp.cut_place_recording(&second, target.clone(), 5, "Recording".into())?;
        assert!(placed.different_layer);
        assert_eq!(target.get_clips()?.len(), 1);
        assert!(comp.document()?.item(second.item.id).is_some());
        project.undo()?;
        assert!(comp.document()?.item(second.item.id).is_none());
        assert_eq!(comp.get_layers()?.len(), 1);
        assert_eq!(target.get_clips()?[0].id, clip.id);
        Ok(())
    }
}
