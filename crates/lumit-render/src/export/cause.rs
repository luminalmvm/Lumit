const CAUSES: [(&str, &[&str]); 15] = [
    (
        "card_lost",
        &[
            "the graphics device was lost",
            "device request failed",
            "readback failed",
        ],
    ),
    ("no_card", &["export renderer:"]),
    (
        "no_room",
        &["there is no room to carry on", "No space left on device"],
    ),
    (
        "memory",
        &[
            "Not enough memory",
            "Cannot allocate memory",
            "larger than the graphics card",
        ],
    ),
    ("denied", &["Permission denied", "Read-only file system"]),
    ("stopped", &["the export stopped unexpectedly"]),
    ("frame", &["could not be drawn", "could not draw frame"]),
    (
        "no_encoder",
        &[
            "in this FFmpeg build",
            " encoder linked",
            "Encoder not found",
        ],
    ),
    ("encoder_library", &["external library"]),
    ("encoder_refused", &["Invalid argument"]),
    ("encoder", &["ffmpeg:"]),
    ("size", &["Could not fit in"]),
    ("other_process", &["lumit-cli"]),
    (
        "writer",
        &["export writer", "writer stopped", "it stopped partway"],
    ),
    (
        "missing",
        &[
            "missing ",
            " is missing",
            "composition missing",
            "configuration changed",
        ],
    ),
];

pub fn cause(error: &str) -> String {
    if error == "cancelled" {
        return "cancelled".into();
    }
    if let Some(code) = os_error(error) {
        return format!("os_{code}");
    }
    let error = &without_path(error);
    let known = CAUSES
        .iter()
        .find(|(_, said)| said.iter().any(|said| error.contains(said)));
    match known {
        Some((cause, _)) => *cause,
        None if error.starts_with("export:") || error.contains("cannot") => "settings",
        None => "other",
    }
    .into()
}

fn without_path(error: &str) -> String {
    let Some((before, path)) = error.split_once(['/', '\\']) else {
        return error.into();
    };
    let after = path.split_once(": ").map_or("", |(_, after)| after);
    format!("{before} {after}")
}

fn os_error(error: &str) -> Option<u32> {
    let (_, code) = error.rsplit_once("(os error ")?;
    code.split_once(')')?.0.parse().ok()
}
