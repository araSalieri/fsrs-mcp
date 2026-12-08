mod common;

use chrono::{DateTime, Duration, TimeZone, Utc};
use chrono_tz::Tz;
use common::{Harness, card, config, strings};
use fsrs_mcp::{
    config::Config,
    store::Store,
    tools::{ReviewResult, Stage, Stats, StatsResult, UpdateCardParams},
};
use serde_json::json;

/// Adds cards "<deck> 1" to "<deck> n" and returns their ids.
async fn add(h: &Harness, deck: &str, n: usize) -> Vec<i64> {
    let cards = (1..=n)
        .map(|i| card(&format!("{deck} {i}"), &["x"]))
        .collect();
    h.add_cards(deck, cards).await.unwrap().created
}

#[tokio::test]
async fn reviews_count_every_review_in_the_window_and_older_ones_drop_out() {
    let h = Harness::new();
    let ids = add(&h, "kanji", 1).await;
    // Both are Reviews of a Learning Card, and still count.
    h.review(ids[0], false).await.unwrap();
    h.review(ids[0], false).await.unwrap();

    let s = h.get_stats(None, None, None).await.unwrap();
    assert_eq!(
        (s.decks[0].deck.as_str(), s.decks[0].stats.reviews),
        ("kanji", 2)
    );
    assert_eq!(s.total.reviews, 2);

    // Jan 30: the default 30 days start at midnight on Jan 1.
    h.advance(Duration::days(29));
    assert_eq!(
        h.get_stats(None, None, None).await.unwrap().total.reviews,
        2
    );
    h.advance(Duration::days(1));
    assert_eq!(
        h.get_stats(None, None, None).await.unwrap().total.reviews,
        0
    );
}

#[tokio::test]
async fn days_1_covers_only_today_since_local_midnight() {
    let h = Harness::with(
        Store::open_in_memory().unwrap(),
        Config {
            tz: Tz::Asia__Jakarta,
            ..config()
        },
    );
    let ids = add(&h, "kanji", 1).await;
    // 16:30 UTC on Jan 1 is 23:30 on Jan 1 in Jakarta.
    h.advance(Duration::minutes(4 * 60 + 30));
    assert_eq!(
        h.now(),
        Utc.with_ymd_and_hms(2026, 1, 1, 16, 30, 0).unwrap()
    );
    h.review(ids[0], false).await.unwrap();
    // 17:30 UTC, still Jan 1 in UTC, is 00:30 on Jan 2 in Jakarta.
    h.advance(Duration::hours(1));
    h.review(ids[0], false).await.unwrap();

    let reviews = async |days| {
        h.get_stats(Some(days), None, None)
            .await
            .unwrap()
            .total
            .reviews
    };
    assert_eq!(reviews(1).await, 1);
    assert_eq!(reviews(2).await, 2);
    assert_eq!(reviews(i64::MAX).await, 2, "no upper limit");

    let err = h.get_stats(Some(0), None, None).await.unwrap_err();
    assert!(err.contains("days must be at least 1"), "{err}");
}

/// Passes a New Card twice, which takes it past learning with two Reviews of a Learning Card.
async fn graduate(h: &Harness, id: i64) {
    h.review(id, true).await.unwrap();
    h.advance(Duration::minutes(10));
    let r = h.review(id, true).await.unwrap();
    assert!(
        r.interval.ends_with("days"),
        "still learning: {}",
        r.interval
    );
}

#[tokio::test]
async fn retention_counts_only_reviews_of_cards_past_learning() {
    let h = Harness::new();
    let a = add(&h, "a", 1).await[0];
    let b = add(&h, "b", 1).await[0];
    let c = add(&h, "c", 1).await[0];
    graduate(&h, a).await;
    graduate(&h, b).await;
    h.review(c, false).await.unwrap();

    let s = h.get_stats(None, None, None).await.unwrap();
    assert_eq!(s.total.reviews, 5);
    assert_eq!(s.total.retention, None, "only Learning Cards so far");

    h.review(a, true).await.unwrap();
    h.review(a, false).await.unwrap(); // a Lapse
    h.review(a, true).await.unwrap(); // relearning, so left out
    h.review(b, true).await.unwrap();

    let s = h.get_stats(None, None, None).await.unwrap();
    assert_eq!(
        rows(&s),
        [("a", 5, Some(0.5)), ("b", 3, Some(1.0)), ("c", 1, None)]
    );
    // 2 passed of 3, not the average of 0.5 and 1.0.
    assert_eq!((s.total.reviews, s.total.retention), (9, Some(2.0 / 3.0)));
}

/// Each row as (deck, reviews, retention).
fn rows(s: &StatsResult) -> Vec<(&str, i64, Option<f64>)> {
    s.decks
        .iter()
        .map(|d| (d.deck.as_str(), d.stats.reviews, d.stats.retention))
        .collect()
}

/// The total's Beginner count and cards due today.
fn beginners_and_due_today(s: &StatsResult) -> (i64, i64) {
    (s.total.stages[&Stage::Beginner], s.total.forecast[0])
}

#[tokio::test]
async fn the_deck_filter_returns_only_that_deck() {
    let h = Harness::new();
    let a = add(&h, "a", 1).await[0];
    let b = add(&h, "b", 1).await[0];
    h.review(a, false).await.unwrap();
    h.review(b, false).await.unwrap();

    let s = h.get_stats(None, Some(" b "), None).await.unwrap();

    assert_eq!(rows(&s), [("b", 1, None)]);
    assert_eq!(s.total.reviews, 1);
    assert_eq!(beginners_and_due_today(&s), (1, 1));
}

#[tokio::test]
async fn the_tag_filter_counts_only_cards_with_that_tag_as_they_are_now() {
    let h = Harness::new();
    let ids = add(&h, "kanji", 3).await;
    for id in &ids {
        h.review(*id, false).await.unwrap();
    }
    h.review(ids[0], false).await.unwrap();
    let tag = |id, tags: &[&str]| UpdateCardParams {
        card_id: id,
        prompt: None,
        answers: None,
        tags: Some(strings(tags)),
    };
    h.update_card(tag(ids[0], &["n4"])).await.unwrap();
    h.update_card(tag(ids[1], &["n4"])).await.unwrap();
    let s = h.get_stats(None, None, Some("n4")).await.unwrap();
    assert_eq!(rows(&s), [("kanji", 3, None)]);
    assert_eq!(beginners_and_due_today(&s), (2, 2));

    h.update_card(tag(ids[0], &["n5"])).await.unwrap();
    let s = h.get_stats(None, None, Some("n4")).await.unwrap();
    assert_eq!(rows(&s), [("kanji", 1, None)]);
    assert_eq!(beginners_and_due_today(&s), (1, 1));
    assert!(
        h.get_stats(None, None, Some("n3"))
            .await
            .unwrap()
            .decks
            .is_empty()
    );
}

#[tokio::test]
async fn a_deck_with_a_cap_but_no_cards_is_absent_and_a_quiet_deck_shows_0() {
    let h = Harness::new();
    h.set_deck_new_per_day("empty", Some(5)).await.unwrap();
    add(&h, "quiet", 1).await;

    let s = h.get_stats(None, None, None).await.unwrap();

    assert_eq!(rows(&s), [("quiet", 0, None)]);
    assert_eq!((s.total.reviews, s.total.retention), (0, None));
}

#[test]
fn get_stats_is_read_only_and_says_when_to_call_it() {
    let tool = fsrs_mcp::tools::Tools::get_stats_tool_attr();
    assert_eq!(tool.annotations.unwrap().read_only_hint, Some(true));
    let d = tool.description.unwrap();
    for phrase in ["progress", "desired retention"] {
        assert!(d.contains(phrase), "lacks {phrase:?}");
    }
}

/// When review result `r` says the card is next due.
fn due(r: &ReviewResult) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(&r.due).unwrap().into()
}

/// Passes card `id` `n` times, each time once it is due.
async fn pass(h: &Harness, id: i64, n: usize) {
    for _ in 0..n {
        let r = h.review(id, true).await.unwrap();
        h.advance(due(&r) - h.now());
    }
}

#[tokio::test]
async fn stages_count_cards_by_srs_stage_with_all_six_present() {
    let h = Harness::new();
    let ids = add(&h, "kanji", 4).await;
    pass(&h, ids[3], 3).await; // Beginner, Adept, then Seasoned
    pass(&h, ids[2], 2).await; // Beginner, then Adept
    h.review(ids[1], false).await.unwrap();
    add(&h, "rust", 1).await;

    let s = h.get_stats(None, None, None).await.unwrap();

    let stages = |s: &Stats| serde_json::to_value(s).unwrap()["stages"].clone();
    assert_eq!(
        stages(&s.decks[0].stats),
        json!({"new": 1, "beginner": 1, "adept": 1, "seasoned": 1, "expert": 0, "master": 0})
    );
    assert_eq!(
        stages(&s.total),
        json!({"new": 2, "beginner": 1, "adept": 1, "seasoned": 1, "expert": 0, "master": 0})
    );
}

#[tokio::test]
async fn forecast_counts_due_cards_per_local_day_with_overdue_today_and_new_left_out() {
    let h = Harness::with(
        Store::open_in_memory().unwrap(),
        Config {
            tz: Tz::Asia__Jakarta,
            ..config()
        },
    );
    let ids = add(&h, "kanji", 3).await; // ids[2] stays New
    // 16:20 UTC on Jan 1 is 23:20 on Jan 1 in Jakarta.
    h.advance(Duration::minutes(4 * 60 + 20));
    graduate(&h, ids[0]).await; // due in 4 days, at 23:30 on Jan 5 in Jakarta
    h.review(ids[1], false).await.unwrap(); // due in minutes
    let forecast = async || h.get_stats(None, None, None).await.unwrap().total.forecast;
    assert_eq!(forecast().await, [1, 0, 0, 0, 1, 0, 0]);

    // 17:30 UTC, still Jan 1 in UTC, is 00:30 on Jan 2 in Jakarta, and ids[1] is overdue.
    h.advance(Duration::hours(1));
    assert_eq!(
        h.now(),
        Utc.with_ymd_and_hms(2026, 1, 1, 17, 30, 0).unwrap()
    );
    assert_eq!(forecast().await, [1, 0, 0, 1, 0, 0, 0]);
}

/// Takes a New Card past learning, then fails it from Review `n` times, each a Lapse.
async fn lapse(h: &Harness, id: i64, n: usize) {
    graduate(h, id).await;
    for _ in 0..n {
        h.review(id, false).await.unwrap();
        // A fail while relearning is not a Lapse, so pass it back to Review first.
        h.review(id, true).await.unwrap();
    }
}

/// Each Struggling Card as (deck, prompt, lapses).
fn struggling(s: &StatsResult) -> Vec<(&str, &str, i64)> {
    s.struggling
        .iter()
        .map(|c| (c.deck.as_str(), c.prompt.as_str(), c.lapses))
        .collect()
}

#[tokio::test]
async fn a_card_with_3_lapses_is_struggling_and_one_with_2_is_not() {
    let h = Harness::new();
    let ids = add(&h, "kanji", 2).await;
    lapse(&h, ids[0], 3).await;
    lapse(&h, ids[1], 2).await;

    let s = h.get_stats(None, None, None).await.unwrap();

    assert_eq!(struggling(&s), [("kanji", "kanji 1", 3)]);
    assert_eq!(s.struggling[0].id, ids[0]);
}

#[tokio::test]
async fn struggling_cards_are_sorted_by_lapses_then_id_and_capped_at_10() {
    let h = Harness::new();
    let ids = add(&h, "kanji", 11).await;
    for (i, id) in ids.iter().enumerate() {
        lapse(&h, *id, if i == 1 { 4 } else { 3 }).await;
    }

    let s = h.get_stats(None, None, None).await.unwrap();

    let got: Vec<_> = s.struggling.iter().map(|c| (c.id, c.lapses)).collect();
    let mut want = vec![(ids[1], 4), (ids[0], 3)];
    want.extend(ids[2..10].iter().map(|id| (*id, 3)));
    assert_eq!(got, want, "kanji 11 is dropped");
}

#[tokio::test]
async fn the_deck_and_tag_filters_narrow_struggling_cards() {
    let h = Harness::new();
    let a = add(&h, "a", 2).await;
    let b = add(&h, "b", 1).await[0];
    for id in [a[0], a[1], b] {
        lapse(&h, id, 3).await;
    }
    h.update_card(UpdateCardParams {
        card_id: a[1],
        prompt: None,
        answers: None,
        tags: Some(strings(&["n4"])),
    })
    .await
    .unwrap();

    let prompts = async |deck, tag| {
        let s = h.get_stats(None, deck, tag).await.unwrap();
        struggling(&s)
            .into_iter()
            .map(|c| c.1.to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(prompts(None, None).await, ["a 1", "a 2", "b 1"]);
    assert_eq!(prompts(Some("b"), None).await, ["b 1"]);
    assert_eq!(prompts(None, Some("n4")).await, ["a 2"]);
}
