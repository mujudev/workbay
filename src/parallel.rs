//! A small worker pool for running slow, independent jobs (git and gh calls) at once.

use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;

/// Upper bound on concurrent jobs. The work is I/O bound (subprocesses, network), so
/// this is about not overwhelming remotes, not about CPU count.
pub const MAX_JOBS: usize = 8;

/// Applies `job` to every item using up to `max_jobs` threads, and returns the results
/// in the order of `items`.
pub fn map<T, R>(items: &[T], max_jobs: usize, job: impl Fn(&T) -> R + Sync) -> Vec<R>
where
    T: Sync,
    R: Send,
{
    if items.len() <= 1 {
        return items.iter().map(job).collect();
    }
    let next = AtomicUsize::new(0);
    let results: Mutex<Vec<Option<R>>> = Mutex::new(items.iter().map(|_| None).collect());
    let workers = max_jobs.clamp(1, items.len());
    thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| {
                loop {
                    let index = next.fetch_add(1, Ordering::Relaxed);
                    let Some(item) = items.get(index) else {
                        break;
                    };
                    let result = job(item);
                    results
                        .lock()
                        .expect("a worker panicked while holding the results lock")[index] =
                        Some(result);
                }
            });
        }
    });
    results
        .into_inner()
        .expect("a worker panicked while holding the results lock")
        .into_iter()
        .map(|result| result.expect("every item was processed"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_input_order() {
        let items: Vec<u64> = (0..50).collect();
        let doubled = map(&items, 4, |n| {
            thread::sleep(std::time::Duration::from_millis(50 - n));
            n * 2
        });
        assert_eq!(doubled, items.iter().map(|n| n * 2).collect::<Vec<u64>>());
    }

    #[test]
    fn handles_empty_and_single_inputs() {
        assert_eq!(map(&[] as &[u8], 4, |n| *n), Vec::<u8>::new());
        assert_eq!(map(&[7], 4, |n| n + 1), vec![8]);
    }
}
