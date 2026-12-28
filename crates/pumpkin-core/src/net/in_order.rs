//! Commands and chat messages of a player, one after the other.

use std::{
    collections::VecDeque,
    sync::{Mutex, MutexGuard, PoisonError},
};

use crate::plugin::BoxFuture;

type Job = BoxFuture<'static, ()>;

#[derive(Default)]
struct Waiting {
    jobs: VecDeque<Job>,
    running: bool,
}

/// Runs the jobs of one player in the order they arrived, like vanilla's server thread does.
#[derive(Default)]
pub struct InOrder(Mutex<Waiting>);

impl InOrder {
    fn lock(&self) -> MutexGuard<'_, Waiting> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Adds a job. If this returns `true`, the caller must start [`Self::run`].
    #[must_use]
    pub fn push(&self, job: impl Future<Output = ()> + Send + 'static) -> bool {
        let mut waiting = self.lock();
        waiting.jobs.push_back(Box::pin(job));
        !std::mem::replace(&mut waiting.running, true)
    }

    fn next(&self) -> Option<Job> {
        let mut waiting = self.lock();
        let job = waiting.jobs.pop_front();
        waiting.running = job.is_some();
        job
    }

    /// Runs the waiting jobs until none is left.
    pub async fn run(&self) {
        /// Lets the next job start a new run if this one panics or is dropped.
        struct Running<'a>(&'a InOrder, bool);
        impl Drop for Running<'_> {
            fn drop(&mut self) {
                if !self.1 {
                    self.0.lock().running = false;
                }
            }
        }

        let mut running = Running(self, false);
        while let Some(job) = self.next() {
            job.await;
        }
        running.1 = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn start(queue: &Arc<InOrder>, job: impl Future<Output = ()> + Send + 'static) {
        if queue.push(job) {
            let queue = queue.clone();
            tokio::spawn(async move { queue.run().await });
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn jobs_run_in_the_order_they_arrived() {
        let (queue, done) = (Arc::new(InOrder::default()), Arc::new(Mutex::new(vec![])));
        let (sender, finished) = tokio::sync::oneshot::channel();
        for number in 0..500 {
            let done = done.clone();
            start(&queue, async move {
                tokio::task::yield_now().await;
                done.lock().unwrap().push(number);
            });
        }
        start(&queue, async move { sender.send(()).unwrap() });
        finished.await.unwrap();
        assert!(done.lock().unwrap().iter().copied().eq(0..500));
    }

    #[tokio::test]
    async fn a_job_that_panics_does_not_stop_the_later_ones() {
        let queue = Arc::new(InOrder::default());
        assert!(queue.push(async { panic!("on purpose") }));
        let run = queue.clone();
        assert!(tokio::spawn(async move { run.run().await }).await.is_err());

        let (sender, finished) = tokio::sync::oneshot::channel();
        start(&queue, async move { sender.send(()).unwrap() });
        finished.await.unwrap();
    }
}
