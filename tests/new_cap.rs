mod common;

use chrono::{Duration, TimeZone, Utc};
use chrono_tz::Tz;
use common::{Harness, basic, cards, config, kanji, phrase, word};
use fsrs_mcp::{
    config::Config,
    store::Store,
    tools::{AddedItem, Direction::*},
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
