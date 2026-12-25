use clap_sys::ext::audio_ports::{
    clap_audio_port_info, clap_plugin_audio_ports, CLAP_AUDIO_PORT_IS_MAIN, CLAP_PORT_STEREO,
};
use clap_sys::id::CLAP_INVALID_ID;
use clap_sys::plugin::clap_plugin;
use clap_sys::process::clap_process;

use crate::{fill, note, plug, Kind};

pub(crate) static AUDIO_PORTS: clap_plugin_audio_ports = clap_plugin_audio_ports {
    count: Some(ports_count),
    get: Some(ports_get),
};

fn ports(kind: Kind, is_input: bool) -> u32 {
    if is_input {
        kind.inputs()
    } else {
        1
    }
}

unsafe extern "C" fn ports_count(plugin: *const clap_plugin, is_input: bool) -> u32 {
    // SAFETY: as `plugin_init`.
    let Some(this) = (unsafe { plug(plugin) }) else {
        return 0;
    };
    note(this.kind, "audio_ports.count");
    ports(this.kind, is_input)
}

unsafe extern "C" fn ports_get(
    plugin: *const clap_plugin,
    index: u32,
    is_input: bool,
    info: *mut clap_audio_port_info,
) -> bool {
    // SAFETY: as `plugin_init`.
    let Some(this) = (unsafe { plug(plugin) }) else {
        return false;
    };
    note(this.kind, "audio_ports.get");
    if info.is_null() || index >= ports(this.kind, is_input) {
        return false;
    }
    let mut filled = clap_audio_port_info {
        id: index,
        name: [0; 256],
        flags: if index == 0 {
            CLAP_AUDIO_PORT_IS_MAIN
        } else {
            0
        },
        channel_count: if index == 0 { 2 } else { 1 },
        port_type: CLAP_PORT_STEREO.as_ptr(),
        in_place_pair: CLAP_INVALID_ID,
    };
    let name: &[u8] = match (is_input, index) {
        (true, 0) => b"In",
        (true, _) => b"Sidechain",
        (false, _) => b"Out",
    };
    fill(&mut filled.name, name);
    // SAFETY: the host gave a writable `clap_audio_port_info`.
    unsafe { *info = filled };
    true
}

/// The sidechain's sound, for a kind that declares one.
///
/// # Safety
///
/// The input buffers must be the host's, live for the call, and as many as the
/// kind declares.
pub(crate) unsafe fn key(kind: Kind, p: &clap_process) -> Option<*mut f32> {
    if kind.inputs() < 2 {
        return None;
    }
    // SAFETY: the caller guarantees a second buffer.
    let port = unsafe { &*p.audio_inputs.add(1) };
    let plane = (!port.data32.is_null() && port.channel_count > 0)
        // SAFETY: the port has at least one channel.
        .then(|| unsafe { *port.data32 })?;
    (!plane.is_null()).then_some(plane)
}
