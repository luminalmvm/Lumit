use super::*;

impl FootageReference {
    #[cfg(not(feature = "media"))]
    pub fn thumbnail(
        &self,
        max_edge: u32,
        frame: i64,
    ) -> Result<Option<BridgeRenderedFrame>, BridgeError> {
        let _ = (max_edge, frame);
        Ok(None)
    }

    #[cfg(feature = "media")]
    pub fn thumbnail(
        &self,
        max_edge: u32,
        frame: i64,
    ) -> Result<Option<BridgeRenderedFrame>, BridgeError> {
        let project = self.project()?;

        let (src, cached) = {
            let proj = project.read().map_err(|_| BridgeError::ReadFailed)?;
            let doc = proj.store.snapshot();
            let Some(lumit_core::model::ProjectItem::Footage(footage)) = doc.item(self.id) else {
                return Ok(None);
            };
            let Some(src) = Self::resolve_source(&proj, footage) else {
                return Ok(None);
            };
            let cached = crate::media::thumb_cached(&proj.media, self.id, &src, max_edge, frame);
            (src, cached)
        };

        let thumb = match cached {
            Some(hit) => hit,
            None => {
                let Some(decoded) = crate::media::thumb_decode(&src, max_edge, frame) else {
                    return Ok(None);
                };
                if let Ok(mut proj) = project.write() {
                    crate::media::thumb_store(
                        &mut proj.media,
                        self.id,
                        &src,
                        max_edge,
                        frame,
                        &decoded,
                    );
                }
                decoded
            }
        };

        let (width, height, rgba) = thumb;
        Ok(Some(BridgeRenderedFrame {
            frame: frame.max(0).unsigned_abs(),
            width,
            height,
            rgba,
        }))
    }

    #[frb(sync)]
    pub fn preview_audio(
        &self,
        arrival: Option<crate::api::streams::BridgeStreamsArrival>,
    ) -> Result<bool, BridgeError> {
        self.preview_audio_from(0.0, arrival)
    }

    #[cfg(not(feature = "media"))]
    #[frb(sync)]
    pub fn preview_audio_from(
        &self,
        start_seconds: f64,
        arrival: Option<crate::api::streams::BridgeStreamsArrival>,
    ) -> Result<bool, BridgeError> {
        let _ = (start_seconds, arrival);
        Ok(false)
    }

    #[cfg(feature = "media")]
    #[frb(sync)]
    pub fn preview_audio_from(
        &self,
        start_seconds: f64,
        arrival: Option<crate::api::streams::BridgeStreamsArrival>,
    ) -> Result<bool, BridgeError> {
        let project = self.project()?;
        let proj = project.read().map_err(|_| BridgeError::ReadFailed)?;
        let doc = proj.store.snapshot();
        let Some(lumit_core::model::ProjectItem::Footage(footage)) = doc.item(self.id) else {
            return Err(BridgeError::InvalidItem);
        };
        let Some(src) = Self::resolve_source(&proj, footage) else {
            return Ok(false);
        };

        let arrival = arrival.unwrap_or(crate::api::streams::BridgeStreamsArrival::First);
        let count = crate::streams::of_item(&proj, footage).len();
        let places: Vec<u32> = arrival
            .sounds(count)
            .iter()
            .flat_map(|plays| plays.places().to_vec())
            .collect();
        let sound = lumit_media::audio::SoundSource::streams_of(src.path, &places);

        drop(proj);
        crate::audio::preview::preview(self.id, sound, start_seconds);
        Ok(true)
    }
}
