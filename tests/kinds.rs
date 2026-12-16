mod common;

use common::{Harness, cards, kanji, phrase};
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

#[tokio::test]
async fn a_phrase_gets_meaning_production_and_listening_cards() {
    let h = Harness::new();

    h.add_items(
        "japanese",
        vec![
            phrase(
                "お疲れ様です",
                "おつかれさまです",
                &["thanks for your work"],
            ),
            phrase("いただきます", "", &["let's eat"]),
        ],
    )
    .await
    .unwrap();
    let due = h.get_due(None, None).await.unwrap();

    assert_eq!(
        cards(&due),
        [
            ("お疲れ様です", Meaning),
            ("お疲れ様です", Production),
            ("お疲れ様です", Listening),
            ("いただきます", Meaning),
            ("いただきます", Production),
            ("いただきます", Listening),
        ]
    );
    assert_eq!(due[0].answers, ["thanks for your work"]);
    assert_eq!(due[1].answers, ["おつかれさまです"]);
    assert_eq!(due[2].answers, ["thanks for your work"]);
    assert_eq!(due[4].answers, ["いただきます"]);
}

#[tokio::test]
async fn a_phrase_with_kanji_needs_a_reading() {
    let h = Harness::new();

    let err = h
        .add_items("japanese", vec![phrase("お疲れ様です", "", &["thanks"])])
        .await
        .unwrap_err();

    assert!(err.starts_with("item 1:"), "{err}");
}
