use std::time::Duration;

use lumit_ofx::status::{OfxStatus, Status};

pub const MARK: &str = "hang";
pub const MAKE_MARK: &str = "hang-make";

fn wait_while_marked(mark: &str) {
    let Some(binary) = std::env::args_os().nth(1).map(std::path::PathBuf::from) else {
        return;
    };
    while binary.with_extension(mark).exists() {
        std::thread::sleep(Duration::from_millis(200));
    }
}

pub(crate) fn describe() {
    wait_while_marked(MARK);
}

pub(crate) fn make() -> OfxStatus {
    wait_while_marked(MAKE_MARK);
    Status::Ok.code()
}
