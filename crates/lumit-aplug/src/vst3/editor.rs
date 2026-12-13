use super::{HostError, Vst3Instance};
use crate::plug_window::{resize, EditorWindow};
#[cfg(windows)]
use vst3::Steinberg::kPlatformTypeHWND as PLATFORM;
#[cfg(target_os = "macos")]
use vst3::Steinberg::kPlatformTypeNSView as PLATFORM;
#[cfg(all(unix, not(target_os = "macos")))]
use vst3::Steinberg::kPlatformTypeX11EmbedWindowID as PLATFORM;
use vst3::Steinberg::Vst::{IEditControllerTrait, ViewType};
use vst3::Steinberg::{
    kInvalidArgument, kResultOk, IPlugFrame, IPlugFrameTrait, IPlugView,
    IPlugViewContentScaleSupport, IPlugViewContentScaleSupportTrait, IPlugViewTrait, ViewRect,
};
use vst3::{Class, ComPtr, ComWrapper};

pub(super) struct Frame {
    handle: isize,
    #[cfg(all(unix, not(target_os = "macos")))]
    pub(super) sources: super::run_loop::Sources,
}

impl Class for Frame {
    #[cfg(all(unix, not(target_os = "macos")))]
    type Interfaces = (IPlugFrame, vst3::Steinberg::Linux::IRunLoop);
    #[cfg(any(windows, target_os = "macos"))]
    type Interfaces = (IPlugFrame,);
}

impl IPlugFrameTrait for Frame {
    unsafe fn resizeView(&self, view: *mut IPlugView, size: *mut ViewRect) -> i32 {
        let Some(view) = (unsafe { vst3::ComRef::from_raw(view) }) else {
            return kInvalidArgument;
        };
        let Some(rect) = (unsafe { size.as_ref() }) else {
            return kInvalidArgument;
        };
        if !resize(
            self.handle,
            rect.right.saturating_sub(rect.left),
            rect.bottom.saturating_sub(rect.top),
        ) {
            return kInvalidArgument;
        }
        unsafe { view.onSize(size) }
    }
}

pub(crate) struct Editor {
    view: ComPtr<IPlugView>,
    window: EditorWindow,
    _frame: ComWrapper<Frame>,
}

fn sync_scale(window: &EditorWindow, view: &ComPtr<IPlugView>) {
    window.sync_scale(|factor| {
        if let Some(scaled) = view.cast::<IPlugViewContentScaleSupport>() {
            unsafe { scaled.setContentScaleFactor(factor as f32) };
        }
        let mut size = ViewRect {
            left: 0,
            top: 0,
            right: 640,
            bottom: 480,
        };
        unsafe { view.getSize(&mut size) };
        window.resize(
            size.right.saturating_sub(size.left),
            size.bottom.saturating_sub(size.top),
        );
    });
}

impl Drop for Editor {
    fn drop(&mut self) {
        unsafe {
            self.view.removed();
            self.view.setFrame(std::ptr::null_mut());
        }
        #[cfg(all(unix, not(target_os = "macos")))]
        self._frame.sources.clear();
    }
}

impl Vst3Instance {
    pub(crate) fn take_edits(&self, mut accept: impl FnMut(crate::gestures::Edit)) {
        use crate::gestures::Edit;
        for edit in self.edits.try_iter() {
            let edit = match (edit, &self.controller) {
                (Edit::Value(id, normalised, time), Some(controller)) => Edit::Value(
                    id,
                    unsafe { controller.normalizedParamToPlain(id, normalised) },
                    time,
                ),
                (Edit::ReadValues(time), Some(controller)) => Edit::Preset(
                    self.params()
                        .into_iter()
                        .filter(|param| !param.read_only())
                        .take(crate::gestures::MAX_EVENTS)
                        .map(|param| {
                            (param.id, unsafe {
                                controller.normalizedParamToPlain(
                                    param.id,
                                    controller.getParamNormalized(param.id),
                                )
                            })
                        })
                        .collect(),
                    time,
                ),
                (edit, _) => edit,
            };
            accept(edit);
        }
    }

    pub(crate) fn prepare_editor(&mut self) -> Result<Option<Mount>, HostError> {
        if let Some(editor) = self
            .editor
            .as_ref()
            .filter(|editor| editor.window.visible())
        {
            editor.window.show();
            return Ok(None);
        }
        self.editor.take();
        let controller = self
            .controller
            .clone()
            .ok_or(HostError::EditorUnavailable)?;
        Ok(Some(Mount(controller)))
    }

    pub(crate) fn install_editor(&mut self, editor: Editor) {
        self.editor = Some(editor);
    }
}

pub(crate) struct Mount(ComPtr<vst3::Steinberg::Vst::IEditController>);

impl Mount {
    pub(crate) fn open(
        self,
        title: &str,
        placement: crate::ipc::proto::EditorPlacement,
    ) -> Result<Editor, HostError> {
        let controller = self.0;
        let view = unsafe { ComPtr::from_raw(controller.createView(ViewType::kEditor)) }
            .ok_or(HostError::EditorUnavailable)?;
        if unsafe { view.isPlatformTypeSupported(PLATFORM) } != kResultOk {
            return Err(HostError::EditorUnavailable);
        }
        let origin = placement.origin;
        let window = EditorWindow::new(title, placement)?;
        let frame = ComWrapper::new(Frame {
            handle: window.handle() as isize,
            #[cfg(all(unix, not(target_os = "macos")))]
            sources: Default::default(),
        });
        let com = frame
            .to_com_ptr::<IPlugFrame>()
            .ok_or(HostError::EditorUnavailable)?;
        unsafe { view.setFrame(com.as_ptr()) };
        sync_scale(&window, &view);
        if unsafe { view.attached(window.content_handle(), PLATFORM) } != kResultOk {
            unsafe { view.setFrame(std::ptr::null_mut()) };
            return Err(HostError::EditorUnavailable);
        }
        window.place(origin);
        window.show();
        Ok(Editor {
            view,
            window,
            _frame: frame,
        })
    }
}

impl Vst3Instance {
    pub(crate) fn editor_tick(&self) {
        if let Some(editor) = &self.editor {
            editor.window.sync_stacking();
            sync_scale(&editor.window, &editor.view);
        }
    }

    pub(crate) fn editor_visible(&self) -> bool {
        self.editor
            .as_ref()
            .is_some_and(|editor| editor.window.visible())
    }

    pub(crate) fn detach_editor(&mut self) -> (Option<Editor>, Option<[i32; 2]>) {
        let editor = self.editor.take();
        let origin = editor.as_ref().and_then(|editor| editor.window.origin());
        (editor, origin)
    }
}
