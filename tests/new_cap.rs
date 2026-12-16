mod common;

use common::{Harness, basic, cards, kanji, phrase, word};
use fsrs_mcp::tools::Direction::*;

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
