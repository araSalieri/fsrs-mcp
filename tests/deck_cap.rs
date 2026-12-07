mod common;

use chrono::Duration;
use common::{Harness, TempDb, card, prompts};
use fsrs_mcp::{
    store::Store,
    tools::{Card, DeckSummary, NewCard},
};

/// Adds cards "<deck> 1" to "<deck> n" and returns their ids.
async fn add(h: &Harness, deck: &str, n: usize) -> Vec<i64> {
    let cards = (1..=n)
        .map(|i| card(&format!("{deck} {i}"), &["x"]))
        .collect();
    h.add_cards(deck, cards).await.unwrap().created
}

#[tokio::test]
async fn a_decks_own_cap_overrides_the_default_for_that_deck_only() {
    let h = Harness::new();
    add(&h, "japanese", 25).await;
    add(&h, "english", 25).await;

    let r = h.set_deck_new_per_day(" japanese ", Some(2)).await.unwrap();
    assert_eq!(
        (r.deck.as_str(), r.new_per_day, r.own),
        ("japanese", 2, true)
    );

    let due = h.get_due(None, None, Some(100)).await.unwrap();
    let japanese = due.iter().filter(|c| c.deck == "japanese").count();
    let english = due.iter().filter(|c| c.deck == "english").count();
    assert_eq!((japanese, english), (2, 20));
    let due = h.get_due(Some("japanese"), None, None).await.unwrap();
    assert_eq!(prompts(&due), ["japanese 1", "japanese 2"]);
}

#[tokio::test]
async fn a_cap_of_0_pauses_new_cards_but_reviews_still_come_due() {
    let h = Harness::new();
    let ids = add(&h, "japanese", 3).await;
    h.review(ids[0], false).await.unwrap();
    h.set_deck_new_per_day("japanese", Some(0)).await.unwrap();

    h.advance(Duration::minutes(10));
    let due = h.get_due(None, None, None).await.unwrap();

    assert_eq!(prompts(&due), ["japanese 1"]);
    assert_eq!(h.list_decks().await.unwrap()[0].new_today, 0);
}

#[tokio::test]
async fn null_removes_the_decks_own_cap() {
    let h = Harness::new();
    add(&h, "japanese", 25).await;
    h.set_deck_new_per_day("japanese", Some(2)).await.unwrap();

    let r = h.set_deck_new_per_day("japanese", None).await.unwrap();

    assert_eq!((r.new_per_day, r.own), (20, false));
    assert_eq!(h.get_due(None, None, Some(100)).await.unwrap().len(), 20);
}

#[tokio::test]
async fn a_cap_set_before_the_deck_has_cards_applies_once_they_are_added() {
    let h = Harness::new();
    h.set_deck_new_per_day("japanese", Some(1)).await.unwrap();
    assert!(h.list_decks().await.unwrap().is_empty());

    add(&h, "japanese", 3).await;

    assert_eq!(
        prompts(&h.get_due(None, None, None).await.unwrap()),
        ["japanese 1"]
    );
}

#[tokio::test]
async fn the_tag_filter_follows_the_decks_cap() {
    let h = Harness::new();
    let tagged = |p: &str| NewCard {
        tags: vec!["n5".into()],
        ..card(p, &["x"])
    };
    h.add_cards("japanese", vec![tagged("a"), tagged("b"), tagged("c")])
        .await
        .unwrap();
    h.add_cards("english", vec![tagged("d"), tagged("e")])
        .await
        .unwrap();
    h.set_deck_new_per_day("japanese", Some(1)).await.unwrap();

    let due = h.get_due(None, Some("n5"), None).await.unwrap();

    assert_eq!(prompts(&due), ["a", "d", "e"]);
}

#[tokio::test]
async fn a_changed_cap_applies_to_the_rest_of_today() {
    let h = Harness::new();
    let ids = add(&h, "japanese", 10).await;
    h.set_deck_new_per_day("japanese", Some(3)).await.unwrap();
    for id in &ids[..3] {
        h.review(*id, true).await.unwrap();
    }
    assert_eq!(h.list_decks().await.unwrap()[0].new_today, 0);

    h.set_deck_new_per_day("japanese", Some(5)).await.unwrap();
    let new = |due: Vec<Card>| {
        prompts(&due)
            .into_iter()
            .filter(|p| !["japanese 1", "japanese 2", "japanese 3"].contains(p))
            .map(String::from)
            .collect::<Vec<_>>()
    };
    let due = h.get_due(None, None, None).await.unwrap();
    assert_eq!(new(due), ["japanese 4", "japanese 5"]);

    h.set_deck_new_per_day("japanese", Some(2)).await.unwrap();
    assert!(new(h.get_due(None, None, None).await.unwrap()).is_empty());
    assert_eq!(h.list_decks().await.unwrap()[0].new_today, 0);
}

#[tokio::test]
async fn an_empty_deck_name_or_an_out_of_range_cap_is_rejected() {
    let h = Harness::new();

    let e = h.set_deck_new_per_day("  ", Some(1)).await.unwrap_err();
    assert_eq!(e, "deck must not be empty");
    let e = h
        .set_deck_new_per_day("japanese", Some(-1))
        .await
        .unwrap_err();
    assert_eq!(e, "new_per_day must be between 0 and 4294967295, or null");
    let e = h
        .set_deck_new_per_day("japanese", Some(u32::MAX as i64 + 1))
        .await
        .unwrap_err();
    assert_eq!(e, "new_per_day must be between 0 and 4294967295, or null");
}

#[tokio::test]
async fn a_cap_survives_closing_and_reopening_the_database() {
    let db = TempDb::new("deck-cap");
    let path = &db.0;

    let h = Harness::with_store(Store::open(path).unwrap());
    add(&h, "japanese", 3).await;
    h.set_deck_new_per_day("japanese", Some(1)).await.unwrap();
    drop(h);
    let h = Harness::with_store(Store::open(path).unwrap());

    assert_eq!(
        prompts(&h.get_due(None, None, None).await.unwrap()),
        ["japanese 1"]
    );
}

#[tokio::test]
async fn list_decks_shows_the_cap_each_deck_uses() {
    let h = Harness::new();
    add(&h, "english", 3).await;
    add(&h, "japanese", 3).await;
    add(&h, "korean", 3).await;
    h.set_deck_new_per_day("japanese", Some(2)).await.unwrap();
    h.set_deck_new_per_day("korean", Some(0)).await.unwrap();
    h.set_deck_new_per_day("french", Some(5)).await.unwrap();

    let summary = |deck: &str, new_per_day, new_today| DeckSummary {
        deck: deck.into(),
        total: 3,
        new: 3,
        due: 0,
        new_per_day,
        new_today,
    };
    assert_eq!(
        h.list_decks().await.unwrap(),
        [
            summary("english", 20, 3),
            summary("japanese", 2, 2),
            summary("korean", 0, 0),
        ]
    );
}

#[tokio::test]
async fn a_decks_cap_stays_after_its_last_card_is_deleted() {
    let h = Harness::new();
    let ids = add(&h, "japanese", 2).await;
    h.set_deck_new_per_day("japanese", Some(1)).await.unwrap();
    for id in ids {
        h.delete_card(id).await.unwrap();
    }
    assert!(h.list_decks().await.unwrap().is_empty());

    add(&h, "japanese", 3).await;

    assert_eq!(
        prompts(&h.get_due(None, None, None).await.unwrap()),
        ["japanese 1"]
    );
}

#[tokio::test]
async fn a_cap_can_be_set_on_a_database_made_before_caps_existed() {
    let db = TempDb::new("deck-cap-upgrade");
    // The schema as of the first migration, before deck caps.
    let conn = rusqlite::Connection::open(&db.0).unwrap();
    conn.execute_batch(
        "
        CREATE TABLE cards (
            id INTEGER PRIMARY KEY,
            deck TEXT NOT NULL,
            prompt TEXT NOT NULL,
            answers TEXT NOT NULL,
            tags TEXT NOT NULL,
            created_at INTEGER NOT NULL,
            due INTEGER NOT NULL,
            stability REAL NOT NULL DEFAULT 0,
            difficulty REAL NOT NULL DEFAULT 0,
            elapsed_days INTEGER NOT NULL DEFAULT 0,
            scheduled_days INTEGER NOT NULL DEFAULT 0,
            reps INTEGER NOT NULL DEFAULT 0,
            lapses INTEGER NOT NULL DEFAULT 0,
            state INTEGER NOT NULL DEFAULT 0,
            last_review INTEGER NOT NULL,
            UNIQUE (deck, prompt)
        );
        CREATE TABLE review_log (
            id INTEGER PRIMARY KEY,
            card_id INTEGER NOT NULL REFERENCES cards(id) ON DELETE CASCADE,
            rating INTEGER NOT NULL,
            state INTEGER NOT NULL,
            elapsed_days INTEGER NOT NULL,
            scheduled_days INTEGER NOT NULL,
            reviewed_at INTEGER NOT NULL
        );
        CREATE INDEX review_log_card ON review_log(card_id);
        INSERT INTO cards (deck, prompt, answers, tags, created_at, due, last_review)
            VALUES ('japanese', 'old', '[\"x\"]', '[]', 0, 0, 0);
        PRAGMA user_version = 1;
        ",
    )
    .unwrap();
    drop(conn);

    let h = Harness::with_store(Store::open(&db.0).unwrap());
    add(&h, "japanese", 2).await;
    h.set_deck_new_per_day("japanese", Some(1)).await.unwrap();

    assert_eq!(
        prompts(&h.get_due(None, None, None).await.unwrap()),
        ["old"]
    );
}
