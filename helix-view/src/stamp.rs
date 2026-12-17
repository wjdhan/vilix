//! The time things were set at, by which the state file merges what
//! several instances leave (`helix-term/src/vim/persist.rs`).

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static LAST: AtomicU64 = AtomicU64::new(0);

/// Nanoseconds since the Unix epoch. No two calls in one process give the
/// same number, and a later call gives a greater one.
pub fn now() -> u64 {
    let clock = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_nanos() as u64);
    let mut last = LAST.load(Ordering::Relaxed);
    loop {
        let next = clock.max(last + 1);
        match LAST.compare_exchange_weak(last, next, Ordering::Relaxed, Ordering::Relaxed) {
            Ok(_) => return next,
            Err(seen) => last = seen,
        }
    }
}

#[cfg(test)]
mod test {
    #[test]
    fn a_later_time_is_greater() {
        let times: Vec<u64> = (0..1000).map(|_| super::now()).collect();
        assert!(times.windows(2).all(|pair| pair[0] < pair[1]));
    }
}
