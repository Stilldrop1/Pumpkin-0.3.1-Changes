//! Failures that the server survives.
use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind};

thread_local! {
    static SURVIVED: Cell<bool> = const { Cell::new(false) };
}

/// Whether the server goes on after a failure on this thread, so that it is no crash.
#[must_use]
pub fn is_survived() -> bool {
    SURVIVED.get()
}

/// Runs this, and says whether it got to its end.
pub(super) fn survives(run: impl FnOnce()) -> bool {
    let before = SURVIVED.replace(true);
    let result = catch_unwind(AssertUnwindSafe(run));
    SURVIVED.set(before);
    result.is_ok()
}

#[cfg(test)]
mod tests {
    use super::{is_survived, survives};

    #[test]
    fn a_failure_is_survived() {
        assert!(survives(|| assert!(is_survived())));
        assert!(!survives(|| assert!(!is_survived())));
        assert!(!is_survived());
    }
}
