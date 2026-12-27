use super::*;

impl MediaLuma {
    #[must_use]
    pub fn open(path: &lumit_media::sequence::MediaSource) -> Option<Self> {
        let video = lumit_media::probe::probe(path).ok()?.video?;
        let index = crate::media_index::load_or_build_index(path).ok()?;
        let frames = index.frame_count();
        let decoder = lumit_media::decode::VideoDecoder::open(path, index).ok()?;
        Some(MediaLuma {
            decoder,
            frames,
            width: video.width,
            height: video.height,
            fps: video.fps(),
        })
    }
}

impl LumaFrames for MediaLuma {
    fn info(&self) -> (usize, u32, u32, f64) {
        (self.frames, self.width, self.height, self.fps)
    }

    fn luma(&mut self, n: usize) -> Option<Vec<f32>> {
        let frame = self.decoder.frame_luma(n).ok()?;
        (frame.width == self.width && frame.height == self.height).then_some(frame.luma)
    }
}

const ANALYSIS_MAX_EDGE: u32 = 960;

pub(super) fn analysis_scale(comp: &Composition) -> f64 {
    let long = comp.width.max(comp.height).max(1);
    (f64::from(ANALYSIS_MAX_EDGE) / f64::from(long)).min(1.0)
}
impl CompLuma {
    #[must_use]
    pub fn open(doc: Arc<Document>, comp_id: Uuid) -> Option<Self> {
        let scale = analysis_scale(doc.comp(comp_id)?);
        #[allow(clippy::cast_possible_truncation)]
        let scale = scale as f32;
        Self::open_at(doc, comp_id, scale)
    }

    #[must_use]
    pub fn open_at(doc: Arc<Document>, comp_id: Uuid, scale: f32) -> Option<Self> {
        let comp = doc.comp(comp_id)?;
        let fps = comp.frame_rate.fps();
        let frames = comp
            .frame_rate
            .frame_at(lumit_core::time::CompTime(comp.duration.0));
        let frames = usize::try_from(frames).ok()?;
        let (width, height) = lumit_gpu::composite::scaled_size(comp.width, comp.height, scale);
        let renderer = crate::headless::HeadlessRenderer::new().ok()?;
        Some(CompLuma {
            renderer,
            doc,
            comp: comp_id,
            frames,
            width,
            height,
            fps,
            scale,
        })
    }
}

impl LumaFrames for CompLuma {
    fn info(&self) -> (usize, u32, u32, f64) {
        (self.frames, self.width, self.height, self.fps)
    }

    fn luma(&mut self, n: usize) -> Option<Vec<f32>> {
        let frame = u64::try_from(n).ok()?;
        let (rgba, w, h) = self
            .renderer
            .render_rgba(&self.doc, self.comp, frame, self.scale)
            .ok()?;
        if (w, h) != (self.width, self.height) {
            return None;
        }
        Some(
            rgba.chunks_exact(4)
                .map(|px| {
                    (0.2126 * f32::from(px[0])
                        + 0.7152 * f32::from(px[1])
                        + 0.0722 * f32::from(px[2]))
                        / 255.0
                })
                .collect(),
        )
    }

    fn analysis_scale(&self) -> f64 {
        f64::from(self.scale)
    }
}

impl crate::frames::RotoFrames for CompLuma {
    fn info(&self) -> (usize, u32, u32, f64) {
        (self.frames, self.width, self.height, self.fps)
    }

    fn rgba(&mut self, n: usize) -> Option<Vec<u8>> {
        let frame = u64::try_from(n).ok()?;
        let (rgba, w, h) = self
            .renderer
            .render_rgba(&self.doc, self.comp, frame, self.scale)
            .ok()?;
        ((w, h) == (self.width, self.height)).then_some(rgba)
    }
}
