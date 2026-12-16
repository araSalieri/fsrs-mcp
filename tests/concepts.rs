mod common;

use chrono::Duration;
use common::{Harness, basic, cards, config, strings};
use fsrs_mcp::{
    config::Config,
    store::Store,
    tools::{
        Direction::*, FieldChanges, FindItemsParams, ItemFields, NewItem, Stage, UpdateItemParams,
    },
};

/// A Concept Item with no Tags.
fn concept(question: &str, key_points: &[&str]) -> NewItem {
    NewItem {
        fields: ItemFields::Concept {
            question: question.into(),
            key_points: strings(key_points),
        },
        tags: vec![],
    }
}

const HANDSHAKE: &str = "How does a TCP handshake work?";
const POINTS: [&str; 3] = ["SYN from client", "SYN-ACK from server", "ACK from client"];

#[tokio::test]
async fn a_concept_gets_one_concept_card_answered_by_its_key_points() {
    let h = Harness::new();

    let added = h
        .add_items("networking", vec![concept(HANDSHAKE, &POINTS)])
        .await
        .unwrap();
    let due = h.get_due(None, None).await.unwrap();

    let directions: Vec<_> = added[0].cards.iter().map(|c| c.direction).collect();
    assert_eq!(directions, [Concept]);
    assert_eq!(cards(&due), [(HANDSHAKE, Concept)]);
    assert_eq!(due[0].answers, POINTS);
}

#[tokio::test]
async fn a_concept_needs_a_question_and_a_key_point() {
    let h = Harness::new();

    for item in [
        concept(" ", &POINTS),
        concept(HANDSHAKE, &[]),
        concept(HANDSHAKE, &["SYN from client", " "]),
    ] {
        let err = h.add_items("networking", vec![item]).await.unwrap_err();
        assert!(err.starts_with("item 1:"), "{err}");
    }
}

#[tokio::test]
async fn a_concept_with_a_question_already_in_the_deck_is_refused() {
    let h = Harness::new();
    let added = h
        .add_items("networking", vec![concept(HANDSHAKE, &POINTS)])
        .await
        .unwrap();
    h.add_items("other", vec![concept(HANDSHAKE, &POINTS)])
        .await
        .unwrap();

    let err = h
        .add_items("networking", vec![concept(HANDSHAKE, &["SYN"])])
        .await
        .unwrap_err();

    assert!(err.contains(&format!("id {}", added[0].item.id)), "{err}");
}

#[tokio::test]
async fn a_new_concept_is_offered_through_its_card_and_uses_one_cap_slot() {
    let h = Harness::with(
        Store::open_in_memory().unwrap(),
        Config {
            new_per_day: 1,
            ..config()
        },
    );
    let added = h
        .add_items(
            "networking",
            vec![
                concept(HANDSHAKE, &POINTS),
                basic("Port of HTTPS?", &["443"]),
            ],
        )
        .await
        .unwrap();

    assert_eq!(
        cards(&h.get_due(None, None).await.unwrap()),
        [(HANDSHAKE, Concept)]
    );
    h.review(added[0].cards[0].id, true).await.unwrap();
    // Still learning, so it comes back, but the cap is used up.
    h.advance(Duration::hours(1));
    assert_eq!(
        cards(&h.get_due(None, None).await.unwrap()),
        [(HANDSHAKE, Concept)]
    );
}

#[tokio::test]
async fn an_update_changes_a_concepts_question_or_key_points_and_keeps_its_schedule() {
    let h = Harness::new();
    let added = h
        .add_items("networking", vec![concept(HANDSHAKE, &POINTS)])
        .await
        .unwrap();
    let card = added[0].cards[0].id;
    let reviewed = h.review(card, true).await.unwrap();
    let change = |fields| UpdateItemParams {
        item_id: added[0].item.id,
        fields,
        ..Default::default()
    };

    h.update_item(change(FieldChanges {
        question: Some(" What are the steps of a TCP handshake? ".into()),
        ..Default::default()
    }))
    .await
    .unwrap();
    let updated = h
        .update_item(change(FieldChanges {
            key_points: Some(strings(&["SYN", "SYN-ACK", "ACK"])),
            ..Default::default()
        }))
        .await
        .unwrap();

    assert_eq!(
        updated.item.fields,
        ItemFields::Concept {
            question: "What are the steps of a TCP handshake?".into(),
            key_points: strings(&["SYN", "SYN-ACK", "ACK"]),
        }
    );
    let c = &updated.cards[0];
    assert_eq!(
        (updated.cards.len(), c.id, c.stage, c.due.as_deref()),
        (1, card, Stage::Beginner, Some(reviewed.due.as_str()))
    );
    for fields in [
        FieldChanges {
            prompt: Some("q".into()),
            ..Default::default()
        },
        FieldChanges {
            meanings: Some(strings(&["m"])),
            ..Default::default()
        },
    ] {
        let err = h.update_item(change(fields)).await.unwrap_err();
        assert!(err.starts_with("a concept has no"), "{err}");
    }
    let err = h
        .update_item(change(FieldChanges {
            key_points: Some(vec![]),
            ..Default::default()
        }))
        .await
        .unwrap_err();
    assert!(err.contains("key point"), "{err}");
}

#[tokio::test]
async fn find_items_finds_a_concept_by_its_question_or_key_points_and_filters_by_kind() {
    let h = Harness::new();
    h.add_items(
        "networking",
        vec![
            concept(HANDSHAKE, &POINTS),
            basic("Port of HTTPS?", &["443"]),
        ],
    )
    .await
    .unwrap();
    let find = |p| h.find_items(p);
    let query = |q: &str| FindItemsParams {
        query: Some(q.into()),
        ..Default::default()
    };
    let kind = |k: &str| FindItemsParams {
        kind: Some(k.into()),
        ..Default::default()
    };

    for p in [query("handshake"), query("syn-ack"), kind("concept")] {
        let found = find(p).await.unwrap();
        let forms: Vec<_> = found.iter().map(|f| f.item.fields.written_form()).collect();
        assert_eq!(forms, [HANDSHAKE]);
    }
    let err = find(kind("essay")).await.unwrap_err();
    assert!(err.contains("\"concept\""), "{err}");
}

#[tokio::test]
async fn get_stats_counts_a_concept_under_kind_and_direction_concept() {
    let h = Harness::new();
    let added = h
        .add_items("networking", vec![concept(HANDSHAKE, &POINTS)])
        .await
        .unwrap();
    h.review(added[0].cards[0].id, true).await.unwrap();

    let s = h.get_stats(None, None, None).await.unwrap();

    assert_eq!(s.kinds["concept"].reviews, 1);
    assert_eq!(s.directions["concept"].reviews, 1);
}
