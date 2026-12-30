//! Throttled progress reporting for multi-pass encoders.

use std::time::{Duration, Instant};

/// Receives `(pass, passes, done, total)`.
///
/// A `total` of zero means the current pass is finishing. `pass` can exceed `passes` when an
/// optional extra pass runs.
pub(crate) type ProgressCallback<'a> = &'a mut dyn FnMut(u32, u32, u64, u64);

const UPDATE_INTERVAL: Duration = Duration::from_millis(300);

pub(crate) struct PassProgress<'a> {
    report: Option<ProgressCallback<'a>>,
    number: u32,
    passes: u32,
    done: u64,
    total: u64,
    last_update: Instant,
}

impl<'a> PassProgress<'a> {
    pub(crate) fn new(report: Option<ProgressCallback<'a>>, passes: u32) -> Self {
        Self { report, number: 1, passes, done: 0, total: 0, last_update: Instant::now() }
    }

    pub(crate) fn is_reporting(&self) -> bool {
        self.report.is_some()
    }

    pub(crate) fn start_pass(&mut self, number: u32) {
        self.number = number;
    }

    pub(crate) fn begin(&mut self, total: u64) {
        self.total = total;
        self.done = 0;
        self.emit(0, total);
    }

    pub(crate) fn advance(&mut self, size: usize) {
        if self.report.is_none() || self.done == self.total {
            return;
        }
        self.done = self.done.saturating_add(size as u64).min(self.total);
        if self.done == self.total {
            self.emit(0, 0);
        } else if self.last_update.elapsed() >= UPDATE_INTERVAL {
            self.emit(self.done, self.total);
        }
    }

    fn emit(&mut self, done: u64, total: u64) {
        if let Some(report) = &mut self.report {
            report(self.number, self.passes, done, total);
            self.last_update = Instant::now();
        }
    }
}
