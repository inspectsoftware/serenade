use std::panic::AssertUnwindSafe;

use futures_util::FutureExt;

/// Does work that lasts as long as the app does, and begins it once more after a crash.
pub async fn steadily<W: Future<Output = ()>>(what: &'static str, begin: impl Fn() -> W) {
    if AssertUnwindSafe(begin()).catch_unwind().await.is_err() {
        tracing::error!(what, "work in the background crashed and begins again");
        begin().await;
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

    use super::*;

    async fn begun_with(crashes: u32) -> (u32, bool) {
        let begun = AtomicU32::new(0);
        let work = steadily("test", || async {
            assert!(begun.fetch_add(1, Relaxed) >= crashes, "as planned");
        });
        let has_survived = AssertUnwindSafe(work).catch_unwind().await.is_ok();
        (begun.load(Relaxed), has_survived)
    }

    #[tokio::test]
    async fn crashed_work_begins_once_more() {
        assert_eq!(begun_with(0).await, (1, true));
        assert_eq!(begun_with(1).await, (2, true));
        assert_eq!(begun_with(2).await, (2, false));
    }
}
