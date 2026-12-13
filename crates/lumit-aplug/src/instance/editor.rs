use super::{HostError, Instance};
use crate::gestures::{Edit, EditorEvents, MAX_EVENTS};
use crate::plug_window::EditorWindow;
use clap_sys::events::{
    clap_event_header, clap_event_param_gesture, clap_event_param_value, clap_output_events,
    CLAP_CORE_EVENT_SPACE_ID, CLAP_EVENT_PARAM_GESTURE_BEGIN, CLAP_EVENT_PARAM_GESTURE_END,
    CLAP_EVENT_PARAM_VALUE,
};
#[cfg(target_os = "macos")]
use clap_sys::ext::gui::CLAP_WINDOW_API_COCOA as WINDOW_API;
#[cfg(windows)]
use clap_sys::ext::gui::CLAP_WINDOW_API_WIN32 as WINDOW_API;
#[cfg(all(unix, not(target_os = "macos")))]
use clap_sys::ext::gui::CLAP_WINDOW_API_X11 as WINDOW_API;
use clap_sys::ext::gui::{clap_plugin_gui, clap_window, clap_window_handle, CLAP_EXT_GUI};
use clap_sys::ext::params::{
    clap_host_params, clap_param_rescan_flags, clap_plugin_params, CLAP_EXT_PARAMS,
    CLAP_PARAM_RESCAN_ALL, CLAP_PARAM_RESCAN_VALUES,
};
use clap_sys::ext::state::{clap_host_state, CLAP_EXT_STATE};
use clap_sys::host::clap_host;
use clap_sys::plugin::clap_plugin;
use std::ffi::{c_char, c_void, CStr};
use std::sync::atomic::Ordering;

pub(super) unsafe fn host_extension(id: *const c_char) -> *const c_void {
    static PARAMS: clap_host_params = clap_host_params {
        rescan: Some(rescan),
        clear: Some(clear),
        request_flush: Some(request_flush),
    };
    static STATE: clap_host_state = clap_host_state {
        mark_dirty: Some(mark_dirty),
    };
    if id.is_null() {
        return std::ptr::null();
    }
    let id = unsafe { CStr::from_ptr(id) };
    if id == CLAP_EXT_GUI {
        std::ptr::from_ref(&super::gui::GUI).cast()
    } else if id == CLAP_EXT_PARAMS {
        std::ptr::from_ref(&PARAMS).cast()
    } else if id == CLAP_EXT_STATE {
        std::ptr::from_ref(&STATE).cast()
    } else {
        #[cfg(all(unix, not(target_os = "macos")))]
        return super::sources::host_extension(id);
        #[cfg(any(windows, target_os = "macos"))]
        std::ptr::null()
    }
}

unsafe extern "C" fn rescan(host: *const clap_host, changed: clap_param_rescan_flags) {
    if changed & (CLAP_PARAM_RESCAN_VALUES | CLAP_PARAM_RESCAN_ALL) != 0 {
        if let Some(flags) = unsafe { super::flags(host) } {
            flags.params_dirty.store(true, Ordering::Release);
        }
    }
}

unsafe extern "C" fn clear(host: *const clap_host, _: u32, _: u32) {
    unsafe { rescan(host, CLAP_PARAM_RESCAN_VALUES) };
}

unsafe extern "C" fn request_flush(host: *const clap_host) {
    if let Some(flags) = unsafe { super::flags(host) } {
        flags.flush.store(true, Ordering::Release);
    }
}

unsafe extern "C" fn mark_dirty(host: *const clap_host) {
    if let Some(flags) = unsafe { super::flags(host) } {
        flags.state_dirty.store(true, Ordering::Release);
    }
}

pub(super) fn output_edits(edits: &mut EditorEvents) -> clap_output_events {
    clap_output_events {
        ctx: std::ptr::from_mut(edits).cast(),
        try_push: Some(receive_edit),
    }
}

unsafe extern "C" fn receive_edit(
    list: *const clap_output_events,
    event: *const clap_event_header,
) -> bool {
    crate::callback(false, || {
        // SAFETY: CLAP supplies the list and the event for this callback.
        let (Some(list), Some(header)) = (unsafe { list.as_ref() }, unsafe { event.as_ref() })
        else {
            return false;
        };
        if header.space_id != CLAP_CORE_EVENT_SPACE_ID {
            return false;
        }
        let event = match header.type_ {
            CLAP_EVENT_PARAM_VALUE
                if header.size as usize >= std::mem::size_of::<clap_event_param_value>() =>
            {
                // SAFETY: The space, type and length identify a parameter value.
                let event = unsafe { &*event.cast::<clap_event_param_value>() };
                if event.note_id != -1
                    || event.port_index != -1
                    || event.channel != -1
                    || event.key != -1
                {
                    return true;
                }
                Edit::Value(event.param_id, event.value, std::time::Instant::now())
            }
            kind @ (CLAP_EVENT_PARAM_GESTURE_BEGIN | CLAP_EVENT_PARAM_GESTURE_END)
                if header.size as usize >= std::mem::size_of::<clap_event_param_gesture>() =>
            {
                // SAFETY: The space, type and length identify a gesture.
                let event = unsafe { &*event.cast::<clap_event_param_gesture>() };
                if kind == CLAP_EVENT_PARAM_GESTURE_BEGIN {
                    Edit::Begin(event.param_id)
                } else {
                    Edit::End(event.param_id)
                }
            }
            _ => return true,
        };
        // SAFETY: The host lends its event buffer exclusively to this output list.
        let Some(edits) = (unsafe { list.ctx.cast::<EditorEvents>().as_mut() }) else {
            return false;
        };
        edits.push(event)
    })
}

pub(crate) struct Editor {
    window: EditorWindow,
    gui: clap_plugin_gui,
    plugin: *const clap_plugin,
    requests: std::sync::Arc<super::gui::Requests>,
}

impl Editor {
    fn sync_scale(&self) {
        self.window.sync_scale(|factor| {
            if let Some(scale) = self.gui.set_scale {
                unsafe { scale(self.plugin, factor) };
            }
            let (mut width, mut height) = (640, 480);
            if let Some(size) = self.gui.get_size {
                unsafe { size(self.plugin, &mut width, &mut height) };
            }
            if let (Ok(width), Ok(height)) = (i32::try_from(width), i32::try_from(height)) {
                self.window.resize(width, height);
            }
        });
    }
}

impl Drop for Editor {
    fn drop(&mut self) {
        self.requests.active.store(false, Ordering::Release);
        unsafe {
            if let Some(hide) = self
                .gui
                .hide
                .filter(|_| !self.requests.destroyed.load(Ordering::Acquire))
            {
                hide(self.plugin);
            }
            if let Some(destroy) = self.gui.destroy {
                destroy(self.plugin);
            }
        }
    }
}

impl Instance {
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
        let gui = self.extension(CLAP_EXT_GUI).cast::<clap_plugin_gui>();
        let gui = unsafe { gui.as_ref() }
            .copied()
            .ok_or(HostError::EditorUnavailable)?;
        self.host.flags.gui.reset();
        Ok(Some(Mount {
            gui,
            requests: self.host.flags.gui.clone(),
            plugin: self.plugin,
        }))
    }

    pub(crate) fn install_editor(&mut self, editor: Editor) {
        self.editor_edits.prepare();
        editor.requests.active.store(true, Ordering::Release);
        self.editor = Some(editor);
    }
}

pub(crate) struct Mount {
    gui: clap_plugin_gui,
    plugin: *const clap_plugin,
    requests: std::sync::Arc<super::gui::Requests>,
}

impl Mount {
    pub(crate) fn open(
        self,
        title: &str,
        placement: crate::ipc::proto::EditorPlacement,
    ) -> Result<Editor, HostError> {
        let gui = self.gui;
        let api = WINDOW_API.as_ptr();
        let supported = gui.is_api_supported.ok_or(HostError::EditorUnavailable)?;
        let create = gui.create.ok_or(HostError::EditorUnavailable)?;
        let set_parent = gui.set_parent.ok_or(HostError::EditorUnavailable)?;
        let show = gui.show.ok_or(HostError::EditorUnavailable)?;
        if !unsafe { supported(self.plugin, api, false) } {
            return Err(HostError::EditorUnavailable);
        }
        let origin = placement.origin;
        let window = EditorWindow::new(title, placement)?;
        if !unsafe { create(self.plugin, api, false) } {
            return Err(HostError::EditorUnavailable);
        }
        let editor = Editor {
            window,
            requests: self.requests,
            gui,
            plugin: self.plugin,
        };
        editor.sync_scale();
        let parent = clap_window {
            api,
            specific: clap_window_handle {
                #[cfg(windows)]
                win32: editor.window.content_handle(),
                #[cfg(all(unix, not(target_os = "macos")))]
                x11: editor.window.content_handle() as usize as _,
                #[cfg(target_os = "macos")]
                cocoa: editor.window.content_handle(),
            },
        };
        if !unsafe { set_parent(self.plugin, &parent) } {
            return Err(HostError::EditorUnavailable);
        }
        editor.window.place(origin);
        if !unsafe { show(self.plugin) } {
            return Err(HostError::EditorUnavailable);
        }
        editor.window.show();
        Ok(editor)
    }
}

impl Instance {
    pub(crate) fn editor_visible(&self) -> bool {
        self.editor.as_ref().is_some_and(|editor| {
            !editor.requests.closed.load(Ordering::Acquire) && editor.window.visible()
        })
    }

    pub(crate) fn detach_editor(&mut self) -> (Option<Editor>, Option<[i32; 2]>) {
        let editor = self.editor.take();
        let origin = editor.as_ref().and_then(|editor| editor.window.origin());
        (editor, origin)
    }

    pub(crate) fn editor_tick(&mut self) {
        if let Some(editor) = &self.editor {
            if editor.requests.closed.load(Ordering::Acquire) {
                return;
            }
            if editor.requests.show.swap(false, Ordering::AcqRel) {
                editor.window.show();
            }
            let size = editor.requests.size.swap(0, Ordering::AcqRel);
            let (mut width, mut height) = ((size >> 32) as u32, size as u32);
            if size == u64::MAX {
                if let Some(read) = editor.gui.get_size {
                    unsafe { read(self.plugin, &mut width, &mut height) };
                }
            }
            if size != 0 && width <= 32768 && height <= 32768 {
                editor.window.resize(width as i32, height as i32);
            }
            editor.window.sync_stacking();
            editor.sync_scale();
        }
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
        if self.host.flags().flush.swap(false, Ordering::AcqRel) {
            let params = self.extension(CLAP_EXT_PARAMS).cast::<clap_plugin_params>();
            if let Some(flush) = unsafe { params.as_ref() }.and_then(|params| params.flush) {
                let mut empty = &[][..];
                let input = crate::process::input_events(&mut empty);
                let output = output_edits(&mut self.editor_edits);
                unsafe { flush(self.plugin, &input, &output) };
            }
        }
    }

    pub(crate) fn take_edits(&mut self, mut accept: impl FnMut(Edit)) {
        let interrupted = self.editor_edits.interrupted();
        self.editor_edits.drain().for_each(&mut accept);
        if self.host.flags().params_dirty.swap(false, Ordering::AcqRel) || interrupted {
            accept(Edit::Preset(
                self.params()
                    .into_iter()
                    .filter(|param| param.row_worthy())
                    .take(MAX_EVENTS)
                    .filter_map(|param| Some((param.id, self.param_value(param.id)?)))
                    .collect(),
                std::time::Instant::now(),
            ));
        }
        if self.host.flags().state_dirty.swap(false, Ordering::AcqRel) {
            accept(Edit::Dirty);
        }
    }
}
