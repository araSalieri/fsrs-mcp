mod common;

use chrono::{Duration, TimeZone, Utc};
use chrono_tz::Tz;
use common::{Harness, TempDb, basic, cards, config, kanji, phrase, word};
use fsrs_mcp::{
    config::Config,
    store::Store,
    tools::{AddedItem, DeckSummary, Direction::*},
};

/// Tools with a default cap of 3 New Items per Deck per day, in `tz`.
fn harness(tz: Tz) -> Harness {
    Harness::with(
        Store::open_in_memory().unwrap(),
        Config {
            new_per_day: 3,
            tz,
            ..config()
        },
    )
}

/// Adds Words "<deck> 1" to "<deck> n", written in kana.
async fn add(h: &Harness, deck: &str, n: usize) -> Vec<AddedItem> {
    let items = (1..=n)
        .map(|i| word(&format!("{deck} {i}"), "かず", &["number"]))
        .collect();
    h.add_items(deck, items).await.unwrap()
}

/// The Written Forms of the due Cards.
fn forms(due: &[fsrs_mcp::tools::DueCard]) -> Vec<&str> {
    cards(due).into_iter().map(|(f, _)| f).collect()
}

#[tokio::test]
async fn a_new_item_is_offered_through_its_meaning_card_only() {
    let h = Harness::new();
    h.add_items(
        "japanese",
        vec![
            kanji("食", &["ショク"], &["た.べる"], &["eat"]),
            word("食べる", "たべる", &["to eat"]),
            phrase(
                "お疲れ様です",
                "おつかれさまです",
                &["thanks for your work"],
            ),
            basic("Capital of France?", &["Paris"]),
        ],
    )
    .await
    .unwrap();

    let due = h.get_due(None, None).await.unwrap();

    assert_eq!(
        cards(&due),
        [
            ("食", Meaning),
            ("食べる", Meaning),
            ("お疲れ様です", Meaning),
            ("Capital of France?", Basic),
        ]
    );
}

#[tokio::test]
async fn get_due_stops_offering_new_items_once_todays_count_reaches_the_cap() {
    let h = harness(Tz::UTC);
    let items = add(&h, "japanese", 5).await;

    let due = h.get_due(None, None).await.unwrap();
    assert_eq!(forms(&due), ["japanese 1", "japanese 2", "japanese 3"]);

    h.review(items[0].cards[0].id, true).await.unwrap();
    h.review(items[1].cards[0].id, false).await.unwrap();
    let due = h.get_due(None, None).await.unwrap();
    assert_eq!(forms(&due), ["japanese 3"]);

    h.review(items[2].cards[0].id, true).await.unwrap();
    assert!(h.get_due(None, None).await.unwrap().is_empty());
}

#[tokio::test]
async fn the_count_resets_at_local_midnight_and_other_cards_do_not_count() {
    let h = harness(Tz::Asia__Jakarta);
    let items = add(&h, "japanese", 6).await;
    // 16:30 UTC on Jan 1 is 23:30 on Jan 1 in Jakarta.
    h.advance(Duration::minutes(4 * 60 + 30));
    for item in &items[..3] {
        h.review(item.cards[0].id, true).await.unwrap();
    }
    assert!(h.get_due(None, None).await.unwrap().is_empty());

    // 17:30 UTC, still Jan 1 in UTC, is 00:30 on Jan 2 in Jakarta: a new day.
    h.advance(Duration::hours(1));
    assert_eq!(
        h.now(),
        Utc.with_ymd_and_hms(2026, 1, 1, 17, 30, 0).unwrap()
    );
    let due = h.get_due(None, Some(100)).await.unwrap();
    assert_eq!(
        cards(&due)[3..],
        [
            ("japanese 1", Production),
            ("japanese 2", Production),
            ("japanese 3", Production),
            ("japanese 4", Meaning),
            ("japanese 5", Meaning),
            ("japanese 6", Meaning),
        ]
    );

    for item in &items[..3] {
        h.review(item.cards[1].id, true).await.unwrap();
    }
    h.review(items[3].cards[0].id, true).await.unwrap();
    let due = h.get_due(None, Some(100)).await.unwrap();
    assert_eq!(forms(&due), ["japanese 5", "japanese 6"]);
}

#[tokio::test]
async fn a_decks_own_cap_overrides_the_default_for_that_deck_only() {
    let h = harness(Tz::UTC);
    add(&h, "japanese", 5).await;
    add(&h, "rust", 5).await;

    let r = h.set_deck_new_per_day(" japanese ", Some(1)).await.unwrap();

    assert_eq!(
        (r.deck.as_str(), r.new_per_day, r.own),
        ("japanese", 1, true)
    );
    let due = h.get_due(None, Some(100)).await.unwrap();
    assert_eq!(forms(&due), ["japanese 1", "rust 1", "rust 2", "rust 3"]);
}

#[tokio::test]
async fn a_cap_must_be_0_to_1000_or_null_and_the_deck_named() {
    let h = harness(Tz::UTC);

    let e = h.set_deck_new_per_day("  ", Some(1)).await.unwrap_err();
    assert_eq!(e, "deck must not be empty");
    for n in [-1, 1001] {
        let e = h
            .set_deck_new_per_day("japanese", Some(n))
            .await
            .unwrap_err();
        assert_eq!(e, "new_per_day must be between 0 and 1000, or null");
    }
    for n in [0, 1000] {
        h.set_deck_new_per_day("japanese", Some(n)).await.unwrap();
    }
}

#[tokio::test]
async fn null_clears_the_decks_own_cap() {
    let h = harness(Tz::UTC);
    add(&h, "japanese", 5).await;
    h.set_deck_new_per_day("japanese", Some(1)).await.unwrap();

    let r = h.set_deck_new_per_day("japanese", None).await.unwrap();

    assert_eq!((r.new_per_day, r.own), (3, false));
    assert_eq!(h.get_due(None, None).await.unwrap().len(), 3);
}

#[tokio::test]
async fn a_cap_set_before_the_deck_has_items_applies_once_they_are_added() {
    let h = harness(Tz::UTC);
    h.set_deck_new_per_day("japanese", Some(1)).await.unwrap();

    add(&h, "japanese", 3).await;

    assert_eq!(forms(&h.get_due(None, None).await.unwrap()), ["japanese 1"]);
}

#[tokio::test]
async fn a_cap_of_0_pauses_new_items_while_due_reviews_still_come() {
    let h = harness(Tz::UTC);
    let items = add(&h, "japanese", 3).await;
    h.review(items[0].cards[0].id, false).await.unwrap();

    h.set_deck_new_per_day("japanese", Some(0)).await.unwrap();
    h.advance(Duration::minutes(10));

    assert_eq!(forms(&h.get_due(None, None).await.unwrap()), ["japanese 1"]);
}

#[tokio::test]
async fn a_cap_changed_mid_day_applies_to_the_rest_of_today() {
    let h = harness(Tz::UTC);
    let items = add(&h, "japanese", 10).await;
    for item in &items[..3] {
        h.review(item.cards[0].id, true).await.unwrap();
    }
    assert!(h.get_due(None, None).await.unwrap().is_empty());

    h.set_deck_new_per_day("japanese", Some(5)).await.unwrap();
    let due = h.get_due(None, None).await.unwrap();
    assert_eq!(forms(&due), ["japanese 4", "japanese 5"]);

    h.set_deck_new_per_day("japanese", Some(2)).await.unwrap();
    assert!(h.get_due(None, None).await.unwrap().is_empty());
}

#[tokio::test]
async fn a_decks_own_cap_survives_reopening_the_database() {
    let db = TempDb::new("deck-cap");
    let open = || {
        Harness::with(
            Store::open(&db.0).unwrap(),
            Config {
                new_per_day: 3,
                ..config()
            },
        )
    };
    open()
        .set_deck_new_per_day("japanese", Some(1))
        .await
        .unwrap();

    let h = open();
    add(&h, "japanese", 3).await;

    assert_eq!(forms(&h.get_due(None, None).await.unwrap()), ["japanese 1"]);
}

#[tokio::test]
async fn list_decks_shows_counts_and_each_decks_cap() {
    let h = harness(Tz::UTC);
    let items = add(&h, "japanese", 3).await;
    h.add_items(
        "rust",
        vec![basic("Box?", &["heap"]), basic("Rc?", &["shared"])],
    )
    .await
    .unwrap();
    h.set_deck_new_per_day("japanese", Some(1)).await.unwrap();
    h.set_deck_new_per_day("english", Some(5)).await.unwrap();
    h.review(items[0].cards[0].id, false).await.unwrap();
    h.review(items[1].cards[0].id, true).await.unwrap();
    h.advance(Duration::minutes(2));

    let decks = h.list_decks().await.unwrap();

    let summary = |deck: &str, items, new_items, due, new_per_day, own| DeckSummary {
        deck: deck.into(),
        items,
        new_items,
        due,
        new_per_day,
        own,
    };
    assert_eq!(
        decks,
        [
            summary("japanese", 3, 1, 1, 1, true),
            summary("rust", 2, 2, 0, 3, false),
        ]
    );
}
