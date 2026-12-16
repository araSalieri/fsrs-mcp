mod common;

use chrono::{Duration, TimeZone, Utc};
use common::{Harness, cards, word};
use fsrs_mcp::tools::Direction::*;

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
