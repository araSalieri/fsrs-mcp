mod common;

use chrono::{Duration, TimeZone, Utc};
use common::{Harness, cards, word};
use fsrs_mcp::tools::{Direction::*, Stage::*};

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
