use std::cell::Cell;
use std::thread::{Builder, JoinHandle};

const STACK: usize = 32 << 20;
const EXPRESSIONS: usize = 4 << 20;
const READY: usize = 1 << 20;

thread_local!(static ROOMY: Cell<bool> = const { Cell::new(false) });

pub fn start<T: Send + 'static>(
    name: &str,
    work: impl FnOnce() -> T + Send + 'static,
) -> std::io::Result<JoinHandle<T>> {
    let thread = Builder::new().name(name.into()).stack_size(STACK);
    thread.spawn(move || {
        settle_in();
        work()
    })
}

pub fn within<T: Send>(work: impl FnOnce() -> T + Send) -> Option<T> {
    if cfg!(target_arch = "wasm32") || ROOMY.get() {
        return Some(work());
    }
    let mut work = Some(work);
    let ended = std::thread::scope(|scope| {
        let thread = Builder::new().name("lumit-drawing".into());
        let thread = thread.stack_size(STACK).spawn_scoped(scope, || {
            settle_in();
            work.take().map(|work| work())
        });
        thread.ok().map(|thread| thread.join())
    });
    match ended {
        Some(Ok(made)) => made,
        Some(Err(panic)) => std::panic::resume_unwind(panic),
        None => work.map(|work| work()),
    }
}

fn settle_in() {
    touch();
    lumit_core::expression::give_stack_room(EXPRESSIONS);
    ROOMY.set(true);
}

#[inline(never)]
fn touch() {
    let mut room = [0u8; READY];
    std::hint::black_box(&mut room);
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::panic)]
mod tests {
    use super::*;

    #[inline(never)]
    fn sink(depth: usize) -> usize {
        let mut held = [0u8; 64 << 10];
        std::hint::black_box(&mut held);
        match depth {
            0 => 0,
            _ => sink(depth - 1) + usize::from(held[depth]) + 1,
        }
    }

    #[test]
    fn a_drawing_thread_keeps_its_name_and_has_room_for_twenty_megabytes() {
        let name = || std::thread::current().name().map(str::to_owned);
        let drawn = start("lumit-viewer", move || (name(), sink(320)));
        let (named, deep) = drawn.unwrap().join().unwrap();
        assert_eq!(named.as_deref(), Some("lumit-viewer"));
        assert_eq!(deep, 320);
    }

    #[test]
    fn work_done_within_answers_here_and_stays_on_one_thread() {
        let words = String::from("borrowed");
        let here = || std::thread::current().id();
        let (long, outer, inner) =
            within(|| (sink(320) + words.len(), here(), within(here))).unwrap();
        assert_eq!(long, 328);
        assert_ne!(outer, here());
        assert_eq!(inner, Some(outer));
        let panicked = std::panic::catch_unwind(|| within::<()>(|| panic!("stopped")));
        assert_eq!(
            panicked.unwrap_err().downcast_ref::<&str>(),
            Some(&"stopped")
        );
    }
}
