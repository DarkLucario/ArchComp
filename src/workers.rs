//! One process-wide thread pool shared by every encoder.

use std::{
    io,
    panic::{self, AssertUnwindSafe},
    sync::{mpsc, Arc, Mutex, OnceLock},
    thread,
};

pub(crate) const LIMIT: usize = 5;
type Job = Box<dyn FnOnce() + Send>;

struct Pool {
    queue: mpsc::Sender<Job>,
    size: usize,
}

static POOL: OnceLock<io::Result<Pool>> = OnceLock::new();

fn pool() -> io::Result<&'static Pool> {
    POOL.get_or_init(|| {
        let size = thread::available_parallelism().map_or(1, |count| count.get().min(LIMIT));
        let (queue, jobs) = mpsc::channel::<Job>();
        let jobs = Arc::new(Mutex::new(jobs));
        for index in 0..size {
            let jobs = Arc::clone(&jobs);
            thread::Builder::new().name(format!("archcomp-{}", index + 1)).spawn(move || loop {
                let next = jobs.lock().unwrap().recv();
                match next {
                    Ok(job) => {
                        let _ = panic::catch_unwind(AssertUnwindSafe(job));
                    }
                    Err(_) => break,
                }
            })?;
        }
        Ok(Pool { queue, size })
    })
    .as_ref()
    .map_err(|error| io::Error::new(error.kind(), error.to_string()))
}

pub(crate) fn submit<T: Send + 'static>(
    job: impl FnOnce() -> io::Result<T> + Send + 'static,
) -> io::Result<mpsc::Receiver<io::Result<T>>> {
    let (sender, receiver) = mpsc::sync_channel(1);
    pool()?
        .queue
        .send(Box::new(move || {
            let _ = sender.send(job());
        }))
        .map_err(|_| io::Error::other("Compression workers stopped."))?;
    Ok(receiver)
}

pub(crate) fn result<T>(receiver: mpsc::Receiver<io::Result<T>>) -> io::Result<T> {
    receiver.recv().map_err(|_| io::Error::other("A compression worker stopped unexpectedly."))?
}

/// Compresses a bounded group in parallel and consumes the results in input order.
///
/// Workers take one item at a time, so a slow item does not hold back the others.
pub(crate) fn ordered<T, U, S>(
    items: Vec<T>,
    init: impl Fn() -> S + Clone + Send + 'static,
    encode: impl Fn(&mut S, T) -> io::Result<U> + Clone + Send + 'static,
    mut consume: impl FnMut(U) -> io::Result<()>,
) -> io::Result<()>
where
    T: Send + 'static,
    U: Send + 'static,
{
    let count = items.len();
    let items = Arc::new(Mutex::new(items.into_iter().enumerate()));
    let mut pending = Vec::new();
    for _ in 0..count.min(pool()?.size) {
        let (items, init, encode) = (Arc::clone(&items), init.clone(), encode.clone());
        pending.push(submit(move || {
            let mut state = init();
            let mut encoded = Vec::new();
            loop {
                let next = items.lock().unwrap().next();
                let Some((index, item)) = next else { return Ok(encoded) };
                encoded.push((index, encode(&mut state, item)?));
            }
        })?);
    }
    let mut encoded: Vec<Option<U>> = (0..count).map(|_| None).collect();
    for worker in pending {
        for (index, item) in result(worker)? {
            encoded[index] = Some(item);
        }
    }
    for item in encoded {
        consume(item.ok_or_else(|| io::Error::other("A compression result is missing."))?)?;
    }
    Ok(())
}
