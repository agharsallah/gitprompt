//! Keeping the prompt index up to date without blocking: start-up and reads index a small backlog
//! themselves, and a daemon ([`crate::options::IndexSteps`]) leaves a large one (a rules change, a
//! long downtime) to its background indexer, [`Service::keep_index`]. That one indexes in steps,
//! one transaction each, oldest prompt first, so the dashboard answers from the start, shows the
//! prompts indexed so far and reloads as more arrive, ingest goes on between two steps, and a
//! restart goes on where the last one stopped.

use tokio_util::sync::CancellationToken;

use gitprompt_insights::indexer::{Indexer, Progress};

use super::{Inner, Service};
use crate::bus::Notice;
use crate::error::ApiResult;

/// The background indexer asks open dashboards to reload once per this many prompts indexed (and
/// once at the end), so a page fills in as the index does without reloading at every step.
const RELOAD_EVERY: usize = 200;

impl Inner {
    /// Bring the index up to date for a read (`always`: start-up's catch-up, which also moves the
    /// telemetry watermark). With [`crate::AppOptions::index_steps`], a larger backlog than `inline`
    /// is left to the background indexer, which is woken.
    pub(super) fn update_index(&self, indexer: &Indexer, always: bool) -> ApiResult<()> {
        let Some(steps) = self.options.index_steps else {
            if always {
                indexer.catch_up(&self.store)?;
            } else {
                indexer.ensure(&self.store)?;
            }
            return Ok(());
        };
        let progress =
            if always { indexer.catch_up_within(&self.store, steps.inline)? } else { indexer.ensure_within(&self.store, steps.inline)? };
        if progress.left > 0 {
            self.index_wake.notify_one();
        }
        Ok(())
    }

    /// One step of the background indexer, with the current specs and private terms.
    fn index_step(&self, step: usize) -> ApiResult<Progress> {
        let set = self.spec_set();
        Ok(self.indexer(&set).step(&self.store, step)?)
    }
}

impl Service {
    /// Bring the prompt index up to date (start-up does this before the first page). Unlike the
    /// update before each read, this always runs the update transaction once
    /// (`Indexer::catch_up`), which moves the telemetry watermark to the newest event. In a daemon,
    /// a large backlog is left to [`Self::keep_index`] instead, so the start does not wait for it.
    pub async fn ensure_index(&self) -> ApiResult<()> {
        self.run(|inner| {
            let set = inner.spec_set();
            inner.update_index(&inner.indexer(&set), true)
        })
        .await
    }

    /// The background indexer, until `stop`: index the backlog in steps, then wait for a read to
    /// leave another one. Returns at once without [`crate::AppOptions::index_steps`] (every read
    /// indexes all it needs then).
    pub async fn keep_index(&self, stop: CancellationToken) {
        let Some(steps) = self.inner.options.index_steps else { return };
        loop {
            self.index_backlog(steps.step, &stop).await;
            tokio::select! {
                () = stop.cancelled() => return,
                () = self.inner.index_wake.notified() => {}
            }
        }
    }

    /// Steps of `step` prompts until none is left, a step fails (logged; the next read wakes the
    /// indexer again) or `stop`, which waits for the step under way only.
    async fn index_backlog(&self, step: usize, stop: &CancellationToken) {
        let mut indexed = 0;
        let mut unreloaded = 0;
        while !stop.is_cancelled() {
            let progress = match self.run(move |inner| inner.index_step(step)).await {
                Ok(progress) => progress,
                Err(e) => return tracing::warn!(error = %e, indexed, "the background prompt indexer stopped"),
            };
            if indexed == 0 && progress.left > 0 {
                tracing::info!(left = progress.left + progress.indexed, "indexing prompts in the background");
            }
            indexed += progress.indexed;
            unreloaded += progress.indexed;
            if progress.left == 0 {
                return self.indexed_backlog(indexed);
            }
            if unreloaded >= RELOAD_EVERY {
                unreloaded = 0;
                self.inner.bus.publish(Notice::default());
            }
        }
    }

    /// The backlog is indexed: say so, and have open pages reload once more (not after a step that
    /// found nothing to do, the usual case when a read woke the indexer for a backlog done since).
    fn indexed_backlog(&self, indexed: usize) {
        if indexed > 0 {
            tracing::info!(indexed, "the prompt index is up to date");
            self.inner.bus.publish(Notice::default());
        }
    }
}
