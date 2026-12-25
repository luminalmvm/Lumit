use std::time::Duration;

use crate::flag;

pub const DESCRIBE_ENV: &str = "LUMIT_TESTPLUG_HANG_DESCRIBE";

pub(crate) fn describe() {
    while flag(DESCRIBE_ENV).is_some_and(|value| value != 0.0) {
        std::thread::sleep(Duration::from_secs(1));
    }
}
