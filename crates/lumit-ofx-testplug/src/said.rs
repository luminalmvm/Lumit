use std::ffi::{CStr, CString};

use lumit_ofx::ffi::OfxMessageSuiteV1;

use crate::{flag, suite, MESSAGE_SPAM_ENV};

const ASK_ENV: &str = "LUMIT_TESTPLUG_ASK";

pub(crate) fn speak() {
    let count = flag(MESSAGE_SPAM_ENV).unwrap_or(0.0);
    let asks = flag(ASK_ENV).is_some();
    if count <= 0.0 && !asks {
        return;
    }
    // SAFETY: `OfxMessageSuiteV1` is what the host declares for this name.
    let Some(suite) = (unsafe { suite::<OfxMessageSuiteV1>(c"OfxMessageSuite") }) else {
        return;
    };
    let say = |kind: &CStr, text: &CStr| {
        // SAFETY: the host's own function, given strings that outlive it.
        unsafe {
            (suite.message)(
                std::ptr::null_mut(),
                kind.as_ptr(),
                c"".as_ptr(),
                text.as_ptr(),
            )
        }
    };
    let mut sent = 0.0;
    while sent < count {
        say(
            c"OfxMessageLog",
            c"lumit-ofx-testplug says this rather a lot",
        );
        sent += 1.0;
    }
    if asks {
        let reply = say(c"OfxMessageQuestion", c"Go on?");
        if let Ok(heard) = CString::new(format!("answered {reply}")) {
            say(c"OfxMessageLog", &heard);
        }
    }
}
