mod common;

use common::{Harness, TempDb, cards, word};
use fsrs_mcp::{
    store::Store,
    tools::{
        Direction::*, FieldChanges, FindItemsParams, ReviewResult, Stage::*, UpdateItemParams,
    },
};

/// Adds 犬 and passes its meaning Card three times, so it is past learning and due now. Returns the Card's id and its last Review.
async fn reviewed_dog(h: &Harness) -> (i64, ReviewResult) {
    let added = h
        .add_items("japanese", vec![word("犬", "いぬ", &["dog"])])
        .await
        .unwrap();
    let id = added[0].cards[0].id;
    let mut last = h.review(id, true).await.unwrap();
    for _ in 0..2 {
        h.advance_to(&last);
        last = h.review(id, true).await.unwrap();
    }
    h.advance_to(&last);
    (id, last)
}

#[tokio::test]
async fn undoing_a_misgraded_fail_puts_the_card_back_as_it_was() {
    let db = TempDb::new("undo-fail");
    let h = Harness::with_store(Store::open(&db.0).unwrap());
    let (id, before) = reviewed_dog(&h).await;
    let row = card_row(&db, id);
    let fail = h.review(id, false).await.unwrap();
    let failed = card_row(&db, id);
    assert_eq!(failed.lapses, row.lapses + 1);
    assert_ne!(failed.interval_days, row.interval_days);

    let undone = h.undo_review(fail.review_id).await.unwrap();

    assert_eq!(
        (undone.card_id, undone.due.as_deref(), undone.stage),
        (id, Some(before.due.as_str()), before.stage)
    );
    assert_eq!(undone.item, before.item);
    assert_eq!(undone.review_id, Some(before.review_id));
    assert_eq!(card_row(&db, id), row);
}

/// Card `id`'s stored schedule, read straight from the database.
#[derive(Debug, PartialEq)]
struct CardRow {
    due: i64,
    interval_days: i64,
    state: i64,
    lapses: i64,
    reps: i64,
    stability: f64,
    difficulty: f64,
    last_review: i64,
}

fn card_row(db: &TempDb, id: i64) -> CardRow {
    rusqlite::Connection::open(&db.0)
        .unwrap()
        .query_row(
            "SELECT due, scheduled_days, state, lapses, reps, stability, difficulty, last_review
             FROM cards WHERE id = ?1",
            [id],
            |r| {
                Ok(CardRow {
                    due: r.get(0)?,
                    interval_days: r.get(1)?,
                    state: r.get(2)?,
                    lapses: r.get(3)?,
                    reps: r.get(4)?,
                    stability: r.get(5)?,
                    difficulty: r.get(6)?,
                    last_review: r.get(7)?,
                })
            },
        )
        .unwrap()
}

#[tokio::test]
async fn undoing_and_grading_again_gives_the_card_it_would_have_had() {
    let right = Harness::new();
    let (id, _) = reviewed_dog(&right).await;
    let pass = right.review(id, true).await.unwrap();
    let h = Harness::new();
    let (id, _) = reviewed_dog(&h).await;
    let fail = h.review(id, false).await.unwrap();

    h.undo_review(fail.review_id).await.unwrap();
    let again = h.review(id, true).await.unwrap();

    assert_eq!(
        (again.due, again.interval, again.stage),
        (pass.due, pass.interval, pass.stage)
    );
}

#[tokio::test]
async fn undoing_a_cards_only_review_makes_its_item_new_and_frees_the_cap_slot() {
    let h = Harness::new();
    h.set_deck_new_per_day("japanese", Some(1)).await.unwrap();
    let added = h
        .add_items(
            "japanese",
            vec![word("犬", "いぬ", &["dog"]), word("猫", "ねこ", &["cat"])],
        )
        .await
        .unwrap();
    let r = h.review(added[0].cards[0].id, true).await.unwrap();
    assert!(h.get_due(None, None).await.unwrap().is_empty(), "cap used");

    let undone = h.undo_review(r.review_id).await.unwrap();

    assert_eq!(
        (undone.due, undone.stage, undone.review_id),
        (None, New, None)
    );
    assert_eq!(
        cards(&h.get_due(None, None).await.unwrap()),
        [("犬", Meaning)]
    );
    assert_eq!(h.list_decks().await.unwrap()[0].new_items, 2);
}

#[tokio::test]
async fn undoing_a_review_lifts_the_sibling_hold_it_caused() {
    let h = Harness::new();
    let added = h
        .add_items("japanese", vec![word("食べる", "たべる", &["to eat"])])
        .await
        .unwrap();
    h.introduce(&added[0]).await;
    let r = h.review(added[0].cards[1].id, true).await.unwrap();
    assert!(h.get_due(None, None).await.unwrap().is_empty(), "held");

    h.undo_review(r.review_id).await.unwrap();

    assert_eq!(
        cards(&h.get_due(None, None).await.unwrap()),
        [
            ("食べる", Meaning),
            ("食べる", Reading),
            ("食べる", Production)
        ]
    );
}

#[tokio::test]
async fn an_undone_review_leaves_stats_and_struggling_cards() {
    let h = Harness::new();
    let (id, _) = reviewed_dog(&h).await;
    // Two Lapses, so a third makes it a Struggling Card.
    for _ in 0..2 {
        let r = h.review(id, false).await.unwrap();
        h.advance_to(&r);
        let r = h.review(id, true).await.unwrap();
        h.advance_to(&r);
    }
    let before = h.get_stats(None, None, None).await.unwrap();
    let fail = h.review(id, false).await.unwrap();
    let failed = h.get_stats(None, None, None).await.unwrap();
    assert_eq!(failed.struggling.len(), 1);

    h.undo_review(fail.review_id).await.unwrap();

    let after = h.get_stats(None, None, None).await.unwrap();
    assert_eq!(
        (after.total.reviews, after.total.retention),
        (before.total.reviews, before.total.retention)
    );
    assert_ne!(failed.total.retention, after.total.retention);
    assert!(after.struggling.is_empty());
}

#[tokio::test]
async fn only_a_cards_latest_review_can_be_undone_so_a_retry_fails() {
    let h = Harness::new();
    let (id, earlier) = reviewed_dog(&h).await;
    let latest = h.review(id, false).await.unwrap();
    let before = card_status(&h).await;

    let err = h.undo_review(earlier.review_id).await.unwrap_err();

    assert!(err.contains("not its card's latest review"), "{err}");
    assert_eq!(card_status(&h).await, before);
    h.undo_review(latest.review_id).await.unwrap();
    let undone = card_status(&h).await;
    let err = h.undo_review(latest.review_id).await.unwrap_err();
    assert_eq!(err, format!("unknown review id {}", latest.review_id));
    assert_eq!(card_status(&h).await, undone);
}

/// The first Card's SRS Stage and next due, from `find_items`.
async fn card_status(h: &Harness) -> (fsrs_mcp::tools::Stage, Option<String>) {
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
    (card.stage, card.due.clone())
}

#[tokio::test]
async fn the_returned_review_id_steps_back_one_more_review() {
    let h = Harness::new();
    let added = h
        .add_items("japanese", vec![word("犬", "いぬ", &["dog"])])
        .await
        .unwrap();
    let id = added[0].cards[0].id;
    // Both in the same second: the later id is the latest.
    let first = h.review(id, true).await.unwrap();
    let second = h.review(id, true).await.unwrap();
    assert!(h.undo_review(first.review_id).await.is_err());

    let undone = h.undo_review(second.review_id).await.unwrap();
    assert_eq!(
        (undone.review_id, undone.stage, undone.due),
        (Some(first.review_id), first.stage, Some(first.due))
    );
    let undone = h.undo_review(first.review_id).await.unwrap();
    assert_eq!((undone.review_id, undone.stage), (None, New));
}

#[tokio::test]
async fn an_unknown_review_id_fails() {
    let h = Harness::new();

    let err = h.undo_review(42).await.unwrap_err();

    assert_eq!(err, "unknown review id 42");
}

#[tokio::test]
async fn undoing_a_review_of_a_suspended_items_card_restores_it_and_keeps_the_item_suspended() {
    let h = Harness::new();
    let (id, before) = reviewed_dog(&h).await;
    let fail = h.review(id, false).await.unwrap();
    h.update_item(UpdateItemParams {
        item_id: before.item.id,
        fields: FieldChanges::default(),
        tags: None,
        suspended: Some(true),
    })
    .await
    .unwrap();

    let undone = h.undo_review(fail.review_id).await.unwrap();

    assert_eq!(
        (undone.due.as_deref(), undone.stage),
        (Some(before.due.as_str()), before.stage)
    );
    assert_eq!(card_status(&h).await, (before.stage, Some(before.due)));
    let found = h
        .find_items(FindItemsParams {
            query: None,
            deck: None,
            kind: None,
            tag: None,
            suspended: Some(true),
            limit: None,
        })
        .await
        .unwrap();
    assert_eq!(found[0].item.id, before.item.id);
}
