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

#[tokio::test]
async fn a_kana_only_word_gets_meaning_and_production_cards_with_its_reading_defaulted() {
    let h = Harness::new();

    h.add_items("japanese", vec![word("ちょっと", "", &["a little"])])
        .await
        .unwrap();
    let due = h.get_due(None, None).await.unwrap();

    assert_eq!(
        cards(&due),
        [("ちょっと", Meaning), ("ちょっと", Production)]
    );
    assert_eq!(due[1].answers, ["ちょっと"]);
}

#[tokio::test]
async fn new_cards_come_in_the_order_their_items_were_added() {
    let h = Harness::new();
    h.add_items("japanese", vec![word("ちょっと", "", &["a little"])])
        .await
        .unwrap();
    h.add_items("rust", vec![word("ねこ", "", &["cat"])])
        .await
        .unwrap();
    h.add_items("japanese", vec![word("犬", "いぬ", &["dog"])])
        .await
        .unwrap();

    let all = h.get_due(None, None).await.unwrap();
    let japanese = h.get_due(Some(" japanese "), None).await.unwrap();

    assert_eq!(
        cards(&all),
        [
            ("ちょっと", Meaning),
            ("ちょっと", Production),
            ("ねこ", Meaning),
            ("ねこ", Production),
            ("犬", Meaning),
            ("犬", Reading),
            ("犬", Production)
        ]
    );
    assert_eq!(
        cards(&japanese),
        [
            ("ちょっと", Meaning),
            ("ちょっと", Production),
            ("犬", Meaning),
            ("犬", Reading),
            ("犬", Production)
        ]
    );
}

#[tokio::test]
async fn get_due_returns_10_cards_by_default_and_at_most_100() {
    let h = Harness::new();
    let items = (0..60)
        .map(|i| word(&format!("{i}"), "かず", &["number"]))
        .collect();
    h.add_items("numbers", items).await.unwrap();

    assert_eq!(h.get_due(None, None).await.unwrap().len(), 10);
    assert_eq!(h.get_due(None, Some(3)).await.unwrap().len(), 3);
    assert_eq!(h.get_due(None, Some(1000)).await.unwrap().len(), 100);
}

#[tokio::test]
async fn empty_deck_written_form_or_meanings_are_refused_and_nothing_is_added() {
    let h = Harness::new();

    for (deck, item) in [
        (" ", word("犬", "いぬ", &["dog"])),
        ("japanese", word(" ", "いぬ", &["dog"])),
        ("japanese", word("犬", "いぬ", &[])),
        ("japanese", word("犬", "いぬ", &["dog", " "])),
        ("japanese", word("犬", "", &["dog"])),
    ] {
        let ok = word("ねこ", "", &["cat"]);
        let err = h.add_items(deck, vec![ok, item]).await.unwrap_err();
        assert!(
            deck.trim().is_empty() || err.starts_with("item 2:"),
            "{err}"
        );
    }
    assert!(h.get_due(None, None).await.unwrap().is_empty());
}
