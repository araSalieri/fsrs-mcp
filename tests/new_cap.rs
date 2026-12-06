mod common;

use chrono::{Duration, NaiveDate, TimeZone, Utc};
use chrono_tz::Tz;
use common::{Harness, card, config};
use fsrs_mcp::{config::Config, store::Store, tools::Card};
use rmcp::Json;

fn prompts(cards: &[Card]) -> Vec<&str> {
    cards.iter().map(|c| c.prompt.as_str()).collect()
}

/// Tools with a cap of 3 new cards per deck per day, in `tz`.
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

/// Adds cards "<deck> 1" to "<deck> n" and returns their ids.
async fn add(h: &Harness, deck: &str, n: usize) -> Vec<i64> {
    let cards = (1..=n)
        .map(|i| card(&format!("{deck} {i}"), &["x"]))
        .collect();
    h.add_cards(deck, cards).await.unwrap().created
}

#[tokio::test]
async fn get_due_stops_introducing_new_cards_at_the_daily_cap() {
    let h = harness(Tz::UTC);
    let ids = add(&h, "kanji", 5).await;

    let due = h.get_due(None, None, None).await.unwrap();
    assert_eq!(prompts(&due), ["kanji 1", "kanji 2", "kanji 3"]);

    h.review(ids[0], true).await.unwrap();
    h.review(ids[1], false).await.unwrap();
    let due = h.get_due(None, None, None).await.unwrap();
    assert_eq!(prompts(&due), ["kanji 3"]);

    h.review(ids[2], true).await.unwrap();
    assert!(h.get_due(None, None, None).await.unwrap().is_empty());
}

#[tokio::test]
async fn each_deck_has_its_own_cap() {
    let h = harness(Tz::UTC);
    let kanji = add(&h, "kanji", 4).await;
    add(&h, "rust", 4).await;
    for id in &kanji[..3] {
        h.review(*id, true).await.unwrap();
    }

    let due = h.get_due(None, None, None).await.unwrap();

    assert_eq!(prompts(&due), ["rust 1", "rust 2", "rust 3"]);
}

#[tokio::test]
async fn the_cap_resets_at_local_midnight_not_utc_midnight() {
    let h = harness(Tz::Asia__Jakarta);
    let ids = add(&h, "kanji", 8).await;
    // 16:30 UTC on Jan 1 is 23:30 on Jan 1 in Jakarta.
    h.advance(Duration::minutes(4 * 60 + 30));
    assert_eq!(
        h.now(),
        Utc.with_ymd_and_hms(2026, 1, 1, 16, 30, 0).unwrap()
    );
    for id in &ids[..3] {
        h.review(*id, true).await.unwrap();
    }
    assert!(h.get_due(None, None, None).await.unwrap().is_empty());

    // 17:30 UTC, still Jan 1 in UTC, is 00:30 on Jan 2 in Jakarta: a new day.
    h.advance(Duration::hours(1));
    let due = h.get_due(None, None, None).await.unwrap();
    assert!(prompts(&due).ends_with(&["kanji 4", "kanji 5", "kanji 6"]));

    for id in &ids[3..6] {
        h.review(*id, true).await.unwrap();
    }
    // 00:30 UTC on Jan 2 is 07:30 on Jan 2 in Jakarta: same local day, still capped.
    h.advance(Duration::hours(7));
    let due = h.get_due(None, None, None).await.unwrap();
    assert!(!prompts(&due).contains(&"kanji 7"));
}

#[tokio::test]
async fn list_decks_shows_new_cards_still_available_today() {
    let h = harness(Tz::UTC);
    let kanji = add(&h, "kanji", 6).await;
    add(&h, "rust", 2).await;
    let go = add(&h, "go", 5).await;
    for id in kanji[..2].iter().chain(&go[..4]) {
        h.review(*id, true).await.unwrap();
    }

    let Json(r) = h.tools.list_decks().await.unwrap();

    let available: Vec<_> = r
        .decks
        .iter()
        .map(|d| (d.deck.as_str(), d.new_today))
        .collect();
    // go: four reviewed directly with `review`, past the cap of 3, so none left, not -1.
    assert_eq!(available, [("go", 0), ("kanji", 1), ("rust", 2)]);
}

#[tokio::test]
async fn a_day_whose_midnight_is_skipped_by_dst_starts_at_the_first_hour_that_exists() {
    let tz = Tz::America__Santiago;
    let gap_day = NaiveDate::from_ymd_opt(2026, 9, 6).unwrap();
    let midnight = gap_day.and_hms_opt(0, 0, 0).unwrap();
    assert!(midnight.and_local_timezone(tz).earliest().is_none());
    let h = harness(tz);
    let ids = add(&h, "kanji", 6).await;
    let at = |hour| Utc.with_ymd_and_hms(2026, 9, 6, hour, 30, 0).unwrap();

    // 03:30 UTC is 23:30 on Sep 5 in Santiago (UTC-4): yesterday.
    h.advance(at(3) - h.now());
    h.review(ids[0], true).await.unwrap();
    // 04:30 UTC is 01:30 on Sep 6 (UTC-3): today.
    h.advance(Duration::hours(1));
    h.review(ids[1], true).await.unwrap();
    h.review(ids[2], true).await.unwrap();
    h.advance(at(16) - h.now());

    let Json(r) = h.tools.list_decks().await.unwrap();
    assert_eq!(r.decks[0].new_today, 1);
}
