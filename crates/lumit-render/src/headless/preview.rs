use super::*;

impl HeadlessRenderer {

    /// The content-hash name of this comp frame ([`crate::cache::frame_key`]),
    /// computed from **this renderer's own** probe results so the name and the
    /// pixels can never disagree about what a source file is. The Viewer's own
    /// way of looking is folded in ([`Self::named_under_view`]), so an exposed
    /// frame is named as one rather than left nameless.
    ///
    /// A file this frame shows is probed here if nothing has asked about it
    /// yet, exactly as a render would; a caller that then renders pays for the
    /// probe only once.
    pub fn frame_key(
        &mut self,
        doc: &Arc<Document>,
        comp_id: Uuid,
        frame: u64,
        quality: Quality,
    ) -> Option<u128> {
        // A flare bake in flight used to make this answer `None` —
        // for every comp, whether or not it held a flare. A keyframed
        // aperture keeps a bake in flight for as long as it plays, so that
        // rule stopped the whole project caching. The name is taken
        // here and the frame is *checked* afterwards instead: see
        // [`Self::flare_substitutions`], which counts the frames that
        // actually drew other optics than they name, and those alone are the
        // frames nobody banks.
        self.colour.sync(doc);
        self.frame_key_presynced(doc, comp_id, frame, quality)
    }

    /// [`Self::frame_key`] through `&self`, for a caller that holds the
    /// renderer shared while it names a run of frames. The name is from when
    /// every file a comp could show was probed ahead of such a run. Files are
    /// now probed as frames first need them, so there is nothing to do ahead
    /// and the two calls answer alike.
    #[must_use]
    pub fn frame_key_presynced(
        &self,
        doc: &Arc<Document>,
        comp_id: Uuid,
        frame: u64,
        quality: Quality,
    ) -> Option<u128> {
        let comp = doc.comp(comp_id)?;
        crate::cache::frame_key(
            doc,
            comp,
            frame as usize,
            quality,
            &ProbeView {
                doc,
                probes: &self.probes,
            },
        )
        .map(|k| self.named_under_view(k))
    }

    /// Composite one interactive frame and return the display-encoded GPU
    /// texture — the shared body of both interactive entry points. The texture
    /// is at the comp's dimensions times the preview scale (`quality`'s
    /// display scale under auto resolution — see [`composite_scale`]): the
    /// composite itself runs on the smaller raster, which is where a coarser
    /// preview actually gets cheaper. The returned pair is the LOGICAL comp
    /// dims; the texture's own `width()`/`height()` are the actual ones.
    ///
    /// Its callers differ only in what they do with the texture: read it back to
    /// bytes ([`Self::render_preview`]) or copy it into a texture the frontend
    /// samples directly ([`Self::render_to_shared`]). So both show the
    /// same pixels, and both get the drag fast path.
    pub(super) fn preview_display_texture(
        &mut self,
        doc: &Arc<Document>,
        comp_id: Uuid,
        frame: u64,
        quality: Quality,
    ) -> Result<(wgpu::Texture, u32, u32), String> {
        self.preview_display_texture_fmt(doc, comp_id, frame, quality, Present::Rgba8)
    }
}
