use super::*;

impl MediaLuma {
    /// Open `path` for tracking. Costs a frame-index build the first time the
    /// file is seen, which is why this is called on the analysis thread.
    #[must_use]
    pub fn open(path: &lumit_media::sequence::MediaSource) -> Option<Self> {
        let video = crate::media_index::probe(path).ok()?.video?;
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
        // A frame that decodes at a different size from the one probed would
        // end the tracker's run with a size error; ending here instead says the
        // same thing without turning a readable clip into a failure.
        (frame.width == self.width && frame.height == self.height).then_some(frame.luma)
    }
}

/// The longest edge an analysis render is allowed.
///
/// A nested comp has no "source raster" to be unscaled at (§5b's fifth
/// deviation, which is about a *file*): its size is whatever the comp is, and a
/// UHD comp analysed at its own size would render eight million pixels a frame
/// for hundreds of frames to follow a few hundred specks. 960 keeps a
/// half-decent feature scale — the tracker's windows are a dozen pixels across,
/// and a speck a lens can resolve survives a halving — while capping the render
/// bill at roughly a 720p frame. The solve comes back in analysis pixels and is
/// scaled to comp pixels before it is published ([`rescale`]), so nothing
/// downstream can tell what raster it was measured at.
const ANALYSIS_MAX_EDGE: u32 = 960;

/// The render scale one comp is analysed at: 1 for anything already small
/// enough, and otherwise whatever brings its long edge to
/// [`ANALYSIS_MAX_EDGE`].
pub(super) fn analysis_scale(comp: &Composition) -> f64 {
    let long = comp.width.max(comp.height).max(1);
    (f64::from(ANALYSIS_MAX_EDGE) / f64::from(long)).min(1.0)
}
impl CompLuma {
    /// Open `comp` of `doc` for tracking, or `None` when the comp is gone, has
    /// no frames, or this machine has no graphics adapter to render with.
    #[must_use]
    pub fn open(doc: Arc<Document>, comp_id: Uuid) -> Option<Self> {
        let scale = analysis_scale(doc.comp(comp_id)?);
        #[allow(clippy::cast_possible_truncation)]
        let scale = scale as f32;
        Self::open_at(doc, comp_id, scale)
    }

    /// [`Self::open`] at a render scale the caller chooses. One is the comp's
    /// own raster, which is what an answer kept in the layer's own pixels has
    /// to be measured at: a matte, a plane, a point.
    #[must_use]
    pub fn open_at(doc: Arc<Document>, comp_id: Uuid, scale: f32) -> Option<Self> {
        let comp = doc.comp(comp_id)?;
        let fps = comp.frame_rate.fps();
        let frames = comp
            .frame_rate
            .frame_at(lumit_core::time::CompTime(comp.duration.0));
        let frames = usize::try_from(frames).ok()?;
        // The size the renderer will actually hand back, from the renderer's own
        // rounding rather than a second copy of it.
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
        // Rec.709 luma off the display-encoded bytes. Which weighting, and
        // whether the bytes are encoded, does not matter to the tracker: it
        // verifies patches by normalised correlation, which is blind to gain
        // and lift, and every frame is converted the same way.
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

/// The same rendered frames with their colour kept, for the analyses that read
/// a picture rather than follow its specks: the planes tier and the Roto brush
/// on a Precomp layer.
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
