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
            thread::Builder::new().name(format!("autocomp-{}", index + 1)).spawn(move || loop {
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

/// Compresses a bounded group in parallel and returns its results in input order.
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
    if items.is_empty() {
        return Ok(());
    }
    let group_size = items.len().div_ceil(pool()?.size);
    let mut items = items.into_iter();
    let mut pending = Vec::new();
    while items.len() > 0 {
        let group: Vec<_> = items.by_ref().take(group_size).collect();
        let (init, encode) = (init.clone(), encode.clone());
        pending.push(submit(move || {
            let mut state = init();
            group.into_iter().map(|item| encode(&mut state, item)).collect::<io::Result<Vec<_>>>()
        })?);
    }
    for group in pending {
        for item in result(group)? {
            consume(item)?;
        }
    }
    Ok(())
}
