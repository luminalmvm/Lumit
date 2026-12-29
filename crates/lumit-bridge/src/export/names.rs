fn preset_default_file_name(name: &str) -> &'static str {
    match name {
        "YouTube 1080p60" => "youtube-1080p60.mp4",
        "YouTube 1440p60" => "youtube-1440p60.mp4",
        "YouTube 4K60" => "youtube-4k60.mp4",
        "Vertical 1080×1920p60" => "vertical-1080x1920.mp4",
        _ => "export.mp4",
    }
}

/// The suggested file name for `preset`: with no (or a blank) template, the
/// preset's own default file name byte-for-byte.
pub(crate) fn export_default_file_name(preset: &str, comp_name: &str, template: &str) -> String {
    match template.trim() {
        "" => preset_default_file_name(preset).to_string(),
        t => {
            let stem = match preset_default_file_name(preset) {
                "export.mp4" if !preset.trim().is_empty() => preset.trim(),
                own => own.trim_end_matches(".mp4"),
            };
            render_filename_template(t, comp_name, stem)
        }
    }
}

/// Substitute `{comp}`/`{preset}`/`{date}` in a filename template,
/// sanitise against characters Windows forbids, and guarantee a `.mp4` suffix.
fn render_filename_template(template: &str, comp_name: &str, preset_stem: &str) -> String {
    let words = [("comp", comp_name), ("preset", preset_stem)];
    let mut name = filled(template, &words);
    if !name.to_ascii_lowercase().ends_with(".mp4") {
        name.push_str(".mp4");
    }
    name
}

pub(crate) fn filled<K: AsRef<str>, V: AsRef<str>>(template: &str, words: &[(K, V)]) -> String {
    let mut name = template.replace("{date}", &today_utc_date());
    for (word, value) in words {
        name = name.replace(&format!("{{{}}}", word.as_ref()), value.as_ref());
    }
    sanitise_windows_filename(&name)
}

/// Replace characters illegal in a Windows file name (and control characters)
/// with `_`, falling back to `export` if nothing usable remains.
fn sanitise_windows_filename(raw: &str) -> String {
    const ILLEGAL: &[char] = &['<', '>', ':', '"', '/', '\\', '|', '?', '*'];
    let cleaned: String = raw
        .chars()
        .map(|c| {
            if ILLEGAL.contains(&c) || c.is_control() {
                '_'
            } else {
                c
            }
        })
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        "export".to_string()
    } else {
        trimmed.to_string()
    }
}

const MOST_BYTES: usize = 200;

pub(super) fn writable(stem: &str, after: &str) -> String {
    let after = cut(after, MOST_BYTES / 2);
    let name = format!("{}{after}", cut(stem, MOST_BYTES - after.len()));
    let device = name.split('.').next().unwrap_or_default().to_uppercase();
    let numbered = |of: &str| {
        let n = device.strip_prefix(of).and_then(|n| n.parse().ok());
        n.is_some_and(|n: u8| (1..=9).contains(&n))
    };
    let kept = ["CON", "PRN", "AUX", "NUL"].contains(&device.as_str());
    if kept || numbered("COM") || numbered("LPT") {
        format!("_{name}")
    } else {
        name
    }
}

fn cut(text: &str, room: usize) -> &str {
    text.get(..text.floor_char_boundary(room)).unwrap_or(text)
}

pub(super) fn today() -> String {
    today_utc_date()
}

/// Today's UTC date as `YYYY-MM-DD` (the `{date}` token) — a faithful port
/// of `shell::today_utc_date` and its `civil_from_days`.
fn today_utc_date() -> String {
    let secs = web_time::SystemTime::now()
        .duration_since(web_time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let days = (secs / 86_400) as i64;
    let (y, m, d) = civil_from_days(days);
    format!("{y:04}-{m:02}-{d:02}")
}

/// Days since the Unix epoch → (year, month, day), proleptic Gregorian
/// (Howard Hinnant's `civil_from_days`).
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = if m <= 2 { y + 1 } else { y };
    (y, m, d)
}
