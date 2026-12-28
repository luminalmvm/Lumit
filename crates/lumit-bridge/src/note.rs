//! Console diagnostics that cannot take the application down.
//!
//! # In plain terms
//!
//! `println!` looks harmless, and is not. It writes to the console the process
//! was started with, and when nothing is listening any more — a Windows GUI
//! build whose console has gone, a `flutter run` that has been closed — the
//! write fails; the standard macros answer a failed write by panicking. Inside
//! a `#[frb(sync)]` call that panic crosses into Dart as a `PanicException`, so
//! switching the render-time measurements *off* reported a crash instead of
//! switching anything off.
//!
//! A note nobody can hear is not worth a crash. [`note!`] writes the same line
//! and drops the error: the diagnostic is a courtesy, the edit session is not.
//! Every diagnostic line in this crate goes through it, and
//! `tests/no_panicking_prints.rs` fails the build if a `println!` creeps back.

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
