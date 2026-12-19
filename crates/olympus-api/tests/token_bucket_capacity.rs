use olympus_api::auth::limits::TokenBucket;

#[test]
fn full_bucket_rejects_new_keys_and_preserves_existing_rate_state() {
    let bucket = TokenBucket::with_capacity(2);
    assert!(bucket.consume("first", 0.0, 1.0).is_ok());
    assert!(bucket.consume("second", 0.0, 2.0).is_ok());
    assert!(bucket.consume("third", 0.0, 1.0).is_err());
    assert!(bucket.consume("first", 0.0, 1.0).is_err());
    assert!(bucket.consume("second", 0.0, 2.0).is_ok());
    assert!(bucket.consume("second", 0.0, 2.0).is_err());
    assert!(bucket.consume("third", 0.0, 1.0).is_err());
}
