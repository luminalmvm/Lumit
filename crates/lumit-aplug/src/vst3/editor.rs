use super::{HostError, Vst3Instance};
use crate::win_editor::{resize, EditorWindow};
use vst3::Steinberg::Vst::{IEditControllerTrait, ViewType};
use vst3::Steinberg::{
    kInvalidArgument, kPlatformTypeHWND, kResultOk, IPlugFrame, IPlugFrameTrait, IPlugView,
    IPlugViewContentScaleSupport, IPlugViewContentScaleSupportTrait, IPlugViewTrait, ViewRect,
};
use vst3::{Class, ComPtr, ComWrapper};

struct Frame(isize);

impl Class for Frame {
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
            self.0,
            rect.right.saturating_sub(rect.left),
            rect.bottom.saturating_sub(rect.top),
        ) {
            return kInvalidArgument;
        }
        unsafe { view.onSize(size) }
    }
}

pub(super) struct Editor {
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
    }
}

impl Vst3Instance {
    pub(super) fn refresh_controller(&self) {
        let Some(controller) = self.controller.as_ref() else {
            return;
        };
        self.changes.for_latest(|id, value| unsafe {
            if value.is_finite() && (controller.getParamNormalized(id) - value).abs() > 1e-8 {
                controller.setParamNormalized(id, value);
            }
        });
        self.outgoing.for_latest(|id, value| unsafe {
            if value.is_finite() {
                controller.setParamNormalized(id, value);
            }
        });
    }

    pub(crate) fn take_edits(&self, mut accept: impl FnMut(crate::gestures::Edit)) {
        use crate::gestures::Edit;
        for edit in self.edits.try_iter() {
            let edit = match (edit, &self.controller) {
                (Edit::Value(id, normalised), Some(controller)) => Edit::Value(id, unsafe {
                    controller.normalizedParamToPlain(id, normalised)
                }),
                (Edit::ReadValues, Some(controller)) => Edit::Preset(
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
                ),
                (edit, _) => edit,
            };
            accept(edit);
        }
    }

    pub(crate) fn show_editor(&mut self, title: &str, placement: crate::ipc::proto::EditorPlacement) -> Result<(), HostError> {
        if let Some(editor) = self.editor.as_ref().filter(|editor| editor.window.visible()) {
            editor.window.show();
            return Ok(());
        }
        self.editor.take();
        let controller = self
            .controller
            .as_ref()
            .ok_or(HostError::EditorUnavailable)?;
        let view = unsafe { ComPtr::from_raw(controller.createView(ViewType::kEditor)) }
            .ok_or(HostError::EditorUnavailable)?;
        if unsafe { view.isPlatformTypeSupported(kPlatformTypeHWND) } != kResultOk {
            return Err(HostError::EditorUnavailable);
        }
        let window = EditorWindow::new(title, placement)?;
        let frame = ComWrapper::new(Frame(window.handle() as isize));
        let com = frame
            .to_com_ptr::<IPlugFrame>()
            .ok_or(HostError::EditorUnavailable)?;
        unsafe { view.setFrame(com.as_ptr()) };
        sync_scale(&window, &view);
        if unsafe { view.attached(window.handle(), kPlatformTypeHWND) } != kResultOk {
            unsafe { view.setFrame(std::ptr::null_mut()) };
            return Err(HostError::EditorUnavailable);
        }
        window.place(placement.origin);
        window.show();
        self.editor = Some(Editor {
            view,
            window,
            _frame: frame,
        });
        Ok(())
    }

    pub(crate) fn editor_tick(&self) {
        if let Some(editor) = &self.editor {
            sync_scale(&editor.window, &editor.view);
        }
    }

    pub(crate) fn editor_visible(&self) -> bool {
        self.editor
            .as_ref()
            .is_some_and(|editor| editor.window.visible())
    }

    pub(crate) fn close_editor(&mut self) -> Option<[i32; 2]> {
        self.editor.take().and_then(|editor| editor.window.origin())
    }
}
