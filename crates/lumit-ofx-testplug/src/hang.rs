use std::time::Duration;

pub const MARK: &str = "hang";

fn marked() -> bool {
    let binary = std::env::args_os().nth(1).map(std::path::PathBuf::from);
    binary.is_some_and(|binary| binary.with_extension(MARK).exists())
}

pub(crate) fn describe() {
    while marked() {
        std::thread::sleep(Duration::from_millis(200));
    }
}
