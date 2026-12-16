mod common;

use common::{Harness, cards, kanji};
use fsrs_mcp::tools::Direction::*;

#[tokio::test]
async fn a_kanji_gets_meaning_and_reading_cards_where_any_reading_passes() {
    let h = Harness::new();

    let added = h
        .add_items(
            "japanese",
            vec![kanji(
                "食",
                &["ショク", "ジキ"],
                &["く.う", "た.べる"],
                &["eat", "food"],
            )],
        )
        .await
        .unwrap();
    let due = h.get_due(None, None).await.unwrap();

    let directions: Vec<_> = added[0].cards.iter().map(|c| c.direction).collect();
    assert_eq!(directions, [Meaning, Reading]);
    assert_eq!(cards(&due), [("食", Meaning), ("食", Reading)]);
    assert_eq!(due[0].answers, ["eat", "food"]);
    assert_eq!(due[1].answers, ["ショク", "ジキ", "くう", "たべる"]);
}
