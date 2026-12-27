use std::process::Child;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

pub const PATIENCE: Duration = Duration::from_secs(60);

const LOOK: Duration = Duration::from_millis(100);

pub fn first_word<T>(child: &mut Child, words: &Receiver<T>, patience: Duration) -> Option<T> {
    let began = Instant::now();
    loop {
        let left = patience.saturating_sub(began.elapsed());
        match words.recv_timeout(left.min(LOOK)) {
            Ok(word) => return Some(word),
            Err(RecvTimeoutError::Timeout)
                if !left.is_zero() && matches!(child.try_wait(), Ok(None)) => {}
            Err(_) => return words.try_recv().ok(),
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use std::process::{Command, Stdio};
    use std::sync::mpsc;

    fn waiting_on_its_input() -> Child {
        let mut command = if cfg!(windows) {
            let mut findstr = Command::new("findstr");
            findstr.arg("x");
            findstr
        } else {
            Command::new("cat")
        };
        command.stdin(Stdio::piped()).stdout(Stdio::null());
        command.spawn().unwrap()
    }

    #[test]
    fn a_slow_start_is_waited_for_and_a_dead_program_is_not() {
        let mut child = waiting_on_its_input();
        let (tx, rx) = mpsc::channel();
        let late = std::thread::spawn(move || {
            std::thread::sleep(LOOK * 4);
            tx.send(7).unwrap();
        });
        assert_eq!(first_word(&mut child, &rx, PATIENCE), Some(7));
        late.join().unwrap();

        let (_held, silent) = mpsc::channel::<i32>();
        let began = Instant::now();
        assert_eq!(first_word(&mut child, &silent, LOOK * 2), None);
        child.kill().unwrap();
        child.wait().unwrap();
        assert_eq!(first_word(&mut child, &silent, PATIENCE), None);
        assert!(began.elapsed() < PATIENCE / 2);
    }
}
