mod common;

use common::{Harness, TempDb, word};
use fsrs_mcp::{
    store::{MIGRATIONS, Store},
    tools::Stage,
};

/// A Harness over a new database file, with 食べる added. Returns its meaning Card's id.
async fn eat(db: &TempDb) -> (Harness, i64) {
    let h = Harness::with_store(Store::open(&db.0).unwrap());
    let added = h
        .add_items("japanese", vec![word("食べる", "たべる", &["to eat"])])
        .await
        .unwrap();
    (h, added[0].cards[0].id)
}

/// Review `id`'s stored Response, read straight from the database.
fn response(db: &TempDb, id: i64) -> Option<String> {
    rusqlite::Connection::open(&db.0)
        .unwrap()
        .query_row("SELECT response FROM reviews WHERE id = ?1", [id], |r| {
            r.get(0)
        })
        .unwrap()
}

#[tokio::test]
async fn a_response_is_kept_trimmed_with_its_review() {
    let db = TempDb::new("responses-trim");
    let (h, id) = eat(&db).await;

    let r = h
        .review_responding(id, false, "  to drink \n")
        .await
        .unwrap();

    assert_eq!(response(&db, r.review_id).as_deref(), Some("to drink"));
}

#[tokio::test]
async fn an_empty_or_blank_response_is_kept_as_none() {
    let db = TempDb::new("responses-blank");
    let (h, id) = eat(&db).await;

    for typed in ["", " \n\t "] {
        let r = h.review_responding(id, false, typed).await.unwrap();
        assert_eq!(response(&db, r.review_id), None, "{typed:?}");
    }
    let r = h.review(id, false).await.unwrap();
    assert_eq!(response(&db, r.review_id), None);
}

#[tokio::test]
async fn a_response_over_2000_characters_is_refused_and_the_card_left_unreviewed() {
    let db = TempDb::new("responses-long");
    let (h, id) = eat(&db).await;
    // Multibyte, so a byte count would refuse it too early.
    let typed = format!(" {} ", "あ".repeat(2001));

    let err = h.review_responding(id, false, &typed).await.unwrap_err();

    assert_eq!(err, "response is 2001 characters, at most 2000 allowed");
    assert_eq!(
        h.get_stats(None, None, None).await.unwrap().total.reviews,
        0
    );
    let due = h.get_due(None, None).await.unwrap();
    assert_eq!((due[0].id, due[0].stage), (id, Stage::New));
}

#[tokio::test]
async fn a_response_of_exactly_2000_characters_is_kept() {
    let db = TempDb::new("responses-2000");
    let (h, id) = eat(&db).await;
    let typed = "あ".repeat(2000);

    let r = h
        .review_responding(id, false, &format!("{typed}\n"))
        .await
        .unwrap();

    assert_eq!(response(&db, r.review_id), Some(typed));
}

/// Every stored Response, oldest Review first.
fn responses(db: &TempDb) -> Vec<Option<String>> {
    rusqlite::Connection::open(&db.0)
        .unwrap()
        .prepare("SELECT response FROM reviews ORDER BY id")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

#[tokio::test]
async fn undoing_a_review_removes_its_response_and_the_next_review_keeps_its_own() {
    let db = TempDb::new("responses-undo");
    let (h, id) = eat(&db).await;
    let fail = h.review_responding(id, false, "to drink").await.unwrap();

    h.undo_review(fail.review_id).await.unwrap();
    assert!(responses(&db).is_empty());
    h.review_responding(id, true, "eat").await.unwrap();

    assert_eq!(responses(&db), [Some("eat".to_string())]);
}

#[tokio::test]
async fn reviews_from_before_responses_are_kept_with_no_response() {
    let db = TempDb::new("responses-migration");
    // The schema before Responses, with a Basic Item whose Card was passed the day before the Harness clock.
    let old = rusqlite::Connection::open(&db.0).unwrap();
    for sql in &MIGRATIONS[..4] {
        old.execute_batch(sql).unwrap();
    }
    old.execute_batch(
        r#"PRAGMA user_version = 4;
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

    assert_eq!(
        h.get_stats(None, None, None).await.unwrap().total.reviews,
        1
    );
    assert_eq!(responses(&db), [None]);
    let r = h.review_responding(1, true, "Paris").await.unwrap();
    assert_eq!(response(&db, r.review_id).as_deref(), Some("Paris"));
}
