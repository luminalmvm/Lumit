//! `lumit-media-broker`, the program an Illustrator file is read in.
//!
//! # In plain terms
//!
//! Lumit starts one of these to read an `.ai` file and waits for its answer.
//! The file is a stranger's bytes, and a bad one can ask for more memory or
//! time than there is. Here that ends this program and nothing
//! else: Lumit holds it to a memory cap and a deadline, and reports an error
//! when it fails.
//!
//! It answers its arguments and exits, or with `ai-serve` reads requests in.
//! What it is asked and what it answers are in `lumit_media::ai`.

use std::ffi::OsString;
use std::process::ExitCode;

fn main() -> ExitCode {
    lumit_tether::end_with_parent();
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    match lumit_media::ai::helper::serve(&args, &mut std::io::stdout().lock()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("{why}");
            ExitCode::FAILURE
        }
    }
}
