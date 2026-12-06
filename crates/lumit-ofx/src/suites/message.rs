use std::ffi::{c_char, c_int, c_void};
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

use crate::ffi::{message_types, OfxMessageSuiteV1, OfxMessageSuiteV2};
use crate::host::{state, HostMessage};
use crate::status::Status;
use crate::suites::{cstr, guard_code};

pub static SUITE: OfxMessageSuiteV1 = OfxMessageSuiteV1 { message };

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Reply {
    Yes,
    No,
    Default,
}

impl Reply {
    const fn status(self) -> Status {
        match self {
            Self::Yes => Status::ReplyYes,
            Self::No => Status::ReplyNo,
            Self::Default => Status::ReplyDefault,
        }
    }
}

pub struct Question<'a> {
    pub plugin: &'a str,
    pub text: &'a str,
}

type Asker = Box<dyn Fn(&Question<'_>) -> Option<Reply> + Send + Sync>;

static ASKER: OnceLock<Asker> = OnceLock::new();

pub fn ask_with(asker: impl Fn(&Question<'_>) -> Option<Reply> + Send + Sync + 'static) {
    let _ = ASKER.set(Box::new(asker));
}

#[must_use]
pub fn ask(question: &Question<'_>) -> Option<Reply> {
    ASKER.get().and_then(|asker| asker(question))
}

/// Version 2: the same `message`, plus a persistent one. A persistent message
/// is one the plugin wants shown until it says otherwise — an unlicensed
/// plugin's "trial", a missing file's name — and this host has one place for
/// that already: the badge, which reads the message log (docs/12 §2.2). So a
/// persistent message is filed like any other and clearing it is a no-op the
/// spec allows; nothing stays up that the badge was not already showing.
pub static SUITE_V2: OfxMessageSuiteV2 = OfxMessageSuiteV2 {
    message,
    set_persistent_message: message,
    clear_persistent_message,
};

unsafe extern "C" fn clear_persistent_message(_handle: *mut c_void) -> c_int {
    guard_code(|| Status::Ok)
}

unsafe extern "C" fn message(
    _handle: *mut c_void,
    message_type: *const c_char,
    message_id: *const c_char,
    format: *const c_char,
) -> c_int {
    guard_code(|| {
        // A message with an unreadable type or text is not worth failing an
        // action over; it is dropped and the plugin is told the message was
        // handled, because there is nothing it could do about it.
        // SAFETY: OFX string arguments, each checked for null inside `cstr`.
        let message_type = unsafe { cstr(message_type) }.unwrap_or_default();
        // SAFETY: as above; the identifier is optional and often null.
        let message_id = unsafe { cstr(message_id) }.unwrap_or_default();
        // SAFETY: as above.
        let text = unsafe { cstr(format) }.unwrap_or_default();

        if message_type == message_types::QUESTION {
            if let Some(reply) = ask(&Question { plugin: "", text }) {
                return reply.status();
            }
        }
        state().push_message(HostMessage {
            message_type: message_type.to_owned(),
            message_id: message_id.to_owned(),
            text: text.to_owned(),
        });

        if message_type == message_types::QUESTION {
            Status::ReplyDefault
        } else {
            Status::Ok
        }
    })
}
