mod common;

use common::{Harness, TempDb, cards, word};
use fsrs_mcp::{
    store::{MIGRATIONS, Store},
    tools::{Direction::*, FindItemsParams},
};

#[tokio::test]
async fn items_and_cards_survive_reopening_the_database() {
    let db = TempDb::new("persistence");
    let added = Harness::with_store(Store::open(&db.0).unwrap())
        .add_items("japanese", vec![word("食べる", "たべる", &["to eat"])])
        .await
        .unwrap();

    let due = Harness::with_store(Store::open(&db.0).unwrap())
        .get_due(None, None)
        .await
        .unwrap();

    assert_eq!(cards(&due), [("食べる", Meaning)]);
    assert_eq!(due[0].item, added[0].item);
}

#[tokio::test]
async fn a_reviews_schedule_and_stats_survive_reopening_the_database() {
    let db = TempDb::new("persistence-review");
    let h = Harness::with_store(Store::open(&db.0).unwrap());
    let added = h
        .add_items("japanese", vec![word("ねこ", "", &["cat"])])
        .await
        .unwrap();
    let reviewed = h.review(added[0].cards[0].id, true).await.unwrap();
    drop(h);

    let h = Harness::with_store(Store::open(&db.0).unwrap());
    let found = h
        .find_items(FindItemsParams {
            query: None,
            deck: None,
            kind: None,
            tag: None,
            suspended: None,
            limit: None,
        })
        .await
        .unwrap();
    let card = &found[0].cards[0];
    assert_eq!(
        (card.stage, card.due.as_deref()),
        (reviewed.stage, Some(reviewed.due.as_str()))
    );
    let stats = h.get_stats(None, None, None).await.unwrap();
    assert_eq!((stats.total.reviews, stats.total.stages.beginner), (1, 1));
}

#[tokio::test]
async fn a_review_recorded_before_undo_existed_cant_be_undone_and_the_rest_still_works() {
    let db = TempDb::new("persistence-undo");
    // The first schema, with a Basic Item whose Card was passed the day before the Harness clock.
    let old = rusqlite::Connection::open(&db.0).unwrap();
    old.execute_batch(MIGRATIONS[0]).unwrap();
    old.execute_batch(
        r#"PRAGMA user_version = 1;
        INSERT INTO items (id, deck, kind, written_form, fields, tags, created_at)
        VALUES (1, 'trivia', 'basic', 'Capital of France?',
                '{"kind":"basic","prompt":"Capital of France?","answers":["Paris"]}', '[]', 1767182400);
        INSERT INTO cards (id, item_id, direction, created_at, due, stability, difficulty,
                           reps, state, last_review)
        VALUES (1, 1, 'basic', 1767182400, 1767183000, 3.1262, 5.3, 1, 1, 1767182400);
        INSERT INTO reviews (id, card_id, reviewed_at, pass, state_before, state_after,
                             elapsed_days, scheduled_days_before, scheduled_days_after)
        VALUES (1, 1, 1767182400, 1, 0, 1, 0, 0, 0);"#,
    )
    .unwrap();
    drop(old);
    let h = Harness::with_store(Store::open(&db.0).unwrap());

    let err = h.undo_review(1).await.unwrap_err();

    assert_eq!(
        err,
        "review 1 was recorded before undo existed and can't be undone"
    );
    let due = h.get_due(None, None).await.unwrap();
    assert_eq!(cards(&due), [("Capital of France?", Basic)]);
    assert_eq!(
        h.get_stats(None, None, None).await.unwrap().total.reviews,
        1
    );
    let r = h.review(1, true).await.unwrap();
    assert_eq!(h.undo_review(r.review_id).await.unwrap().review_id, Some(1));
}
