pub(crate) mod read;
#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests;
pub(crate) mod write;

use lumit_core::time::{FrameRate, Rational};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, thiserror::Error)]
pub(crate) enum Error {
    #[error("Invalid timeline structure")]
    Structure,
    #[error("Invalid timeline time")]
    Time(#[from] lumit_core::time::TimeError),
    #[error("Invalid timeline JSON")]
    Json(#[from] serde_json::Error),
    #[error("Timeline file could not be read or written")]
    File(#[from] std::io::Error),
    #[error("Timeline transfer cancelled")]
    Cancelled,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Issue {
    Media,
    Feature,
    Transition,
    Settings,
    Picture,
    Mix,
    Retime,
    Placeholder,
    Omitted,
}

pub(crate) type Issues = BTreeSet<(Issue, String)>;

pub(crate) struct Progress<'a> {
    pub cancelled: &'a AtomicBool,
    pub update: &'a mut dyn FnMut(f64),
    done: usize,
    total: usize,
}

impl<'a> Progress<'a> {
    pub(crate) fn new(cancelled: &'a AtomicBool, update: &'a mut dyn FnMut(f64)) -> Self {
        Self {
            cancelled,
            update,
            done: 0,
            total: 1,
        }
    }

    fn extent(&mut self, total: usize) {
        self.total = total.max(1);
    }

    pub(crate) fn check(&self) -> Result<()> {
        if self.cancelled.load(Ordering::Acquire) {
            return Err(Error::Cancelled);
        }
        Ok(())
    }

    fn step(&mut self) -> Result<()> {
        self.check()?;
        self.done += 1;
        if self.done.is_multiple_of(64) {
            (self.update)((self.done as f64 / self.total as f64).min(1.0) * 0.9);
        }
        Ok(())
    }
}

fn schema(value: &Value) -> &str {
    value["OTIO_SCHEMA"]
        .as_str()
        .and_then(|name| name.rsplit_once('.'))
        .map_or("", |(name, _)| name)
}

fn name(value: &Value) -> &str {
    value["name"].as_str().unwrap_or_default()
}

fn enabled(value: &Value) -> bool {
    value["enabled"].as_bool().unwrap_or(true)
}

fn objects(value: &Value) -> &[Value] {
    value.as_array().map_or(&[], Vec::as_slice)
}

fn rate(value: &Value) -> Option<FrameRate> {
    let fps = value["rate"].as_f64()?;
    FrameRate::from_decimal(fps).or_else(|| {
        (fps > 10_000.0 && fps <= f64::from(u32::MAX) && fps.fract() == 0.0)
            .then(|| FrameRate::new(fps as u32, 1).ok())
            .flatten()
    })
}

fn time(value: &Value) -> Result<Rational> {
    let rate = rate(value).ok_or(Error::Structure)?;
    let number = value["value"].as_f64().ok_or(Error::Structure)?;
    let raw_rate = value["rate"].as_f64().ok_or(Error::Structure)?;
    let normalised = number * (rate.fps() / raw_rate);
    let aligned = normalised.round();
    let value = if number.fract() != 0.0
        && (normalised - aligned).abs() <= 4.0 * f64::EPSILON * normalised.abs()
    {
        aligned
    } else {
        number
    };
    let frames = Rational::from_f64_on_grid(value, 1_000_000)?;
    Ok(frames.checked_mul(rate.frame_duration()?.0)?)
}

fn range(value: &Value) -> Result<(Rational, Rational)> {
    let start = time(&value["start_time"])?;
    let duration = time(&value["duration"])?;
    if duration < Rational::ZERO {
        return Err(Error::Structure);
    }
    Ok((start, duration))
}

fn time_json(time: Rational, rate: FrameRate) -> Value {
    let value = Rational::new(rate.num().into(), rate.den().into())
        .and_then(|rate| time.checked_mul(rate))
        .map_or_else(|_| time.to_f64() * rate.fps(), Rational::to_f64);
    json!({"OTIO_SCHEMA": "RationalTime.1", "rate": rate.fps(), "value": value})
}

fn range_json(start: Rational, duration: Rational, rate: FrameRate) -> Value {
    json!({"OTIO_SCHEMA": "TimeRange.1", "start_time": time_json(start, rate),
        "duration": time_json(duration, rate)})
}

fn media_path(parent: &Path, target: &str) -> Option<PathBuf> {
    if target.is_empty() {
        return None;
    }
    let path = if let Some(uri) = target.strip_prefix("file://") {
        let local = uri.strip_prefix("localhost/").map_or_else(
            || {
                if uri.starts_with('/') {
                    uri.to_owned()
                } else {
                    format!("//{uri}")
                }
            },
            |local| format!("/{local}"),
        );
        let text = decode_path(&local)?;
        if cfg!(windows) && text.as_bytes().get(2) == Some(&b':') && text.starts_with('/') {
            text.get(1..)?.to_owned()
        } else {
            text
        }
    } else {
        if target.contains("://") {
            return None;
        }
        let written = lumit_core::connections::joined(parent, target);
        if target.contains('%') && !written.is_some_and(|path| path.is_file()) {
            decode_path(target).unwrap_or_else(|| target.to_owned())
        } else {
            target.to_owned()
        }
    };
    Some(if lumit_core::connections::local(&path) {
        parent.join(path)
    } else {
        path.into()
    })
}

fn decode_path(text: &str) -> Option<String> {
    let mut bytes = Vec::with_capacity(text.len());
    let mut uri = text.bytes();
    while let Some(byte) = uri.next() {
        if byte == b'%' {
            let high = char::from(uri.next()?).to_digit(16)?;
            let low = char::from(uri.next()?).to_digit(16)?;
            bytes.push((high * 16 + low) as u8);
        } else {
            bytes.push(byte);
        }
    }
    String::from_utf8(bytes).ok()
}

fn media_url(path: &Path) -> String {
    let path = path.to_string_lossy().replace('\\', "/");
    let path = path.strip_prefix("//?/UNC/").map_or_else(
        || path.strip_prefix("//?/").unwrap_or(&path).to_owned(),
        |path| format!("//{path}"),
    );
    let mut url = if path.starts_with("//") {
        "file:".to_owned()
    } else if path.starts_with('/') {
        "file://".to_owned()
    } else if path.as_bytes().get(1) == Some(&b':') {
        "file:///".to_owned()
    } else {
        String::new()
    };
    for byte in path.bytes() {
        use std::fmt::Write as _;
        if byte.is_ascii_alphanumeric() || b"/:._~-".contains(&byte) {
            url.push(char::from(byte));
        } else {
            let _ = write!(url, "%{byte:02X}");
        }
    }
    url
}
