//! Bringing the index up to date: whole ([`Indexer::ensure`], [`Indexer::catch_up`]), or in steps
//! when the backlog is large ([`Indexer::ensure_within`], [`Indexer::step`]).
//!
//! A rules change reindexes every prompt, and a long downtime can leave many unindexed. Done in one
//! transaction, that holds the writer, and whoever waits for it, for minutes. So a bounded update
//! does the work only when it is small. A larger backlog is left to [`Indexer::step`], which a
//! background task calls until nothing is left. A rules change then empties the index at once and
//! the steps fill it oldest first, each in its own transaction:
//!
//! * ingest and reads go on between two steps, and reads see the prompts indexed so far;
//! * a committed step survives a restart: the next start goes on from the newest indexed prompt
//!   (`PromptIndex::unindexed`), with the version already stamped.

use gitprompt_core::Result;
use gitprompt_store::Store;

use super::Indexer;
use crate::derivations::{COMMAND_EVENT, METRIC_PREFIX};

/// What a bounded update did, and what it left for later steps.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Progress {
    /// Prompts (re)indexed.
    pub indexed: usize,
    /// Unindexed prompts left.
    pub left: usize,
}

impl Indexer {
    /// Bring the index up to date; cheap when nothing changed, so it runs before every read. A
    /// different stored version rebuilds; otherwise new telemetry is indexed, then the unindexed
    /// prompts and the prompts of marked turns are reindexed. Returns the prompts (re)indexed.
    ///
    /// Every dashboard read calls this, so it looks first, on a read connection, and takes the
    /// writer only when there is work: the writer would queue each read behind ingest and behind
    /// the other reads.
    pub fn ensure(&self, store: &Store) -> Result<usize> {
        self.update(store, false)
    }

    /// [`Self::ensure`] without looking first: always runs the update transaction, which also moves
    /// the telemetry watermark past every stored event (start-up does this once, so the look before
    /// each read starts from the newest event even on an index written by an older version).
    pub fn catch_up(&self, store: &Store) -> Result<usize> {
        self.update(store, true)
    }

    /// [`Self::ensure`] when at most `limit` prompts wait ([`Self::backlog`]). With more, it indexes
    /// nothing and leaves them to [`Self::step`]; after a rules change it empties the index for
    /// them (one short transaction).
    pub fn ensure_within(&self, store: &Store, limit: usize) -> Result<Progress> {
        self.update_within(store, false, limit)
    }

    /// [`Self::catch_up`] when at most `limit` prompts wait, else as [`Self::ensure_within`].
    pub fn catch_up_within(&self, store: &Store, limit: usize) -> Result<Progress> {
        self.update_within(store, true, limit)
    }

    /// One step of a large update, in its own transaction: new telemetry, the oldest `max` unindexed
    /// prompts (at least one), and the prompts of marked turns up to the newest of them. A marked
    /// prompt above them is left to a later step, which indexes it with the events it has then:
    /// indexing it now would hide the unindexed prompts below it. After a rules change, the index
    /// is emptied first.
    pub fn step(&self, store: &Store, max: usize) -> Result<Progress> {
        self.restart(store)?;
        store.transaction(|store| self.advance(store, max.max(1)))
    }

    /// The prompts an update would index: every one after a rules change, else the unindexed ones.
    pub fn backlog(&self, store: &Store) -> Result<usize> {
        if self.is_stale(store)? {
            return Ok(store.prompt_ids()?.len());
        }
        Ok(store.index().unindexed()?.len())
    }

    fn update(&self, store: &Store, always: bool) -> Result<usize> {
        if self.is_stale(store)? {
            tracing::info!(version = %self.version, "rules changed: rebuilding the prompt index");
            return self.rebuild(store);
        }
        if !always && !Self::has_work(store)? {
            return Ok(0);
        }
        Ok(store.transaction(|store| self.advance(store, usize::MAX))?.indexed)
    }

    fn update_within(&self, store: &Store, always: bool, limit: usize) -> Result<Progress> {
        let left = self.backlog(store)?;
        if left <= limit {
            return Ok(Progress { indexed: self.update(store, always)?, left: 0 });
        }
        self.restart(store)?;
        Ok(Progress { indexed: 0, left })
    }

    /// After a rules change, an empty index stamped with this version, for the steps to fill.
    /// Returns whether it was emptied. Looked at again under the writer, so two callers that both
    /// saw the old version empty it once.
    fn restart(&self, store: &Store) -> Result<bool> {
        if !self.is_stale(store)? {
            return Ok(false);
        }
        store.transaction(|store| {
            if !self.is_stale(store)? {
                return Ok(false);
            }
            tracing::info!(version = %self.version, "rules changed: rebuilding the prompt index in steps");
            self.reset(store)?;
            Ok(true)
        })
    }

    /// Whether the index was computed with other rules than this indexer's (or never).
    fn is_stale(&self, store: &Store) -> Result<bool> {
        Ok(store.index().version()?.as_deref() != Some(self.version.as_str()))
    }

    /// Whether [`Self::ensure`] has anything to do once the rules match: new prompts, turns marked
    /// changed, or telemetry not read yet. Captures mark their turns in the transaction that stores
    /// them, so a read started after a capture committed sees its work.
    fn has_work(store: &Store) -> Result<bool> {
        let index = store.index();
        Ok(index.marked_count()? > 0
            || !index.unindexed()?.is_empty()
            || store.has_events_after(index.telemetry_after()?, METRIC_PREFIX, &[COMMAND_EVENT])?)
    }

    /// The update's work, inside a transaction the caller holds: new telemetry, the oldest `max`
    /// unindexed prompts, and the prompts of marked turns (only those up to the newest of them when
    /// some unindexed prompts are left, see [`Self::step`]).
    fn advance(&self, store: &Store, max: usize) -> Result<Progress> {
        Self::index_telemetry(store)?;
        let index = store.index();
        let unindexed = index.unindexed()?;
        let mut ids: Vec<i64> = unindexed.iter().take(max).copied().collect();
        let left = unindexed.len().saturating_sub(ids.len());
        let ceiling = if left > 0 { ids.last().copied() } else { None };
        let marked = store.prompts_of_turns(&index.take_marked()?)?;
        ids.extend(marked.into_iter().filter(|id| ceiling.is_none_or(|top| *id <= top)));
        Ok(Progress { indexed: self.reindex_in(store, ids)?, left })
    }
}
