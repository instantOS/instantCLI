//! Small helpers for bounded parallelism with deterministic output order.

use std::collections::VecDeque;
use std::panic;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread;

use crossbeam_channel::{Sender, bounded};

/// Upper bound on worker threads spawned for a batch of independent jobs.
const MAX_WORKERS: usize = 8;

fn worker_count(items: usize) -> usize {
    thread::available_parallelism()
        .map_or(1, |parallelism| parallelism.get())
        .min(items)
        .min(MAX_WORKERS)
}

/// Run `job` over every item and return the results in input order.
/// Workers pull work as they finish, regardless of earlier jobs still running.
pub fn map_ordered<T, R, F>(items: &[T], job: F) -> Vec<R>
where
    T: Sync,
    R: Send,
    F: Fn(&T) -> R + Sync,
{
    let workers = worker_count(items.len());
    if workers <= 1 {
        return items.iter().map(job).collect();
    }

    let next = AtomicUsize::new(0);
    let mut chunks: Vec<Vec<(usize, R)>> = Vec::with_capacity(workers);

    thread::scope(|scope| {
        let handles: Vec<_> = (0..workers)
            .map(|_| {
                let next = &next;
                let job = &job;
                scope.spawn(move || {
                    let mut local = Vec::new();
                    loop {
                        let index = next.fetch_add(1, Ordering::Relaxed);
                        let Some(item) = items.get(index) else {
                            break;
                        };
                        local.push((index, job(item)));
                    }
                    local
                })
            })
            .collect();

        for handle in handles {
            match handle.join() {
                Ok(local) => chunks.push(local),
                Err(panic) => panic::resume_unwind(panic),
            }
        }
    });

    let mut slots: Vec<Option<R>> = (0..items.len()).map(|_| None).collect();
    for (index, result) in chunks.into_iter().flatten() {
        slots[index] = Some(result);
    }

    slots
        .into_iter()
        .map(|slot| slot.expect("every item is processed exactly once"))
        .collect()
}

/// Run jobs in parallel and deliver results on the caller's thread in input order.
/// The number of pending results is capped at the worker count. On callback
/// error, workers finish in-progress jobs and skip any remaining work.
pub fn try_for_each_ordered<T, R, E>(
    items: &[T],
    job: impl Fn(&T) -> R + Sync,
    mut on_result: impl FnMut(R) -> Result<(), E>,
) -> Result<(), E>
where
    T: Sync,
    R: Send,
{
    let workers = worker_count(items.len());

    if workers <= 1 {
        return items.iter().map(job).try_for_each(on_result);
    }

    run_ordered(items, workers, &job, &mut on_result)
}

fn run_ordered<T, R, E>(
    items: &[T],
    workers: usize,
    job: &(impl Fn(&T) -> R + Sync),
    on_result: &mut impl FnMut(R) -> Result<(), E>,
) -> Result<(), E>
where
    T: Sync,
    R: Send,
{
    let cancelled = AtomicBool::new(false);
    thread::scope(|scope| {
        let (jobs, queue) = bounded::<(&T, Sender<R>)>(workers);
        for _ in 0..workers {
            let queue = queue.clone();
            let cancelled = &cancelled;
            scope.spawn(move || {
                for (item, result) in queue {
                    if cancelled.load(Ordering::Relaxed) || result.send(job(item)).is_err() {
                        break;
                    }
                }
            });
        }
        drop(queue);

        let enqueue = |item| {
            let (send, receive) = bounded(1);
            // Workers stay alive until the job queue is closed or a job panics.
            assert!(jobs.send((item, send)).is_ok(), "parallel workers stopped");
            receive
        };
        let mut items = items.iter();
        let mut pending: VecDeque<_> = items.by_ref().take(workers).map(enqueue).collect();

        while let Some(result) = pending.pop_front() {
            if let Err(error) = on_result(result.recv().expect("parallel job panicked")) {
                cancelled.store(true, Ordering::Relaxed);
                return Err(error);
            }
            if let Some(item) = items.next() {
                pending.push_back(enqueue(item));
            }
        }

        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn preserves_input_order() {
        let items: Vec<u32> = (0..64).collect();
        let results = map_ordered(&items, |item| {
            std::thread::yield_now();
            item * 2
        });

        assert_eq!(
            results,
            items.iter().map(|item| item * 2).collect::<Vec<_>>()
        );
    }

    #[test]
    fn handles_empty_input() {
        let items: Vec<u32> = Vec::new();
        let results = map_ordered(&items, |item| *item);
        assert!(results.is_empty());
    }

    #[test]
    fn processes_every_item_exactly_once() {
        let items: Vec<u32> = (0..1000).collect();
        let count = AtomicUsize::new(0);

        let results = map_ordered(&items, |item| {
            count.fetch_add(1, Ordering::Relaxed);
            *item
        });

        assert_eq!(count.load(Ordering::Relaxed), items.len());
        assert_eq!(results, items);
    }

    #[test]
    fn emits_ready_results_before_later_jobs_finish() {
        let (emit, emitted) = bounded(1);
        let mut results = Vec::new();

        run_ordered(
            &[0, 1, 2],
            2,
            &|&item| {
                if item == 1 {
                    emitted.recv_timeout(Duration::from_secs(5)).unwrap();
                }
                item
            },
            &mut |result| {
                results.push(result);
                if result == 0 {
                    emit.send(()).unwrap();
                }
                Ok::<_, ()>(())
            },
        )
        .unwrap();

        assert_eq!(results, vec![0, 1, 2]);
    }

    #[test]
    fn callback_error_stops_scheduling_more_jobs() {
        let result = run_ordered(
            &[0, 1, 2, 3],
            2,
            &|&item| {
                assert!(item < 2, "unexpectedly scheduled job {item}");
                item
            },
            &mut |_| Err("stop"),
        );

        assert_eq!(result, Err("stop"));
    }
}
