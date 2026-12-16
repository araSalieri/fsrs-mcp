mod common;

use chrono::Duration;
use common::{Harness, basic, kanji, strings, word};
use fsrs_mcp::tools::{
    Direction::*, FieldChanges, FindItemsParams, ItemCards, ItemFields, Stage, UpdateItemParams,
};

/// An update of Item `item_id` that changes nothing.
fn update(item_id: i64) -> UpdateItemParams {
    UpdateItemParams {
        item_id,
        fields: FieldChanges::default(),
        tags: None,
        suspended: None,
    }
}

/// An update of Item `item_id` that changes only these fields.
fn change(item_id: i64, fields: FieldChanges) -> UpdateItemParams {
    UpdateItemParams {
        fields,
        ..update(item_id)
    }
}

/// Each Card's direction and Stage.
fn stages(item: &ItemCards) -> Vec<(fsrs_mcp::tools::Direction, Stage)> {
    item.cards.iter().map(|c| (c.direction, c.stage)).collect()
}

/// A search for `query` with no filters.
fn query(q: &str) -> FindItemsParams {
    FindItemsParams {
        query: Some(q.into()),
        deck: None,
        kind: None,
        tag: None,
        suspended: None,
        limit: None,
    }
}

/// Each found Item's Written Form, or prompt.
fn forms(found: &[ItemCards]) -> Vec<&str> {
    found.iter().map(|f| f.item.fields.written_form()).collect()
}

#[tokio::test]
async fn find_matches_any_text_field_ignoring_case() {
    let h = Harness::new();
    h.add_items(
        "japanese",
        vec![
            word("食べる", "たべる", &["To Eat"]),
            kanji("山", &["サン"], &["やま"], &["mountain"]),
            word("飲む", "のむ", &["to drink"]),
        ],
    )
    .await
    .unwrap();
    h.add_items(
        "trivia",
        vec![
            basic("Capital of France?", &["Paris"]),
            basic("German for anger?", &["Ärger"]),
        ],
    )
    .await
    .unwrap();

    for (q, expected) in [
        ("食べ", vec!["食べる"]),
        ("たべ", vec!["食べる"]),
        ("to ", vec!["食べる", "飲む"]),
        ("やま", vec!["山"]),
        ("サン", vec!["山"]),
        ("MOUNT", vec!["山"]),
        ("capital", vec!["Capital of France?"]),
        ("paris", vec!["Capital of France?"]),
        ("äRGER", vec!["German for anger?"]),
        ("word", vec![]),
    ] {
        assert_eq!(
            forms(&h.find_items(query(q)).await.unwrap()),
            expected,
            "{q}"
        );
    }
}

#[tokio::test]
async fn found_items_carry_each_cards_stage_and_next_due() {
    let h = Harness::new();
    let added = h
        .add_items("japanese", vec![word("食べる", "たべる", &["to eat"])])
        .await
        .unwrap();
    let meaning = added[0].cards[0].id;
    let r = h.review(meaning, true).await.unwrap();

    let found = h.find_items(query("食べる")).await.unwrap();

    assert_eq!(found[0].item, added[0].item);
    let cards: Vec<_> = found[0]
        .cards
        .iter()
        .map(|c| (c.id, c.direction, c.stage, c.due.clone()))
        .collect();
    let ids: Vec<_> = added[0].cards.iter().map(|c| c.id).collect();
    assert_eq!(
        cards,
        [
            (ids[0], Meaning, Stage::Beginner, Some(r.due)),
            (ids[1], Reading, Stage::New, None),
            (ids[2], Production, Stage::New, None),
        ]
    );
}

#[tokio::test]
async fn find_filters_by_deck_kind_and_tag_and_respects_the_limit() {
    let h = Harness::new();
    let mut tagged = word("水", "みず", &["water"]);
    tagged.tags = vec!["n5".into()];
    h.add_items(
        "japanese",
        vec![
            tagged,
            kanji("水", &["スイ"], &["みず"], &["water"]),
            word("お茶", "おちゃ", &["tea"]),
        ],
    )
    .await
    .unwrap();
    h.add_items("genki", vec![word("水", "みず", &["water"])])
        .await
        .unwrap();
    let all = || FindItemsParams {
        query: None,
        ..query("")
    };

    let deck = |d: &str| FindItemsParams {
        deck: Some(d.into()),
        ..all()
    };
    let found = h.find_items(deck(" genki ")).await.unwrap();
    assert_eq!(
        (forms(&found), found[0].item.deck.as_str()),
        (vec!["水"], "genki")
    );
    let found = h
        .find_items(FindItemsParams {
            kind: Some("kanji".into()),
            ..all()
        })
        .await
        .unwrap();
    assert_eq!(found[0].item.fields.kind(), "kanji");
    assert_eq!(found.len(), 1);
    let err = h
        .find_items(FindItemsParams {
            kind: Some("kanjii".into()),
            ..all()
        })
        .await
        .unwrap_err();
    assert!(err.contains("unknown kind \"kanjii\""), "{err}");
    let found = h
        .find_items(FindItemsParams {
            tag: Some("n5".into()),
            ..all()
        })
        .await
        .unwrap();
    assert_eq!(
        (found.len(), found[0].item.tags.as_slice()),
        (1, &["n5".to_string()][..])
    );
    let found = h
        .find_items(FindItemsParams {
            limit: Some(2),
            ..all()
        })
        .await
        .unwrap();
    assert_eq!(forms(&found), ["水", "水"]);
    assert_eq!(h.find_items(all()).await.unwrap().len(), 4);
    assert_eq!(h.find_items(query("tea")).await.unwrap().len(), 1);
}

#[tokio::test]
async fn an_update_changes_only_the_given_fields_and_keeps_every_cards_schedule() {
    let h = Harness::new();
    let added = h
        .add_items(
            "japanese",
            vec![
                word("食べる", "たべる", &["to eat"]),
                word("飲む", "のむ", &["to drink"]),
            ],
        )
        .await
        .unwrap();
    let (eat, drink) = (&added[0], &added[1]);
    // Two passes put both meaning Cards days out. 飲む is left alone to compare against.
    for _ in 0..2 {
        for item in [eat, drink] {
            h.review(item.cards[0].id, true).await.unwrap();
        }
        h.advance(Duration::minutes(10));
    }

    let updated = h
        .update_item(change(
            eat.item.id,
            FieldChanges {
                meanings: Some(strings(&[" to eat ", "to have a meal"])),
                ..Default::default()
            },
        ))
        .await
        .unwrap();

    assert_eq!(updated.item.id, eat.item.id);
    assert_eq!(updated.item.deck, "japanese");
    assert_eq!(
        updated.item.fields,
        ItemFields::Word {
            written_form: "食べる".into(),
            reading: Some("たべる".into()),
            meanings: strings(&["to eat", "to have a meal"]),
        }
    );
    assert_eq!(
        updated.cards.iter().map(|c| c.id).collect::<Vec<_>>(),
        eat.cards.iter().map(|c| c.id).collect::<Vec<_>>()
    );
    assert_eq!(
        stages(&updated),
        [
            (Meaning, Stage::Adept),
            (Reading, Stage::New),
            (Production, Stage::New)
        ]
    );

    h.advance(Duration::days(30));
    let edited = h.review(eat.cards[0].id, true).await.unwrap();
    let untouched = h.review(drink.cards[0].id, true).await.unwrap();
    assert_eq!(edited.interval, untouched.interval);
    assert_eq!(edited.answers, ["to eat", "to have a meal"]);
}

#[tokio::test]
async fn a_kana_only_word_that_gains_kanji_gets_a_new_reading_card() {
    let h = Harness::new();
    let added = h
        .add_items("japanese", vec![word("たべる", "", &["to eat"])])
        .await
        .unwrap();
    let meaning = added[0].cards[0].id;
    h.review(meaning, true).await.unwrap();

    let updated = h
        .update_item(change(
            added[0].item.id,
            FieldChanges {
                written_form: Some("食べる".into()),
                ..Default::default()
            },
        ))
        .await
        .unwrap();

    assert_eq!(
        updated.item.fields,
        ItemFields::Word {
            written_form: "食べる".into(),
            reading: Some("たべる".into()),
            meanings: strings(&["to eat"]),
        }
    );
    assert_eq!(updated.cards[0].id, meaning);
    let mut got = stages(&updated);
    got.sort_by_key(|(d, _)| *d as u8);
    assert_eq!(
        got,
        [
            (Meaning, Stage::Beginner),
            (Reading, Stage::New),
            (Production, Stage::New)
        ]
    );
    let reading = updated
        .cards
        .iter()
        .find(|c| c.direction == Reading)
        .unwrap();
    assert!(!added[0].cards.iter().any(|c| c.id == reading.id));
    assert_eq!(
        h.review(reading.id, true).await.unwrap().answers,
        ["たべる"]
    );
}

#[tokio::test]
async fn a_new_written_form_refills_a_reading_that_was_filled_from_the_old_one() {
    let h = Harness::new();
    let added = h
        .add_items("japanese", vec![word("ちょっと", "", &["a little"])])
        .await
        .unwrap();

    let updated = h
        .update_item(change(
            added[0].item.id,
            FieldChanges {
                written_form: Some("ちょうど".into()),
                ..Default::default()
            },
        ))
        .await
        .unwrap();
    assert_eq!(
        updated.item.fields,
        ItemFields::Word {
            written_form: "ちょうど".into(),
            reading: Some("ちょうど".into()),
            meanings: strings(&["a little"]),
        }
    );
}

#[tokio::test]
async fn a_word_that_loses_its_kanji_loses_its_reading_card_and_its_reviews() {
    let h = Harness::new();
    let added = h
        .add_items("japanese", vec![word("食べる", "たべる", &["to eat"])])
        .await
        .unwrap();
    let reading = added[0].cards[1].id;
    h.review(reading, true).await.unwrap();

    let updated = h
        .update_item(change(
            added[0].item.id,
            FieldChanges {
                written_form: Some("たべる".into()),
                ..Default::default()
            },
        ))
        .await
        .unwrap();

    assert_eq!(
        stages(&updated),
        [(Meaning, Stage::New), (Production, Stage::New)]
    );
    let err = h.review(reading, true).await.unwrap_err();
    assert!(err.contains(&reading.to_string()), "{err}");
    let stats = h.get_stats(None, None, None).await.unwrap();
    assert_eq!(
        stats.total.reviews, 0,
        "the reading Card's Review went with it"
    );
    h.advance(Duration::days(1));
    let due = h.get_due(None, None).await.unwrap();
    assert!(due.iter().all(|c| c.id != reading));
}

#[tokio::test]
async fn an_update_that_would_duplicate_another_item_in_the_deck_is_refused() {
    let h = Harness::new();
    let added = h
        .add_items(
            "japanese",
            vec![
                word("食べる", "たべる", &["to eat"]),
                word("飲む", "のむ", &["to drink"]),
            ],
        )
        .await
        .unwrap();
    let to = |id, form: &str| {
        change(
            id,
            FieldChanges {
                written_form: Some(form.into()),
                ..Default::default()
            },
        )
    };

    let err = h
        .update_item(to(added[1].item.id, " 食べる "))
        .await
        .unwrap_err();
    assert!(err.contains("食べる"), "{err}");
    assert!(err.contains(&added[0].item.id.to_string()), "{err}");
    assert_eq!(forms(&h.find_items(query("飲む")).await.unwrap()), ["飲む"]);

    h.update_item(to(added[0].item.id, "食べる"))
        .await
        .expect("an Item keeping its own written form is not a duplicate");
}

#[tokio::test]
async fn updates_are_validated_like_add_items_and_change_nothing_when_refused() {
    let h = Harness::new();
    let id = h
        .add_items("japanese", vec![word("食べる", "たべる", &["to eat"])])
        .await
        .unwrap()[0]
        .item
        .id;

    for (fields, tags, expected) in [
        (
            FieldChanges {
                meanings: Some(vec![]),
                ..Default::default()
            },
            None,
            "meaning",
        ),
        (
            FieldChanges {
                reading: Some("taberu".into()),
                ..Default::default()
            },
            None,
            "kana",
        ),
        (
            FieldChanges {
                prompt: Some("Eat?".into()),
                ..Default::default()
            },
            None,
            "prompt",
        ),
        (FieldChanges::default(), Some(strings(&["n5", " "])), "tag"),
    ] {
        let err = h
            .update_item(UpdateItemParams {
                fields,
                tags,
                ..update(id)
            })
            .await
            .unwrap_err();
        assert!(err.contains(expected), "{err}");
    }

    let found = h.find_items(query("食べる")).await.unwrap();
    assert_eq!(
        found[0].item.fields,
        ItemFields::Word {
            written_form: "食べる".into(),
            reading: Some("たべる".into()),
            meanings: strings(&["to eat"]),
        }
    );
    assert!(found[0].item.tags.is_empty());
}

#[tokio::test]
async fn retagging_an_item_moves_it_between_tag_filters_in_get_due_and_stats() {
    let h = Harness::new();
    let mut tagged = word("ねこ", "", &["cat"]);
    tagged.tags = strings(&["n4"]);
    let id = h.add_items("japanese", vec![tagged]).await.unwrap()[0]
        .item
        .id;

    h.update_item(UpdateItemParams {
        tags: Some(strings(&["n5"])),
        ..update(id)
    })
    .await
    .unwrap();

    for (tag, due, cards) in [("n4", 0, 0), ("n5", 1, 2)] {
        assert_eq!(
            h.get_due_tagged(None, tag).await.unwrap().len(),
            due,
            "{tag}"
        );
        let stats = h.get_stats(None, None, Some(tag)).await.unwrap();
        assert_eq!(stats.total.stages.new, cards, "{tag}");
    }
}

#[tokio::test]
async fn tags_are_trimmed_on_add_and_update() {
    let h = Harness::new();
    let mut tagged = word("食べる", "たべる", &["to eat"]);
    tagged.tags = strings(&[" n5 "]);
    let added = h.add_items("japanese", vec![tagged]).await.unwrap();
    assert_eq!(added[0].item.tags, ["n5"]);
    let mut blank = word("飲む", "のむ", &["to drink"]);
    blank.tags = strings(&[""]);
    let err = h.add_items("japanese", vec![blank]).await.unwrap_err();
    assert!(err.contains("item 1") && err.contains("tag"), "{err}");

    let updated = h
        .update_item(UpdateItemParams {
            tags: Some(strings(&["n5", " verbs "])),
            ..update(added[0].item.id)
        })
        .await
        .unwrap();

    assert_eq!(updated.item.tags, ["n5", "verbs"]);
    assert_eq!(updated.item.fields, added[0].item.fields);
}

#[tokio::test]
async fn a_deleted_item_is_gone_with_its_reviews_from_get_due_find_items_and_stats() {
    let h = Harness::new();
    let added = h
        .add_items(
            "japanese",
            vec![
                word("食べる", "たべる", &["to eat"]),
                word("飲む", "のむ", &["to drink"]),
            ],
        )
        .await
        .unwrap();
    let (eat, drink) = (&added[0], &added[1]);
    h.review(eat.cards[0].id, true).await.unwrap();

    h.delete_item(eat.item.id).await.unwrap();
    assert_eq!(
        h.get_stats(None, None, None).await.unwrap().total.reviews,
        0
    );

    // Past the time 食べる's meaning Card would have been due again.
    h.advance(Duration::days(1));
    let due = h.get_due(None, None).await.unwrap();
    assert!(!due.is_empty());
    assert!(due.iter().all(|c| c.item.id == drink.item.id));
    assert_eq!(forms(&h.find_items(query("")).await.unwrap()), ["飲む"]);
    let err = h.review(eat.cards[0].id, true).await.unwrap_err();
    assert!(err.contains("unknown card"), "{err}");
}

#[tokio::test]
async fn unknown_item_ids_are_clear_errors() {
    let h = Harness::new();
    let id = h
        .add_items("japanese", vec![word("食べる", "たべる", &["to eat"])])
        .await
        .unwrap()[0]
        .item
        .id;
    h.delete_item(id).await.unwrap();

    for err in [
        h.update_item(update(id)).await.unwrap_err(),
        h.delete_item(id).await.unwrap_err(),
        h.delete_item(42).await.unwrap_err(),
    ] {
        assert!(err.starts_with("unknown item id"), "{err}");
    }
}
