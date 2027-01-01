use super::{FootageReference, WaveformSource};
use crate::api::layer::BridgeAudioPeaks;
use crate::api::BridgeError;
#[cfg(all(feature = "media", not(target_arch = "wasm32")))]
use crate::source_analysis::{request, Lane};
#[cfg(feature = "media")]
use crate::timeline_cache::Generation;
use flutter_rust_bridge::frb;
#[cfg(feature = "media")]
use std::sync::Arc;

#[frb(non_opaque)]
pub struct BridgeWaveformWindow {
    pub first: u32,
    pub last: u32,
    pub source: WaveformSource,
}

#[frb(non_opaque)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BridgeAnalysisStatus {
    Ready,
    Pending,
    Silent,
    Offline,
    Failed,
    Retired,
}

#[frb(opaque)]
pub struct TimelineSource {
    #[cfg(feature = "media")]
    data: Arc<Source>,
}

#[cfg(feature = "media")]
struct Source {
    src: lumit_media::sequence::MediaSource,
    key: String,
    epoch: Generation,
    #[cfg(not(target_arch = "wasm32"))]
    readers: std::sync::Weak<crate::wave_tiles::Readers>,
    cancelled: std::sync::atomic::AtomicBool,
}

#[cfg(feature = "media")]
impl Source {
    fn check(&self) -> Result<(), BridgeAnalysisStatus> {
        if self.cancelled.load(std::sync::atomic::Ordering::Acquire) || !self.epoch.valid() {
            return Err(BridgeAnalysisStatus::Retired);
        }
        #[cfg(not(target_arch = "wasm32"))]
        if self.readers.strong_count() == 0 {
            return Err(BridgeAnalysisStatus::Retired);
        }
        if self.src.stamp != self.src.refresh_stamp() {
            return Err(BridgeAnalysisStatus::Retired);
        }
        Ok(())
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn sound(
        &self,
        streams: &[u32],
    ) -> Result<lumit_media::audio::SoundSource, BridgeAnalysisStatus> {
        self.check()?;
        Ok(lumit_media::audio::SoundSource::streams_of(
            self.src.path.clone(),
            streams,
        ))
    }
}

impl FootageReference {
    pub fn timeline_source(
        &self,
    ) -> Result<(BridgeAnalysisStatus, String, Option<TimelineSource>), BridgeError> {
        #[cfg(feature = "media")]
        {
            let epoch = Generation::now();
            if !epoch.valid() {
                return Ok((BridgeAnalysisStatus::Pending, String::new(), None));
            }
            let project = self.project()?;
            let state = project.read().map_err(|_| BridgeError::ReadFailed)?;
            let doc = state.store.snapshot();
            let src = match doc.item(self.id) {
                Some(lumit_core::model::ProjectItem::Footage(item)) => {
                    Self::resolve_source(&state, item)
                }
                _ => None,
            };
            #[cfg(not(target_arch = "wasm32"))]
            let readers = Arc::downgrade(&state.media.readers);
            drop(state);
            if let Some(src) = src {
                let mut src = src;
                src.stamp = src.refresh_stamp();
                #[cfg(not(target_arch = "wasm32"))]
                if src.stamp.is_none() {
                    return Ok((BridgeAnalysisStatus::Offline, String::new(), None));
                }
                let key = crate::color_index::identity(&src);
                let version = format!("{key}-{}", epoch.number());
                let data = Arc::new(Source {
                    src,
                    key,
                    epoch,
                    cancelled: Default::default(),
                    #[cfg(not(target_arch = "wasm32"))]
                    readers,
                });
                return Ok((
                    BridgeAnalysisStatus::Ready,
                    version,
                    Some(TimelineSource { data }),
                ));
            }
        }
        Ok((BridgeAnalysisStatus::Offline, String::new(), None))
    }
}

impl TimelineSource {
    #[frb(sync)]
    pub fn retire(&self) {
        #[cfg(feature = "media")]
        self.data
            .cancelled
            .store(true, std::sync::atomic::Ordering::Release);
    }

    pub async fn color_strip_info(&self) -> (BridgeAnalysisStatus, Option<(f64, u32)>) {
        #[cfg(feature = "media")]
        {
            let data = self.data.clone();
            let epoch = data.epoch;
            let info = move || {
                data.check()?;
                let info = crate::color_index::info(&data.src, epoch);
                data.check()?;
                Ok(info.map(|(_, rate, frames)| (rate, frames)))
            };
            #[cfg(not(target_arch = "wasm32"))]
            let result = request(Lane::Picture, epoch, false, move |_| info()).await;
            #[cfg(target_arch = "wasm32")]
            let result = info();
            match result {
                Ok(value) => (BridgeAnalysisStatus::Ready, value),
                Err(why) => (why, None),
            }
        }
        #[cfg(not(feature = "media"))]
        (BridgeAnalysisStatus::Offline, None)
    }

    pub async fn color_strip_run(
        &self,
        page: u32,
        pages: i32,
        background: bool,
    ) -> (BridgeAnalysisStatus, Vec<u32>, bool) {
        #[cfg(feature = "media")]
        {
            let data = self.data.clone();
            #[cfg(not(target_arch = "wasm32"))]
            let result = request(Lane::Picture, data.epoch, background, move |decoder| {
                data.check()?;
                let result = decoder.read(data.src.clone(), data.epoch, &data.key, page, pages);
                data.check()?;
                result.ok_or(BridgeAnalysisStatus::Failed)
            })
            .await;
            #[cfg(target_arch = "wasm32")]
            let result = {
                let _ = background;
                crate::color_index::read(data.src.clone(), data.key.clone(), page, pages)
                    .ok_or(BridgeAnalysisStatus::Failed)
            };
            match result {
                Ok((colors, built)) => (BridgeAnalysisStatus::Ready, colors, built),
                Err(why) => (why, Vec::new(), false),
            }
        }
        #[cfg(not(feature = "media"))]
        {
            let _ = (page, pages, background);
            (BridgeAnalysisStatus::Offline, Vec::new(), false)
        }
    }

    pub async fn open_waveform_source(
        &self,
        first: u32,
        last: u32,
        streams: Vec<u32>,
        multiwave: bool,
    ) -> (BridgeAnalysisStatus, Option<BridgeWaveformWindow>) {
        #[cfg(all(feature = "media", not(target_arch = "wasm32")))]
        {
            let source = self.data.clone();
            let result = request(Lane::Sound, source.epoch, false, move |_| {
                let sound = source.sound(&streams)?;
                let range = crate::wave_tiles::SourceRange::open(
                    &sound,
                    first,
                    last,
                    multiwave,
                    source.epoch,
                );
                source.check()?;
                Ok(range.map(|data| {
                    let (first, last) = data.coverage(first, last);
                    BridgeWaveformWindow {
                        first,
                        last,
                        source: WaveformSource { data },
                    }
                }))
            })
            .await;
            match result {
                Ok(value) => (BridgeAnalysisStatus::Ready, value),
                Err(why) => (why, None),
            }
        }
        #[cfg(not(all(feature = "media", not(target_arch = "wasm32"))))]
        {
            let _ = (first, last, streams, multiwave);
            (BridgeAnalysisStatus::Offline, None)
        }
    }

    pub async fn cached_waveform_run(
        &self,
        page: u32,
        pages: u32,
        streams: Vec<u32>,
        multiwave: bool,
        background: bool,
    ) -> (BridgeAnalysisStatus, u32, Vec<u8>) {
        #[cfg(all(feature = "media", not(target_arch = "wasm32")))]
        {
            let data = self.data.clone();
            let result = request(Lane::Sound, data.epoch, background, move |_| {
                let sound = data.sound(&streams)?;
                let run = crate::wave_tiles::cached_run(
                    &sound,
                    page,
                    pages.min(256),
                    multiwave,
                    background,
                );
                data.check()?;
                Ok(run)
            })
            .await;
            match result {
                Ok((count, bytes)) => (BridgeAnalysisStatus::Ready, count, bytes),
                Err(why) => (why, 0, Vec::new()),
            }
        }
        #[cfg(not(all(feature = "media", not(target_arch = "wasm32"))))]
        {
            let _ = (page, pages, streams, multiwave, background);
            (BridgeAnalysisStatus::Offline, 0, Vec::new())
        }
    }

    pub async fn waveform_page(
        &self,
        page: u32,
        samples: bool,
        streams: Vec<u32>,
        multiwave: bool,
        background: bool,
    ) -> (BridgeAnalysisStatus, Option<BridgeAudioPeaks>, bool) {
        #[cfg(all(feature = "media", not(target_arch = "wasm32")))]
        {
            let data = self.data.clone();
            let result = request(Lane::Sound, data.epoch, background, move |_| {
                let sound = data.sound(&streams)?;
                let readers = data
                    .readers
                    .upgrade()
                    .ok_or(BridgeAnalysisStatus::Retired)?;
                let width = if samples { 1 } else { 64 };
                let span = f64::from(width * 2048) / f64::from(crate::peaks::PEAK_RATE);
                let start = f64::from(page) * span;
                let mut built = false;
                if let Some(peaks) = readers.read_source(
                    &sound,
                    crate::wave_tiles::Query {
                        range: start..start + span,
                        buckets: 2048,
                        stereo: true,
                        multiwave,
                    },
                    |t| t,
                    data.epoch,
                    &mut built,
                ) {
                    data.check()?;
                    return Ok((peaks, built));
                }
                data.check()?;
                if crate::probe::ensure_probed(&data.src).is_some_and(|probe| probe.audio.is_none())
                {
                    Err(BridgeAnalysisStatus::Silent)
                } else {
                    Err(BridgeAnalysisStatus::Failed)
                }
            })
            .await;
            match result {
                Ok((peaks, built)) => (BridgeAnalysisStatus::Ready, Some(peaks), built),
                Err(why) => (why, None, false),
            }
        }
        #[cfg(not(all(feature = "media", not(target_arch = "wasm32"))))]
        {
            let _ = (page, samples, streams, multiwave, background);
            (BridgeAnalysisStatus::Offline, None, false)
        }
    }
}
