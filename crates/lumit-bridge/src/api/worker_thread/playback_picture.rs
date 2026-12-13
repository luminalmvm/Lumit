use super::*;
use lumit_render::headless::PreparedFrame;

pub(super) struct PlaybackPicture {
    prepared: PreparedFrame,
    #[cfg(all(any(windows, target_os = "linux"), feature = "desktop-vulkan"))]
    staged: Option<lumit_render::vulkan_viewer::StagedFrame>,
}

impl PlaybackPicture {
    pub(super) fn new(
        _renderer: &mut HeadlessRenderer,
        prepared: PreparedFrame,
        _view: u32,
    ) -> Self {
        #[cfg(all(any(windows, target_os = "linux"), feature = "desktop-vulkan"))]
        let staged = if legacy_present() {
            None
        } else {
            _renderer.stage_vulkan(&prepared, _view).ok()
        };
        Self {
            prepared,
            #[cfg(all(any(windows, target_os = "linux"), feature = "desktop-vulkan"))]
            staged,
        }
    }

    pub(super) fn is_ready(&self) -> bool {
        #[cfg(all(any(windows, target_os = "linux"), feature = "desktop-vulkan"))]
        return self.staged.as_ref().is_none_or(|frame| frame.is_ready());
        #[cfg(not(all(any(windows, target_os = "linux"), feature = "desktop-vulkan")))]
        true
    }

    pub(super) fn present(
        self,
        renderer: &mut HeadlessRenderer,
        frame: u64,
        stream: &mut WorkerResponseStream,
        view: u32,
    ) {
        let prepared = &self.prepared;
        #[cfg(all(any(windows, target_os = "linux"), feature = "desktop-vulkan"))]
        let staged = self.staged.map(|staged| {
            let handle = renderer.show_vulkan(staged, view)?;
            let (width, height) = prepared.size();
            Ok(lumit_render::headless::SharedFrameInfo {
                handle,
                width,
                height,
                format: "Vulkan",
            })
        });
        #[cfg(any(
            all(target_os = "macos", feature = "shared-texture-macos"),
            target_arch = "wasm32"
        ))]
        let staged = None;
        #[cfg(any(
            all(any(windows, target_os = "linux"), feature = "desktop-vulkan"),
            all(target_os = "macos", feature = "shared-texture-macos"),
            target_arch = "wasm32"
        ))]
        match staged.unwrap_or_else(|| renderer.present_prepared(prepared, view)) {
            Ok(shared) => {
                _ = stream.add(WorkerResponse::RenderedSharedTexture(
                    BridgeSharedFrameInfo {
                        handle: shared.handle,
                        frame,
                        width: shared.width,
                        height: shared.height,
                        tier: crate::realtime::tier(),
                        view,
                        reach: prepared.reach().map(|r| r.rect.map(f64::from)),
                        reach_at_limit: prepared.reach().is_some_and(|r| r.at_limit),
                        cut: prepared.cut(),
                    },
                ));
            }
            Err(err) => note!("Shared-texture present failed, dropping frame: {err}"),
        }

        #[cfg(all(
            target_os = "linux",
            feature = "shared-texture-linux",
            not(feature = "desktop-vulkan")
        ))]
        match renderer.present_prepared_dmabuf(prepared, view) {
            Ok(shared) => {
                _ = stream.add(WorkerResponse::RenderedDMABuf(BridgeSharedFrameInfoLinux {
                    fd: shared.fd,
                    frame,
                    width: shared.width,
                    height: shared.height,
                    stride: shared.stride,
                    offset: shared.offset,
                    drm_fourcc: shared.drm_fourcc,
                    modifier: shared.modifier,
                    render_node: shared
                        .render_node
                        .map(|(major, minor)| BridgeDrmNode { major, minor }),
                    primary_node: shared
                        .primary_node
                        .map(|(major, minor)| BridgeDrmNode { major, minor }),
                    tier: crate::realtime::tier(),
                    view,
                    reach: prepared.reach().map(|r| r.rect.map(f64::from)),
                    reach_at_limit: prepared.reach().is_some_and(|r| r.at_limit),
                    cut: prepared.cut(),
                }));
            }
            Err(err) => note!("Shared DMA-BUF present failed, dropping frame: {err}"),
        }

        #[cfg(not(any(
            all(any(windows, target_os = "linux"), feature = "desktop-vulkan"),
            all(target_os = "linux", feature = "shared-texture-linux"),
            all(target_os = "macos", feature = "shared-texture-macos"),
            target_arch = "wasm32"
        )))]
        {
            let _ = (renderer, frame, prepared, stream, view);
            note!("No zero-copy transport in this build; dropping the frame");
        }
    }
}

#[cfg(all(any(windows, target_os = "linux"), feature = "desktop-vulkan"))]
fn legacy_present() -> bool {
    static LEGACY: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *LEGACY.get_or_init(|| std::env::var_os("LUMIT_TRACE_PRESENT_INLINE").is_some())
}
