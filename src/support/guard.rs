//! The PHP `RevisionGuard`: while an action writes many rows, the per-row revision bumps of
//! direct edits are suppressed, so the action bumps exactly once. Task-local, so concurrent
//! requests never see each other's guard; re-entrant.

use std::future::Future;

tokio::task_local! {
    static SUPPRESSED: ();
}

/// Runs `work` with the per-row revision bumps suppressed.
pub(crate) async fn suppress<F: Future>(work: F) -> F::Output {
    if suppressed() {
        return work.await;
    }
    SUPPRESSED.scope((), work).await
}

/// Whether the current task runs inside [`suppress`].
pub(crate) fn suppressed() -> bool {
    SUPPRESSED.try_with(|()| ()).is_ok()
}
