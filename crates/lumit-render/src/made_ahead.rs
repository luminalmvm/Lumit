use std::sync::mpsc::{sync_channel, Receiver};

const WAITING: usize = 2;

pub(crate) fn made_ahead<T: Send, R>(
    count: usize,
    mut make: impl FnMut(usize) -> T + Send,
    take: impl FnOnce(Receiver<T>) -> R,
) -> R {
    std::thread::scope(|scope| {
        let (made, taken) = sync_channel(WAITING);
        scope.spawn(move || (0..count).all(|n| made.send(make(n)).is_ok()));
        take(taken)
    })
}

#[cfg(test)]
mod tests {
    use super::made_ahead;

    #[test]
    fn everything_arrives_in_order_and_stopping_early_ends_the_maker() {
        let all: Vec<usize> = made_ahead(50, |n| n * 2, |from| from.iter().collect());
        assert_eq!(all, (0..50).map(|n| n * 2).collect::<Vec<_>>());
        let mut made = 0;
        let some = made_ahead(
            1000,
            |n| {
                made = n;
                n
            },
            |from| from.iter().take(3).sum::<usize>(),
        );
        assert_eq!(some, 3);
        assert!(made < 10);
    }
}
