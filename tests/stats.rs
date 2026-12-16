mod common;

use chrono::{Duration, TimeZone, Utc};
use chrono_tz::Tz;
use common::{Harness, config, word};
use fsrs_mcp::{config::Config, store::Store, tools::StatsResult};

/// Adds Words "<deck> 1" to "<deck> n", written in kana, and returns each one's first Card id.
async fn add(h: &Harness, deck: &str, n: usize) -> Vec<i64> {
    let items = (1..=n)
        .map(|i| word(&format!("{deck}{i}"), "よむ", &["x"]))
        .collect();
    let added = h.add_items(deck, items).await.unwrap();
    added.iter().map(|a| a.cards[0].id).collect()
}

#[tokio::test]
async fn reviews_count_every_review_in_the_window_and_older_ones_drop_out() {
    let h = Harness::new();
    let ids = add(&h, "kanji", 1).await;
    // Both are Reviews of a Learning Card, and still count.
    h.review(ids[0], false).await.unwrap();
    h.review(ids[0], false).await.unwrap();

    let s = h.get_stats(None, None, None).await.unwrap();
    assert_eq!(s.decks["kanji"].reviews, 2);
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

/// A harness in Jakarta, UTC+7.
fn jakarta() -> Harness {
    Harness::with(
        Store::open_in_memory().unwrap(),
        Config {
            tz: Tz::Asia__Jakarta,
            ..config()
        },
    )
}

#[tokio::test]
async fn days_1_covers_only_today_since_local_midnight() {
    let h = jakarta();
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

/// Each deck as (deck, reviews, retention).
fn rows(s: &StatsResult) -> Vec<(&str, i64, Option<f64>)> {
    s.decks
        .iter()
        .map(|(deck, s)| (deck.as_str(), s.reviews, s.retention))
        .collect()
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
