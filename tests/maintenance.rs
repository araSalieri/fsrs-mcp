mod common;

use common::{Harness, basic, kanji, word};
use fsrs_mcp::tools::{Direction::*, FindItemsParams, ItemCards, Stage};

/// A search for `query` with no filters.
fn query(q: &str) -> FindItemsParams {
    FindItemsParams {
        query: Some(q.into()),
        deck: None,
        kind: None,
        tag: None,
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
    h.add_items("trivia", vec![basic("Capital of France?", &["Paris"])])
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
