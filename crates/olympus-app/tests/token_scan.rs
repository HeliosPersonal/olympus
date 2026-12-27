//! The token scan of pushed content does not hold an async worker (T16, ARCH-42).

use std::{
    future::{Future, poll_fn},
    task::Poll,
};

use olympus_app::delivery::scan_for_tokens;
use olympus_domain::ids::AttemptId;

#[tokio::test(flavor = "current_thread")]
async fn token_scan_yields_the_worker() {
    let attempt = AttemptId(uuid::Uuid::now_v7());
    let mut content = vec![b'a'; 16 * 1024 * 1024];
    content.extend_from_slice(format!("v1.{attempt}.").as_bytes());

    let scan = scan_for_tokens(content, vec![attempt]);
    tokio::pin!(scan);
    let first = poll_fn(|context| Poll::Ready(scan.as_mut().poll(context))).await;

    assert!(first.is_pending(), "the scan ran on the async worker");
    assert!(scan.await.expect("the scan task"), "the token is found");
}
