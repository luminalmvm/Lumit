use clap_sys::audio_buffer::clap_audio_buffer;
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
        channel_count: 2,
        port_type: CLAP_PORT_STEREO.as_ptr(),
        in_place_pair: CLAP_INVALID_ID,
    };
    fill(&mut filled.name, if is_input { b"In" } else { b"Out" });
    // SAFETY: the host gave a writable `clap_audio_port_info`.
    unsafe { *info = filled };
    true
}

/// Whether the host handed over a buffer for every input this kind declares,
/// with nothing in the ones past the first.
///
/// # Safety
///
/// The input buffers must be the host's, live for the call, and as many as it
/// says.
pub(crate) unsafe fn side_is_silent(kind: Kind, p: &clap_process) -> bool {
    let whole = p.audio_inputs_count == kind.inputs();
    let quiet = |port: &clap_audio_buffer| {
        port.channel_count == 2
            && (0..2).all(|channel| {
                // SAFETY: a stereo buffer has two planes of `frames_count`.
                let plane = unsafe { *port.data32.add(channel) };
                // SAFETY: as above.
                (0..p.frames_count as usize).all(|at| unsafe { *plane.add(at) } == 0.0)
            })
    };
    // SAFETY: the host declared this many buffers.
    whole && (1..kind.inputs() as usize).all(|port| quiet(unsafe { &*p.audio_inputs.add(port) }))
}
