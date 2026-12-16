use super::file_queue::Mode;
use super::*;
use crate::mobile_remote::{RemoteProgress, RemoteSource};
use std::io::{self, Write};
use std::sync::Weak;

#[cfg(test)]
mod tests;

/// A pairing binds a concrete in-memory scope, never a tool or most recent job.
enum Scope {
    Single(String),
    Queue(Vec<String>),
}

struct ControllerSource {
    controller: Weak<Controller>,
    owner: String,
    epoch: u64,
    scope: Scope,
    review_cache: Mutex<Option<(u64, Option<String>)>>,
}

enum Bound<'a> {
    Single(&'a StoredRun),
    Queue(&'a Queue, Option<&'a StoredRun>),
}

impl Controller {
    pub(crate) fn mobile_share(self: &Arc<Self>, job_id: &str) -> ApiResult<Arc<dyn RemoteSource>> {
        let state = self.state();
        let owner = self.owner(&state)?;
        if state.closing {
            return Err(busy());
        }
        let scope = match &state.file_queue {
            Some(queue) if queue.mobile_runs(None).any(|run| run.header.id == job_id) => {
                Scope::Queue(
                    queue
                        .mobile_runs(None)
                        .map(|run| run.header.id.clone())
                        .collect(),
                )
            }
            _ => Scope::Single(job_id.into()),
        };
        let source = ControllerSource {
            controller: Arc::downgrade(self),
            epoch: self.account_epoch.load(Ordering::Acquire),
            owner,
            scope,
            review_cache: Mutex::new(None),
        };
        if !source
            .bound(&state)
            .is_some_and(|bound| match bound.phase() {
                Some("review") => true,
                Some("preparing" | "running") => bound.active(&state).is_some(),
                _ => false,
            })
        {
            return Err(bad(
                "Chỉ chia sẻ lô đang chuẩn bị, xem trước hoặc đang chạy.",
            ));
        }
        Ok(Arc::new(source))
    }
}

impl ControllerSource {
    fn account_matches(&self, controller: &Controller, state: &State) -> bool {
        !state.closing
            && controller.account_epoch.load(Ordering::Acquire) == self.epoch
            && controller
                .owner(state)
                .is_ok_and(|owner| owner == self.owner)
    }

    fn bound<'a>(&self, state: &'a State) -> Option<Bound<'a>> {
        match &self.scope {
            Scope::Single(id) => state
                .live
                .values()
                .find(|run| run.header.id == *id && run.header.owner == self.owner)
                .filter(|_| {
                    state.file_queue.as_ref().is_none_or(|queue| {
                        !queue.mobile_runs(None).any(|run| run.header.id == *id)
                    })
                })
                .map(Bound::Single),
            Scope::Queue(ids) => {
                let queue = state.file_queue.as_ref()?;
                let runs = queue.mobile_runs(None);
                if !runs
                    .map(|run| (&run.header.id, run.header.owner.as_str()))
                    .eq(ids.iter().map(|id| (id, self.owner.as_str())))
                {
                    return None;
                }
                let live = state
                    .live
                    .get(&queue.tool())
                    .filter(|run| run.header.owner == self.owner);
                Some(Bound::Queue(queue, live))
            }
        }
    }

    fn review_revision(
        &self,
        bound: &Bound<'_>,
        controller: &Controller,
        state: &State,
    ) -> Option<String> {
        // Availability is not part of the review and can change without a local edit.
        if Controller::idle(state).is_err() || !(controller.license_allowed)() {
            return None;
        }
        // Read/update the cache while state is locked so a choice and its generation
        // are observed together. Stable polling avoids walking every row in the queue.
        let mut cache = self.review_cache.lock().ok()?;
        if let Some((generation, revision)) = cache.as_ref()
            && *generation == state.review_generation
        {
            return revision.clone();
        }
        let revision = bound.review_revision(state);
        *cache = Some((state.review_generation, revision.clone()));
        revision
    }
}

impl Bound<'_> {
    fn phase(&self) -> Option<&'static str> {
        Some(match self {
            Self::Single(run) => match run.header.phase {
                Phase::Preparing => "preparing",
                Phase::Review => "review",
                Phase::Running => "running",
                Phase::Paused => "paused",
                Phase::Finished => "finished",
                Phase::Failed => "failed",
                Phase::Discarded => return None,
            },
            Self::Queue(queue, _) => match queue.mobile_mode() {
                Mode::Preparing => "preparing",
                Mode::Review => "review",
                Mode::Running => "running",
                Mode::Stopped => "stopped",
                Mode::Finished => "finished",
            },
        })
    }

    fn active<'a>(&self, state: &'a State) -> Option<&'a Active> {
        let phase = match self.phase()? {
            "preparing" => Phase::Preparing,
            "running" => Phase::Running,
            _ => return None,
        };
        let active = state.active.as_ref()?;
        let current = match self {
            Self::Single(run) => *run,
            Self::Queue(queue, live) => live.filter(|run| {
                queue
                    .mobile_runs(None)
                    .any(|entry| run.header.id == entry.header.id)
            })?,
        };
        (current.header.id == active.id && current.header.phase == phase).then_some(active)
    }

    fn review_revision(&self, state: &State) -> Option<String> {
        match self {
            Self::Single(run)
                if run.header.phase == Phase::Review
                    && run.header.tool != Tool::Lookup
                    && !state
                        .file_queue
                        .as_ref()
                        .is_some_and(|q| q.tool() == run.header.tool)
                    && state
                        .drafts
                        .get(&run.header.tool)
                        .is_none_or(|draft| draft.id == run.header.id)
                    && Controller::verify_single_start(run, true).is_ok()
                    && run
                        .rows
                        .iter()
                        .filter(|row| row.state == Mark::Ready)
                        .all(|row| {
                            let selected = row.choice.as_deref().or_else(|| {
                                match row.record.candidates.as_slice() {
                                    [only] => Some(only.id.as_str()),
                                    _ => None,
                                }
                            });
                            selected
                                .and_then(|id| {
                                    domain::queue_write_keys(run.header.tool, &row.record, id)
                                })
                                .is_some()
                        }) =>
            {
                revision(std::iter::once(*run))
            }
            Self::Queue(queue, live)
                if queue.tool() != Tool::Lookup
                    && !state.drafts.contains_key(&queue.tool())
                    && queue.mobile_review_valid(*live) =>
            {
                revision(queue.mobile_runs(*live))
            }
            _ => None,
        }
    }
}

impl RemoteSource for ControllerSource {
    fn progress(&self) -> Option<RemoteProgress> {
        let controller = self.controller.upgrade()?;
        let state = controller.state();
        if !self.account_matches(&controller, &state) {
            return None;
        }
        let bound = self.bound(&state)?;
        let phase = bound.phase()?;
        let active = bound.active(&state);
        if active.is_none() && matches!(phase, "preparing" | "running") {
            return None;
        }
        let phase = if active.is_some_and(|active| active.cancel.load(Ordering::Acquire)) {
            "stopping"
        } else if matches!(&bound, Bound::Single(run)
            if matches!(run.header.phase, Phase::Paused | Phase::Failed)
                && state.stopped_single.get(&run.header.tool) == Some(&run.header.id))
        {
            "stopped"
        } else {
            phase
        };
        let mut view = RemoteProgress {
            phase: phase.into(),
            total: 0,
            processed: 0,
            failed: 0,
            file_index: None,
            file_count: None,
            execution: active.map(|active| active.execution.to_string()),
            can_request_start: false,
            revision: None,
        };
        match &bound {
            Bound::Single(run) => add_counts(&mut view, &run.header.count),
            Bound::Queue(queue, live) => {
                let current = active.map(|active| active.id.as_str()).or_else(|| {
                    live.filter(|_| phase == "review")
                        .map(|run| run.header.id.as_str())
                });
                let mut count = 0;
                for run in queue.mobile_runs(*live) {
                    count += 1;
                    if current == Some(run.header.id.as_str()) {
                        view.file_index = Some(count);
                    }
                    add_counts(&mut view, &run.header.count);
                }
                view.file_count = Some(count);
            }
        }
        if phase == "review" {
            view.revision = self.review_revision(&bound, &controller, &state);
            view.can_request_start = view.revision.is_some();
        }
        Some(view)
    }

    fn stop(&self, execution: &str) -> bool {
        let Some(controller) = self.controller.upgrade() else {
            return false;
        };
        let mut state = controller.state();
        if !self.account_matches(&controller, &state) {
            return false;
        }
        let matches = self
            .bound(&state)
            .and_then(|bound| bound.active(&state))
            .is_some_and(|active| {
                // Compare the canonical token, not a job/file id or a normalized variant.
                execution == active.execution.to_string() && !active.cancel.load(Ordering::Acquire)
            });
        if !matches {
            return false;
        }
        Controller::cancel_active(&mut state);
        drop(state);
        controller.publish();
        true
    }
}

fn add_counts(view: &mut RemoteProgress, count: &Counts) {
    view.total = view.total.saturating_add(count.total);
    view.processed = view
        .processed
        .saturating_add(count.total.saturating_sub(count.remaining));
    view.failed = view.failed.saturating_add(count.failed);
}

/// The fresh job UUID binds frozen write inputs. Hash it with the ordered row
/// states, refusal flags, and local choices that determine the current review.
/// Only the digest reaches the server, where it is internal to notifications.
fn revision<'a>(runs: impl Iterator<Item = &'a StoredRun>) -> Option<String> {
    struct HashWriter(Sha256);
    impl Write for HashWriter {
        fn write(&mut self, input: &[u8]) -> io::Result<usize> {
            self.0.update(input);
            Ok(input.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    let mut hash = HashWriter(Sha256::new());
    for run in runs {
        serde_json::to_writer(
            &mut hash,
            &(
                &run.header.id,
                run.header.tool,
                &run.header.source_hash,
                run.rows.len(),
            ),
        )
        .ok()?;
        for row in &run.rows {
            serde_json::to_writer(
                &mut hash,
                &(
                    &row.record.id,
                    row.state,
                    &row.choice,
                    row.record.requires_refusal_confirmation,
                ),
            )
            .ok()?;
        }
    }
    Some(format!("{:x}", hash.0.finalize()))
}
