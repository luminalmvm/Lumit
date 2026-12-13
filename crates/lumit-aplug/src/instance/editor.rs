use super::{HostError, Instance};
use crate::win_editor::EditorWindow;
use clap_sys::ext::gui::{
    clap_plugin_gui, clap_window, clap_window_handle, CLAP_EXT_GUI, CLAP_WINDOW_API_WIN32,
};
use clap_sys::plugin::clap_plugin;
use std::sync::atomic::Ordering;

pub(super) struct Editor {
    window: EditorWindow,
    gui: clap_plugin_gui,
    plugin: *const clap_plugin,
}

impl Drop for Editor {
    fn drop(&mut self) {
        unsafe {
            if let Some(hide) = self.gui.hide {
                hide(self.plugin);
            }
            if let Some(destroy) = self.gui.destroy {
                destroy(self.plugin);
            }
        }
    }
}

impl Instance {
    pub(crate) fn show_editor(&mut self, title: &str) -> Result<(), HostError> {
        if let Some(editor) = &self.editor {
            editor.window.show();
            return Ok(());
        }
        let gui = self.extension(CLAP_EXT_GUI).cast::<clap_plugin_gui>();
        let gui = unsafe { gui.as_ref() }
            .copied()
            .ok_or(HostError::EditorUnavailable)?;
        let api = CLAP_WINDOW_API_WIN32.as_ptr();
        let supported = gui.is_api_supported.ok_or(HostError::EditorUnavailable)?;
        let create = gui.create.ok_or(HostError::EditorUnavailable)?;
        let set_parent = gui.set_parent.ok_or(HostError::EditorUnavailable)?;
        let show = gui.show.ok_or(HostError::EditorUnavailable)?;
        if !unsafe { supported(self.plugin, api, false) } {
            return Err(HostError::EditorUnavailable);
        }
        let window = EditorWindow::new(title)?;
        if !unsafe { create(self.plugin, api, false) } {
            return Err(HostError::EditorUnavailable);
        }
        let editor = Editor {
            window,
            gui,
            plugin: self.plugin,
        };
        let parent = clap_window {
            api,
            specific: clap_window_handle {
                win32: editor.window.handle(),
            },
        };
        if !unsafe { set_parent(self.plugin, &parent) } {
            return Err(HostError::EditorUnavailable);
        }
        let (mut width, mut height) = (640, 480);
        if let Some(size) = gui.get_size {
            unsafe { size(self.plugin, &mut width, &mut height) };
        }
        editor.window.resize(width as i32, height as i32);
        if !unsafe { show(self.plugin) } {
            return Err(HostError::EditorUnavailable);
        }
        editor.window.show();
        self.editor = Some(editor);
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

    pub(crate) fn editor_tick(&self) {
        if self
            .host
            .flags()
            .wants_callback
            .swap(false, Ordering::AcqRel)
        {
            if let Some(callback) = self.vtable().on_main_thread {
                unsafe { callback(self.plugin) };
            }
        }
    }
}
