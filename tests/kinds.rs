mod common;

use common::{Harness, basic, cards, kanji, phrase, word};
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
    h.introduce(&added[0]).await;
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

    let added = h
        .add_items(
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
    h.review(added[0].cards[0].id, true).await.unwrap();
    h.introduce(&added[1]).await;
    let due = h.get_due(None, None).await.unwrap();

    assert_eq!(
        cards(&due),
        [
            ("お疲れ様です", Meaning),
            ("いただきます", Meaning),
            ("お疲れ様です", Production),
            ("お疲れ様です", Listening),
            ("いただきます", Production),
            ("いただきます", Listening),
        ]
    );
    assert_eq!(due[0].answers, ["thanks for your work"]);
    assert_eq!(due[2].answers, ["おつかれさまです"]);
    assert_eq!(due[3].answers, ["thanks for your work"]);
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

#[tokio::test]
async fn a_basic_item_gets_one_card_answered_by_its_answers() {
    let h = Harness::new();

    h.add_items(
        "rust",
        vec![basic("What does `?` do?", &["propagates errors"])],
    )
    .await
    .unwrap();
    let due = h.get_due(None, None).await.unwrap();

    assert_eq!(cards(&due), [("What does `?` do?", Basic)]);
    assert_eq!(due[0].answers, ["propagates errors"]);
}

#[tokio::test]
async fn a_basic_item_needs_a_prompt_and_an_answer() {
    let h = Harness::new();

    for item in [basic(" ", &["a"]), basic("q", &[]), basic("q", &["a", " "])] {
        let err = h.add_items("rust", vec![item]).await.unwrap_err();
        assert!(err.starts_with("item 1:"), "{err}");
    }
}

#[tokio::test]
async fn readings_must_be_kana_and_a_kanji_one_kanji_or_the_whole_call_is_refused() {
    let h = Harness::new();

    for item in [
        word("食べる", "taberu", &["to eat"]),
        word("食べる", "た.べる", &["to eat"]),
        word("食べる", "たべる!", &["to eat"]),
        word("食べる", "た・べる", &["to eat"]),
        word("食べる", "たべる゛", &["to eat"]),
        word("食べる", "ゟ", &["to eat"]),
        word("食べる", "゠たべる", &["to eat"]),
        kanji("食", &[], &[".たべる"], &["eat"]),
        kanji("食", &[], &["たべる."], &["eat"]),
        kanji("食", &[], &["た.べ.る"], &["eat"]),
        kanji("食", &[], &["た..べる"], &["eat"]),
        phrase("お疲れ様です", "otsukaresama", &["thanks"]),
        kanji("食", &["shoku"], &[], &["eat"]),
        kanji("食", &["ショ.ク"], &[], &["eat"]),
        kanji("食", &[], &["ta.beru"], &["eat"]),
        kanji("食", &[" "], &[], &["eat"]),
        kanji("食", &[], &[], &["eat"]),
        kanji("食", &["ショク"], &[], &[]),
        kanji("食べ", &["ショク"], &[], &["eat"]),
        kanji("た", &["タ"], &[], &["field"]),
    ] {
        let ok = word("ねこ", "", &["cat"]);
        let err = h.add_items("japanese", vec![ok, item]).await.unwrap_err();
        assert!(err.starts_with("item 2:"), "{err}");
    }
    assert!(h.get_due(None, None).await.unwrap().is_empty());

    h.add_items(
        "japanese",
        vec![
            kanji("々", &["ノ"], &[], &["repeat mark"]),
            word("ラーメン", "らーめん", &["ramen"]),
        ],
    )
    .await
    .unwrap();
}

#[tokio::test]
async fn an_item_with_the_same_deck_kind_and_written_form_is_refused_naming_the_existing_one() {
    let h = Harness::new();
    let added = h
        .add_items(
            "japanese",
            vec![
                kanji("食", &["ショク"], &[], &["eat"]),
                word("食", "しょく", &["food"]),
            ],
        )
        .await
        .unwrap();
    h.add_items("other", vec![word("食", "しょく", &["food"])])
        .await
        .unwrap();

    let err = h
        .add_items(
            "japanese",
            vec![word("犬", "いぬ", &["dog"]), word(" 食 ", "た", &["meal"])],
        )
        .await
        .unwrap_err();
    let in_call = h
        .add_items(
            "japanese",
            vec![word("犬", "いぬ", &["dog"]), word("犬", "けん", &["dog"])],
        )
        .await
        .unwrap_err();

    let word_id = added[1].item.id;
    assert!(err.starts_with("item 2:"), "{err}");
    assert!(err.contains(&format!("id {word_id}")), "{err}");
    assert!(err.contains("食"), "{err}");
    assert!(in_call.starts_with("item 2:"), "{in_call}");
    assert!(in_call.contains("item 1"), "{in_call}");
    assert_eq!(
        h.get_due(Some("japanese"), Some(100)).await.unwrap().len(),
        2
    );
}

#[tokio::test]
async fn get_due_filters_by_tag_as_well_as_deck() {
    let h = Harness::new();
    let tagged = |mut item: fsrs_mcp::tools::NewItem, tags: &[&str]| {
        item.tags = common::strings(tags);
        item
    };
    h.add_items(
        "japanese",
        vec![
            tagged(word("ねこ", "", &["cat"]), &["jlpt-n5", "animals"]),
            tagged(word("いぬ", "", &["dog"]), &["animals"]),
            word("はい", "", &["yes"]),
        ],
    )
    .await
    .unwrap();
    h.add_items(
        "rust",
        vec![tagged(basic("Box?", &["heap pointer"]), &["animals"])],
    )
    .await
    .unwrap();

    let n5 = h.get_due_tagged(None, " jlpt-n5 ").await.unwrap();
    let animals = h.get_due_tagged(Some("japanese"), "animals").await.unwrap();

    assert_eq!(cards(&n5), [("ねこ", Meaning)]);
    assert_eq!(cards(&animals), [("ねこ", Meaning), ("いぬ", Meaning)]);
    // A blank filter is no filter.
    assert_eq!(h.get_due_tagged(Some(" "), "").await.unwrap().len(), 4);
}
