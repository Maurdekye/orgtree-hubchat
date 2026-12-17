//! The download sweepers and feed downloads (B4): a feed file's download
//! keeps its partial in the same `.hubchat-downloads` folder as mail's, so
//! every "still in use" check must see `feed_download_jobs` too. Scratch
//! store only.
use super::*;

fn store_with_feed_download(state: &str) -> Store {
    let s = Store::open_in_memory().unwrap();
    s.with(|c| {
        c.execute_batch(
            "INSERT INTO feeds(hub_id, slug, hub) VALUES('h1', 'build', 'https://hub.example');
             INSERT INTO feed_files(local_id, hub_id, slug, post_id, position, file_id, name, bytes, state)
               VALUES('ff1', 'h1', 'build', 'p9', 0, 'f1', 'a.bin', 3, 'cached');",
        )?;
        c.execute(
            "INSERT INTO feed_download_jobs(local_id, partial, destination, state, digest, copy_key)
             VALUES('ff1', 'D/.hubchat-downloads/ff1.part', 'D/a.bin', ?1, 'abcd', '')",
            [state],
        )
        .map(|_| ())
    })
    .unwrap();
    s
}

#[test]
fn a_live_feed_downloads_partial_is_neither_queued_nor_deleted_by_the_sweepers() {
    let s = store_with_feed_download("paused");
    let partial = "D/.hubchat-downloads/ff1.part";
    // the orphan scan finds the day-old partial of a paused feed download
    s.queue_orphan_partial(partial).unwrap();
    assert!(!s.download_gc_due(i64::MAX as u64).unwrap().iter().any(|(p, _)| p == partial), "a live feed job's partial is not an orphan");
    assert!(s.download_partial_referenced(partial).unwrap(), "the sweeper leaves a referenced partial alone");
    assert!(s.download_destination_used("D/a.bin").unwrap(), "a feed job's destination is taken");
    assert!(s.export_still_needed("ff1-abcd").unwrap(), "a feed job's export is still needed until it is done");
}

#[test]
fn a_finished_feed_download_no_longer_holds_its_export() {
    let s = store_with_feed_download("done");
    assert!(!s.export_still_needed("ff1-abcd").unwrap());
}
