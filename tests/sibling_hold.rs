mod common;

use chrono::{Duration, TimeZone, Utc};
use chrono_tz::Tz;
use common::{Harness, cards, config, word};
use fsrs_mcp::tools::{Direction::*, Stage::*};
use fsrs_mcp::{config::Config, store::Store};

#[tokio::test]
async fn reviewing_a_card_holds_its_sibling_cards_until_local_midnight() {
    let h = Harness::new();
    let added = h
        .add_items(
            "japanese",
            vec![
                word("食べる", "たべる", &["to eat"]),
                word("犬", "いぬ", &["dog"]),
            ],
        )
        .await
        .unwrap();

    h.review(added[0].cards[0].id, true).await.unwrap();

    let dog = [("犬", Meaning), ("犬", Reading), ("犬", Production)];
    assert_eq!(cards(&h.get_due(None, None).await.unwrap()), dog);
    // 23:59 the same day: the reviewed Card is due again, its siblings still wait.
    h.advance(Duration::minutes(11 * 60 + 59));
    let due = h.get_due(None, None).await.unwrap();
    assert_eq!(cards(&due)[0], ("食べる", Meaning));
    assert_eq!(cards(&due)[1..], dog);

    h.advance(Duration::minutes(1));
    assert_eq!(h.now(), Utc.with_ymd_and_hms(2026, 1, 2, 0, 0, 0).unwrap());
    let due = h.get_due(None, Some(100)).await.unwrap();
    assert_eq!(
        cards(&due),
        [
            ("食べる", Meaning),
            ("食べる", Reading),
            ("食べる", Production),
            ("犬", Meaning),
            ("犬", Reading),
            ("犬", Production),
        ]
    );
}

#[tokio::test]
async fn the_hold_covers_due_reviews_and_learning_cards() {
    let h = Harness::new();
    let added = h
        .add_items("japanese", vec![word("食べる", "たべる", &["to eat"])])
        .await
        .unwrap();
    let [meaning, reading, production] = [0, 1, 2].map(|i| added[0].cards[i].id);
    // Reading becomes a Learning Card due since day 2, meaning a Review due on day 5.
    let r = h.review(meaning, true).await.unwrap();
    h.advance_to(&r);
    let meaning_due = h.review(meaning, true).await.unwrap();
    h.advance(Duration::days(1));
    h.review(reading, true).await.unwrap();
    h.advance_to(&meaning_due);
    let due = h.get_due(None, None).await.unwrap();
    let stages: Vec<_> = due.iter().map(|c| c.stage).collect();
    assert_eq!(stages, [Beginner, Adept, New]);

    h.review(production, true).await.unwrap();

    assert!(h.get_due(None, None).await.unwrap().is_empty());
    h.advance(Duration::minutes(10));
    let due = h.get_due(None, None).await.unwrap();
    assert_eq!(cards(&due), [("食べる", Production)]);
    h.advance(Duration::days(1));
    let due = h.get_due(None, None).await.unwrap();
    assert_eq!(
        cards(&due),
        [
            ("食べる", Reading),
            ("食べる", Meaning),
            ("食べる", Production)
        ]
    );
}

#[tokio::test]
async fn a_card_failed_today_comes_back_the_same_day() {
    let h = Harness::new();
    let added = h
        .add_items("japanese", vec![word("犬", "いぬ", &["dog"])])
        .await
        .unwrap();

    let r = h.review(added[0].cards[0].id, false).await.unwrap();

    h.advance_to(&r);
    let due = h.get_due(None, None).await.unwrap();
    assert_eq!(cards(&due), [("犬", Meaning)]);
    assert_eq!(due[0].stage, Beginner);
}

#[tokio::test]
async fn the_hold_ends_at_midnight_in_tz_not_utc() {
    let h = Harness::with(
        Store::open_in_memory().unwrap(),
        Config {
            tz: Tz::Asia__Jakarta,
            ..config()
        },
    );
    let added = h
        .add_items("japanese", vec![word("犬", "いぬ", &["dog"])])
        .await
        .unwrap();
    // 16:30 UTC on Jan 1 is 23:30 on Jan 1 in Jakarta.
    h.advance(Duration::minutes(4 * 60 + 30));
    h.review(added[0].cards[0].id, true).await.unwrap();
    assert!(h.get_due(None, None).await.unwrap().is_empty());

    // 17:00 UTC, still Jan 1 in UTC, is midnight on Jan 2 in Jakarta.
    h.advance(Duration::minutes(30));
    let due = h.get_due(None, None).await.unwrap();
    assert_eq!(
        cards(&due),
        [("犬", Meaning), ("犬", Reading), ("犬", Production)]
    );
}
