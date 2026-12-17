//! The staging sweeper and feed posts (B4): a queued feed post's files keep
//! their private copies under the chat's staging folder, so the sweeper's
//! checks must see `feed_files` of posts in `feed_outbox`. Scratch store only.
use super::*;

fn store_with_queued_feed_post(state: &str) -> Store {
    let s = Store::open_in_memory().unwrap();
    s.with(|c| {
        c.execute_batch(
            "INSERT INTO feeds(hub_id, slug, hub) VALUES('h1', 'build', 'https://hub.example');
             INSERT INTO feed_files(local_id, hub_id, slug, post_id, position, name, bytes, state, source, staged_path)
               VALUES('ff1', 'h1', 'build', 'c1', 0, 'a.txt', 3, 'queued', 'picked/a.txt', 'S/staging/c1/a.txt');",
        )?;
        c.execute(
            "INSERT INTO feed_outbox(id, hub_id, slug, body, op, state, created_at)
             VALUES('c1', 'h1', 'build', 'x', 'k1', ?1, '2026-12-17T12:00:00Z')",
            [state],
        )
        .map(|_| ())
    })
    .unwrap();
    s
}

#[test]
fn a_queued_feed_posts_private_copy_is_kept_and_counts_as_file_work() {
    let s = store_with_queued_feed_post("queued");
    let staged = "S/staging/c1/a.txt";
    assert!(s.staging_in_use(staged).unwrap(), "the sweeper leaves a queued feed post's copy alone");
    assert!(s.staging_directory_referenced("S/staging/c1/").unwrap(), "and its folder");
    assert!(s.pending_file_work().unwrap(), "a feed post with a file is file work (Android's service)");
    // the copy is gone from disk: the row forgets it
    s.staging_removed(staged).unwrap();
    let left: Option<String> = s.with(|c| c.query_row("SELECT staged_path FROM feed_files WHERE local_id='ff1'", [], |r| r.get(0))).unwrap();
    assert_eq!(left, None);
}

#[test]
fn a_failed_feed_posts_copy_is_kept_for_its_retry() {
    let s = store_with_queued_feed_post("failed");
    assert!(s.staging_in_use("S/staging/c1/a.txt").unwrap());
    assert!(!s.pending_file_work().unwrap(), "a failed post is not running work");
}
