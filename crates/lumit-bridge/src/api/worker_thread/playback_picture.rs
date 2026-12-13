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
        let staged = _renderer.stage_vulkan(&prepared, _view).ok();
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
            Ok(shared) => notify(
                stream,
                prepared,
                view,
                frame,
                shared.handle,
                renderer.effects_preparing(),
            ),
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
                    stand_in: false,
                    preparing: renderer.effects_preparing(),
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

pub(super) struct Shown {
    pub(super) frame: u64,
    pub(super) at: web_time::Instant,
    pub(super) audio: Option<f64>,
    pub(super) cost: f64,
}

impl Playback {
    pub(super) fn pending_pictures(&self) -> usize {
        #[cfg(all(any(windows, target_os = "linux"), feature = "desktop-vulkan"))]
        return self.presenter.as_ref().map_or(0, paced::Presenter::pending);
        #[cfg(not(all(any(windows, target_os = "linux"), feature = "desktop-vulkan")))]
        0
    }

    pub(super) fn revise_pictures(&mut self) {
        #[cfg(all(any(windows, target_os = "linux"), feature = "desktop-vulkan"))]
        let keep = self
            .presenter
            .as_mut()
            .map_or(0, paced::Presenter::revise)
            .max(1);
        #[cfg(not(all(any(windows, target_os = "linux"), feature = "desktop-vulkan")))]
        let keep = 1;
        if let Some((frame, _)) = self.ring.get(keep) {
            self.next = *frame;
            self.ring.truncate(keep);
            self.ended = false;
        }
    }

    pub(super) fn show_next(
        &mut self,
        renderer: &mut HeadlessRenderer,
        stream: &mut WorkerResponseStream,
    ) -> Option<Shown> {
        #[cfg(all(any(windows, target_os = "linux"), feature = "desktop-vulkan"))]
        if matches!(self.mode, BridgePlaybackMode::EveryFrame) && self.pre_rolled {
            if let Some(shown) = self.presenter.as_mut().and_then(paced::Presenter::receipt) {
                self.ring.pop_front();
                return Some(shown);
            }
            let pending = self.pending_pictures();
            if let Some(due) = self.next_present_due {
                for (frame, picture) in self.ring.iter_mut().skip(pending) {
                    if !picture
                        .staged
                        .as_ref()
                        .is_some_and(|image| image.is_ready())
                    {
                        break;
                    }
                    if self.presenter.is_none() {
                        let period = std::time::Duration::from_secs_f64(1.0 / self.fps.max(1.0));
                        self.presenter = paced::Presenter::start(
                            self.view,
                            self.comp.id,
                            stream.clone(),
                            period,
                        );
                    }
                    let Some(timer) = &mut self.presenter else {
                        break;
                    };
                    if !timer.arm(
                        due,
                        *frame,
                        &picture.prepared,
                        &mut picture.staged,
                        renderer.effects_preparing(),
                    ) {
                        break;
                    }
                }
                if self.pending_pictures() > 0 {
                    return None;
                }
            }
        }
        let queued: Vec<_> = self.ready_frames().collect();
        let chosen = self.present_choice(&queued)?;
        let (frame, picture) = self.ring.drain(..=chosen).next_back()?;
        let at = web_time::Instant::now();
        let audio = if matches!(self.mode, BridgePlaybackMode::EveryFrame) && !self.reverse {
            clock_seconds()
        } else {
            None
        };
        picture.present(renderer, frame, stream, self.view);
        Some(Shown {
            frame,
            at,
            audio,
            cost: at.elapsed().as_secs_f64(),
        })
    }
}

#[cfg(any(
    all(any(windows, target_os = "linux"), feature = "desktop-vulkan"),
    all(target_os = "macos", feature = "shared-texture-macos"),
    target_arch = "wasm32"
))]
pub(super) fn notify(
    stream: &WorkerResponseStream,
    prepared: &PreparedFrame,
    view: u32,
    frame: u64,
    handle: u64,
    preparing: bool,
) {
    let (width, height) = prepared.size();
    _ = stream.add(WorkerResponse::RenderedSharedTexture(
        BridgeSharedFrameInfo {
            handle,
            frame,
            width,
            height,
            tier: crate::realtime::tier(),
            view,
            reach: prepared.reach().map(|r| r.rect.map(f64::from)),
            reach_at_limit: prepared.reach().is_some_and(|r| r.at_limit),
            cut: prepared.cut(),
            stand_in: false,
            preparing,
        },
    ));
}
