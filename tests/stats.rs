mod common;

use std::collections::BTreeMap;

use chrono::{Duration, TimeZone, Utc};
use chrono_tz::Tz;
use common::{Harness, TempDb, basic, config, due, kanji, phrase, word};
use fsrs_mcp::{
    config::Config,
    store::{MIGRATIONS, Store},
    tools::{AddedItem, Direction, Stats, StatsResult},
};
use serde_json::json;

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

/// The id of `item`'s Card in `direction`.
fn card(item: &AddedItem, direction: Direction) -> i64 {
    item.cards
        .iter()
        .find(|c| c.direction == direction)
        .unwrap()
        .id
}

/// Each group as (name, reviews, retention).
fn by(groups: &BTreeMap<String, Stats>) -> Vec<(&str, i64, Option<f64>)> {
    groups
        .iter()
        .map(|(name, s)| (name.as_str(), s.reviews, s.retention))
        .collect()
}

#[tokio::test]
async fn reviews_and_retention_are_broken_down_by_kind_and_direction() {
    let h = Harness::new();
    let items = vec![
        word("食べる", "たべる", &["to eat"]),
        phrase(
            "お疲れ様です",
            "おつかれさまです",
            &["thanks for your work"],
        ),
        kanji("食", &["ショク"], &[], &["eat"]),
        basic("Capital of France?", &["Paris"]),
    ];
    let added = h.add_items("japanese", items).await.unwrap();
    let recall = card(&added[0], Direction::Recall);
    let listening = card(&added[1], Direction::Listening);
    graduate(&h, recall).await;
    h.review(recall, true).await.unwrap();
    graduate(&h, listening).await;
    h.review(listening, false).await.unwrap();

    let s = h.get_stats(None, None, None).await.unwrap();

    assert_eq!(
        by(&s.kinds),
        [
            ("basic", 0, None),
            ("kanji", 0, None),
            ("phrase", 3, Some(0.0)),
            ("word", 3, Some(1.0))
        ]
    );
    assert_eq!(
        by(&s.directions),
        [
            ("basic", 0, None),
            ("listening", 3, Some(0.0)),
            ("meaning", 0, None),
            ("reading", 0, None),
            ("recall", 3, Some(1.0))
        ]
    );
}

/// Passes Card `id` `n` times, each time once it is due.
async fn pass(h: &Harness, id: i64, n: usize) {
    for _ in 0..n {
        let r = h.review(id, true).await.unwrap();
        h.advance(due(&r) - h.now());
    }
}

#[tokio::test]
async fn stages_count_cards_by_srs_stage_with_all_six_present() {
    let h = Harness::new();
    // Kana-only Words: a meaning and a recall Card each.
    let ids = add(&h, "kanji", 3).await;
    pass(&h, ids[2], 3).await; // Beginner, Adept, then Seasoned
    pass(&h, ids[1], 2).await; // Beginner, then Adept
    h.review(ids[0], false).await.unwrap();
    add(&h, "rust", 1).await;

    let s = h.get_stats(None, None, None).await.unwrap();

    let stages = |s: &Stats| serde_json::to_value(s).unwrap()["stages"].clone();
    assert_eq!(
        stages(&s.decks["kanji"]),
        json!({"new": 3, "beginner": 1, "adept": 1, "seasoned": 1, "expert": 0, "master": 0})
    );
    assert_eq!(
        stages(&s.total),
        json!({"new": 5, "beginner": 1, "adept": 1, "seasoned": 1, "expert": 0, "master": 0})
    );
    assert_eq!(
        stages(&s.directions["meaning"]),
        json!({"new": 1, "beginner": 1, "adept": 1, "seasoned": 1, "expert": 0, "master": 0})
    );
}

#[tokio::test]
async fn forecast_counts_due_cards_per_local_day_with_overdue_today_and_new_left_out() {
    let h = jakarta();
    let ids = add(&h, "kanji", 2).await; // their recall Cards stay New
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

/// Each Struggling Card as (Written Form, direction, lapses).
fn struggling(s: &StatsResult) -> Vec<(&str, Direction, i64)> {
    s.struggling
        .iter()
        .map(|c| (c.item.fields.written_form(), c.direction, c.lapses))
        .collect()
}

#[tokio::test]
async fn a_card_with_3_lapses_is_struggling_and_listed_with_its_item() {
    let h = Harness::new();
    let ids = add(&h, "kanji", 2).await;
    lapse(&h, ids[0], 3).await;
    lapse(&h, ids[1], 2).await;

    let s = h.get_stats(None, None, None).await.unwrap();

    assert_eq!(struggling(&s), [("kanji1", Direction::Meaning, 3)]);
    let c = &s.struggling[0];
    assert_eq!((c.id, c.item.deck.as_str()), (ids[0], "kanji"));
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
    assert_eq!(got, want, "kanji11 is dropped");
}

#[tokio::test]
async fn the_deck_and_tag_filters_narrow_every_count_and_struggling_cards() {
    let h = Harness::new();
    let mut tagged = word("たべる", "", &["to eat"]);
    tagged.tags = vec!["n5".into()];
    let a = h
        .add_items("a", vec![tagged, word("のむ", "", &["to drink"])])
        .await
        .unwrap();
    let b = add(&h, "b", 1).await[0];
    let (a1, a2) = (a[0].cards[0].id, a[1].cards[0].id);
    for id in [a1, a2, b] {
        lapse(&h, id, 3).await;
    }

    let s = h.get_stats(None, Some(" b "), None).await.unwrap();
    assert_eq!(rows(&s), [("b", 8, Some(0.0))]);
    assert_eq!((s.total.reviews, s.total.stages.new), (8, 1));
    assert_eq!(s.kinds["word"].reviews, 8);
    assert_eq!(struggling(&s), [("b1", Direction::Meaning, 3)]);

    let s = h.get_stats(None, None, Some("n5")).await.unwrap();
    assert_eq!(rows(&s), [("a", 8, Some(0.0))]);
    assert_eq!((s.total.reviews, s.total.stages.new), (8, 1));
    assert_eq!(
        by(&s.directions),
        [("meaning", 8, Some(0.0)), ("recall", 0, None)]
    );
    assert_eq!(struggling(&s), [("たべる", Direction::Meaning, 3)]);

    // A blank filter is no filter.
    let s = h.get_stats(None, Some(""), Some(" ")).await.unwrap();
    assert_eq!(s.decks.len(), 2);
    assert_eq!(s.struggling.len(), 3);

    let s = h.get_stats(None, None, Some("n3")).await.unwrap();
    assert!(s.decks.is_empty() && s.kinds.is_empty() && s.struggling.is_empty());
    assert_eq!(s.total.reviews, 0);
}

#[test]
fn get_stats_is_read_only_and_says_how_to_read_it() {
    let tool = fsrs_mcp::tools::Tools::get_stats_tool_attr();
    assert_eq!(tool.annotations.unwrap().read_only_hint, Some(true));
    let d = tool.description.unwrap();
    for phrase in [
        "how am I doing",
        "desired retention",
        "struggling",
        "drill",
        "failed Responses",
        "rewrite",
        "listening",
    ] {
        assert!(d.contains(phrase), "lacks {phrase:?}");
    }
}

/// Takes a New Card past learning, then fails it from Review once per Response, each a Lapse with that Response, or none.
async fn lapse_responding(h: &Harness, id: i64, responses: &[Option<&str>]) {
    graduate(h, id).await;
    for response in responses {
        match response {
            Some(r) => h.review_responding(id, false, r).await.unwrap(),
            None => h.review(id, false).await.unwrap(),
        };
        h.review_responding(id, true, "passed").await.unwrap();
    }
}

#[tokio::test]
async fn a_struggling_card_lists_its_last_3_failed_responses_newest_first() {
    let h = Harness::new();
    let id = add(&h, "kanji", 1).await[0];
    let typed = [Some("one"), Some("two"), None, Some("three"), Some("four")];
    lapse_responding(&h, id, &typed).await;

    let s = h.get_stats(None, None, None).await.unwrap();

    assert_eq!(s.struggling[0].failed_responses, ["four", "three", "two"]);
}

#[tokio::test]
async fn a_struggling_card_lists_fewer_failed_responses_when_it_has_fewer_and_none_of_its_siblings()
{
    let h = Harness::new();
    let added = h
        .add_items("japanese", vec![word("食べる", "たべる", &["to eat"])])
        .await
        .unwrap();
    let (meaning, recall) = (
        card(&added[0], Direction::Meaning),
        card(&added[0], Direction::Recall),
    );
    lapse_responding(&h, meaning, &[None, Some("to drink"), None]).await;
    h.advance(Duration::days(1));
    h.review_responding(recall, false, "飲む").await.unwrap();

    let s = h.get_stats(None, None, None).await.unwrap();

    assert_eq!(struggling(&s), [("食べる", Direction::Meaning, 3)]);
    assert_eq!(s.struggling[0].failed_responses, ["to drink"]);
}

#[tokio::test]
async fn an_undone_failed_review_drops_its_response_from_the_struggling_card() {
    let h = Harness::new();
    let id = add(&h, "kanji", 1).await[0];
    lapse_responding(&h, id, &[Some("one"), Some("two"), Some("three")]).await;
    let fail = h.review_responding(id, false, "four").await.unwrap();

    h.undo_review(fail.review_id).await.unwrap();

    let s = h.get_stats(None, None, None).await.unwrap();
    assert_eq!(s.struggling[0].failed_responses, ["three", "two", "one"]);
}

#[tokio::test]
async fn a_struggling_card_whose_lapses_predate_responses_is_listed_with_none() {
    let db = TempDb::new("stats-struggling-migration");
    // The schema before Responses, with a Basic Item whose Card lapsed 3 times in December.
    let old = rusqlite::Connection::open(&db.0).unwrap();
    for sql in &MIGRATIONS[..4] {
        old.execute_batch(sql).unwrap();
    }
    old.execute_batch(
        r#"PRAGMA user_version = 4;
        INSERT INTO items (id, deck, kind, written_form, fields, tags, created_at)
        VALUES (1, 'trivia', 'basic', 'Capital of France?',
                '{"kind":"basic","prompt":"Capital of France?","answers":["Paris"]}', '[]', 1764547200);
        INSERT INTO cards (id, item_id, direction, created_at, due, stability, difficulty,
                           reps, lapses, state, last_review)
        VALUES (1, 1, 'basic', 1764547200, 1767225600, 2.0, 8.0, 9, 3, 2, 1767139200);
        INSERT INTO reviews (id, card_id, reviewed_at, pass, state_before, state_after,
                             elapsed_days, scheduled_days_before, scheduled_days_after)
        VALUES (1, 1, 1765152000, 0, 2, 3, 7, 7, 0),
               (2, 1, 1765756800, 0, 2, 3, 7, 7, 0),
               (3, 1, 1766361600, 0, 2, 3, 7, 7, 0);"#,
    )
    .unwrap();
    drop(old);
    let h = Harness::with_store(Store::open(&db.0).unwrap());

    let s = h.get_stats(None, None, None).await.unwrap();

    assert_eq!(
        struggling(&s),
        [("Capital of France?", Direction::Basic, 3)]
    );
    assert!(s.struggling[0].failed_responses.is_empty());
}
