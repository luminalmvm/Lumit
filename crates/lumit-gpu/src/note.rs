//! Console diagnostics that cannot take the application down.
//!
//! # In plain terms
//!
//! `eprintln!` looks harmless, and is not. It writes to the console the process
//! was started with, and when nothing is listening any more — a Windows GUI
//! build whose console has gone, a `flutter run` that has been closed — the
//! write fails, and the standard macros answer a failed write by panicking.
//! This crate reports a lost device and an uncaptured wgpu error from inside
//! callbacks the driver invokes, where a panic is the end of the session.
//!
//! A note nobody can hear is not worth a crash. [`note!`] writes the same line
//! and drops the error. `lumit-bridge` carries the same macro for the same
//! reason; the two crates share no dependency, and eight lines twice is a
//! cheaper answer than an edge from this crate to another.

use std::fmt::Arguments;
use std::io::Write;

macro_rules! note {
    ($($arg:tt)*) => {
        $crate::note::write_line(&mut std::io::stderr(), format_args!($($arg)*))
    };
}

/// The write itself: a closed pipe does not panic.
pub(crate) fn write_line(out: &mut impl Write, args: Arguments<'_>) {
    let _ = writeln!(out, "{args}");
}
