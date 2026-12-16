mod common;

use common::{Harness, cards, strings, word};
use fsrs_mcp::tools::{Direction::*, ItemFields};

#[tokio::test]
async fn a_word_with_kanji_gets_meaning_reading_and_production_cards() {
    let h = Harness::new();

    let added = h
        .add_items("japanese", vec![word("食べる", "たべる", &["to eat"])])
        .await
        .unwrap();
    let due = h.get_due(None, None).await.unwrap();

    assert_eq!(added.len(), 1);
    let directions: Vec<_> = added[0].cards.iter().map(|c| c.direction).collect();
    assert_eq!(directions, [Meaning, Reading, Production]);
    assert_eq!(
        cards(&due),
        [
            ("食べる", Meaning),
            ("食べる", Reading),
            ("食べる", Production)
        ]
    );
    let item = &due[0].item;
    assert_eq!(item.id, added[0].item.id);
    assert_eq!(item.deck, "japanese");
    assert_eq!(
        item.fields,
        ItemFields::Word {
            written_form: "食べる".into(),
            reading: Some("たべる".into()),
            meanings: strings(&["to eat"]),
        }
    );
    assert_eq!(due[0].id, added[0].cards[0].id);
    assert_eq!(due[0].answers, ["to eat"]);
    assert_eq!(due[1].answers, ["たべる"]);
    assert_eq!(due[2].answers, ["たべる"]);
}
