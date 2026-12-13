use super::{HostError, Vst3Instance};
use crate::win_editor::{resize, EditorWindow};
use vst3::Steinberg::Vst::{IEditControllerTrait, ViewType};
use vst3::Steinberg::{
    kInvalidArgument, kPlatformTypeHWND, kResultOk, IPlugFrame, IPlugFrameTrait, IPlugView,
    IPlugViewTrait, ViewRect,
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

impl Drop for Editor {
    fn drop(&mut self) {
        unsafe {
            self.view.removed();
            self.view.setFrame(std::ptr::null_mut());
        }
    }
}

impl Vst3Instance {
    pub(crate) fn show_editor(&mut self, title: &str) -> Result<(), HostError> {
        if let Some(editor) = &self.editor {
            editor.window.show();
            return Ok(());
        }
        let controller = self
            .controller
            .as_ref()
            .ok_or(HostError::EditorUnavailable)?;
        let view = unsafe { ComPtr::from_raw(controller.createView(ViewType::kEditor)) }
            .ok_or(HostError::EditorUnavailable)?;
        if unsafe { view.isPlatformTypeSupported(kPlatformTypeHWND) } != kResultOk {
            return Err(HostError::EditorUnavailable);
        }
        let window = EditorWindow::new(title)?;
        let frame = ComWrapper::new(Frame(window.handle() as isize));
        let com = frame
            .to_com_ptr::<IPlugFrame>()
            .ok_or(HostError::EditorUnavailable)?;
        let mut size = ViewRect {
            left: 0,
            top: 0,
            right: 640,
            bottom: 480,
        };
        unsafe {
            view.getSize(&mut size);
            view.setFrame(com.as_ptr());
        }
        window.resize(
            size.right.saturating_sub(size.left),
            size.bottom.saturating_sub(size.top),
        );
        if unsafe { view.attached(window.handle(), kPlatformTypeHWND) } != kResultOk {
            unsafe { view.setFrame(std::ptr::null_mut()) };
            return Err(HostError::EditorUnavailable);
        }
        window.show();
        self.editor = Some(Editor {
            view,
            window,
            _frame: frame,
        });
        Ok(())
    }

    pub(crate) fn editor_visible(&self) -> bool {
        self.editor
            .as_ref()
            .is_some_and(|editor| editor.window.visible())
    }

    pub(crate) fn close_editor(&mut self) {
        self.editor.take();
    }
}
