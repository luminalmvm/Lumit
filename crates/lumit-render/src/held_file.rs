use std::sync::{Mutex, MutexGuard, PoisonError};

pub(crate) struct HeldFile<T: 'static> {
    held: Mutex<Option<T>>,
    turn: Mutex<()>,
    read: fn() -> T,
    write: fn(&T) -> Result<(), String>,
}

fn lock<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(PoisonError::into_inner)
}

impl<T: Clone> HeldFile<T> {
    pub const fn new(read: fn() -> T, write: fn(&T) -> Result<(), String>) -> Self {
        Self {
            held: Mutex::new(None),
            turn: Mutex::new(()),
            read,
            write,
        }
    }

    pub fn get(&self) -> T {
        let held = lock(&self.held).clone();
        held.unwrap_or_else(self.read)
    }

    pub fn refresh(&self) {
        let _turn = lock(&self.turn);
        let read = (self.read)();
        *lock(&self.held) = Some(read);
    }

    pub fn change(&self, edit: impl FnOnce(&mut T) -> Result<(), String>) -> Result<(), String> {
        let _turn = lock(&self.turn);
        let mut now = (self.read)();
        edit(&mut now)?;
        (self.write)(&now)?;
        if let Some(held) = &mut *lock(&self.held) {
            *held = now;
        }
        Ok(())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    static DISK: Mutex<(u32, u32)> = Mutex::new((1, 0));

    fn read() -> u32 {
        let mut disk = DISK.lock().unwrap();
        disk.1 += 1;
        disk.0
    }

    fn write(value: &u32) -> Result<(), String> {
        if *value > 9 {
            return Err("full".into());
        }
        DISK.lock().unwrap().0 = *value;
        Ok(())
    }

    #[test]
    fn a_held_file_is_read_ahead_and_changed_from_what_is_on_disk() {
        let file = HeldFile::new(read, write);
        let reads = || DISK.lock().unwrap().1;
        assert_eq!((file.get(), file.get(), reads()), (1, 1, 2));
        file.refresh();
        assert_eq!((file.get(), file.get(), reads()), (1, 1, 3));

        DISK.lock().unwrap().0 = 5;
        assert_eq!(file.get(), 1);
        let add = |n: u32| {
            file.change(|now| {
                *now += n;
                Ok(())
            })
        };
        add(2).unwrap();
        assert_eq!((file.get(), DISK.lock().unwrap().0), (7, 7));
        assert!(add(9).is_err());
        assert_eq!((file.get(), DISK.lock().unwrap().0), (7, 7));
    }
}
