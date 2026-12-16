mod common;

use chrono::Duration;
use common::{Harness, basic, cards, strings};
use fsrs_mcp::tools::{
    Direction::*, FieldChanges, FindItemsParams, ItemFields, NewItem, Stage, UpdateItemParams,
};

/// A Term Item with no Tags.
fn term(term: &str, meanings: &[&str]) -> NewItem {
    NewItem {
        fields: ItemFields::Term {
            term: term.into(),
            meanings: strings(meanings),
        },
        tags: vec![],
    }
}

const IDEMPOTENT: &str = "calling it twice has the same effect as once";

#[tokio::test]
async fn a_term_gets_a_meaning_card_and_a_recall_card_answered_by_its_term() {
    let h = Harness::new();

    let added = h
        .add_items("tech", vec![term("idempotent", &[IDEMPOTENT])])
        .await
        .unwrap();
    h.introduce(&added[0]).await;
    let due = h.get_due(None, None).await.unwrap();

    let directions: Vec<_> = added[0].cards.iter().map(|c| c.direction).collect();
    assert_eq!(directions, [Meaning, Recall]);
    assert_eq!(
        cards(&due),
        [("idempotent", Meaning), ("idempotent", Recall)]
    );
    assert_eq!(due[0].answers, [IDEMPOTENT]);
    assert_eq!(due[1].answers, ["idempotent"]);
}

#[tokio::test]
async fn a_term_needs_a_term_and_a_meaning_and_is_unique_in_its_deck() {
    let h = Harness::new();
    let added = h
        .add_items("tech", vec![term("mutex", &["a lock"])])
        .await
        .unwrap();
    h.add_items("other", vec![term("mutex", &["a lock"])])
        .await
        .unwrap();

    for item in [
        term(" ", &["a"]),
        term("q", &[]),
        term("q", &["a", " "]),
        term(" mutex ", &["mutual exclusion"]),
    ] {
        let err = h.add_items("tech", vec![item]).await.unwrap_err();
        assert!(err.starts_with("item 1:"), "{err}");
    }
    let err = h
        .add_items("tech", vec![term("mutex", &["x"])])
        .await
        .unwrap_err();
    assert!(err.contains(&format!("id {}", added[0].item.id)), "{err}");
}

#[tokio::test]
async fn a_new_term_is_offered_through_its_meaning_card_and_uses_one_cap_slot() {
    let h = Harness::new();
    h.set_deck_new_per_day("tech", Some(2)).await.unwrap();
    let added = h
        .add_items(
            "tech",
            vec![
                term("idempotent", &[IDEMPOTENT]),
                term("mutex", &["a lock"]),
                term("TCP", &["a transport protocol"]),
            ],
        )
        .await
        .unwrap();

    let due = h.get_due(None, None).await.unwrap();
    assert_eq!(cards(&due), [("idempotent", Meaning), ("mutex", Meaning)]);

    h.review(added[0].cards[0].id, true).await.unwrap();
    let due = h.get_due(None, None).await.unwrap();
    assert_eq!(cards(&due), [("mutex", Meaning)]);
}

#[tokio::test]
async fn after_one_card_of_a_term_is_reviewed_the_other_waits_until_the_next_day() {
    let h = Harness::new();
    let added = h
        .add_items("tech", vec![term("idempotent", &[IDEMPOTENT])])
        .await
        .unwrap();
    h.introduce(&added[0]).await;

    h.review(added[0].cards[1].id, true).await.unwrap();

    let due = h.get_due(None, None).await.unwrap();
    assert!(!cards(&due).contains(&("idempotent", Meaning)), "{due:?}");
    h.advance(Duration::days(1));
    let due = h.get_due(None, None).await.unwrap();
    assert!(cards(&due).contains(&("idempotent", Meaning)), "{due:?}");
}

#[tokio::test]
async fn an_update_changes_a_terms_term_or_meanings_and_keeps_both_cards_schedules() {
    let h = Harness::new();
    let added = h
        .add_items("tech", vec![term("idempotnet", &["same effect"])])
        .await
        .unwrap();
    h.introduce(&added[0]).await;
    h.review(added[0].cards[1].id, true).await.unwrap();
    let before: Vec<_> = h.find_items(FindItemsParams::default()).await.unwrap()[0]
        .cards
        .iter()
        .map(|c| (c.id, c.stage, c.due.clone()))
        .collect();

    let updated = h
        .update_item(UpdateItemParams {
            item_id: added[0].item.id,
            fields: FieldChanges {
                term: Some(" idempotent ".into()),
                meanings: Some(strings(&[IDEMPOTENT])),
                ..Default::default()
            },
            ..Default::default()
        })
        .await
        .unwrap();

    assert_eq!(
        updated.item.fields,
        ItemFields::Term {
            term: "idempotent".into(),
            meanings: strings(&[IDEMPOTENT]),
        }
    );
    let after: Vec<_> = updated
        .cards
        .iter()
        .map(|c| (c.id, c.stage, c.due.clone()))
        .collect();
    assert_eq!(after, before);
    assert_ne!(after[1].1, Stage::New);
}

#[tokio::test]
async fn an_update_refuses_fields_a_term_does_not_have() {
    let h = Harness::new();
    let id = h
        .add_items("tech", vec![term("mutex", &["a lock"])])
        .await
        .unwrap()[0]
        .item
        .id;

    let err = h
        .update_item(UpdateItemParams {
            item_id: id,
            fields: FieldChanges {
                written_form: Some("mutex".into()),
                ..Default::default()
            },
            ..Default::default()
        })
        .await
        .unwrap_err();

    assert_eq!(err, "a term has no written_form");
}

#[tokio::test]
async fn find_items_finds_a_term_by_its_term_or_meanings_and_filters_by_kind_term() {
    let h = Harness::new();
    h.add_items(
        "tech",
        vec![
            term("idempotent", &[IDEMPOTENT]),
            basic("What is idempotent?", &["same effect"]),
        ],
    )
    .await
    .unwrap();
    let find = |query: &str, kind: Option<&str>| FindItemsParams {
        query: Some(query.into()),
        kind: kind.map(Into::into),
        ..Default::default()
    };
    let forms = |found: Vec<fsrs_mcp::tools::ItemCards>| -> Vec<String> {
        found
            .iter()
            .map(|f| f.item.fields.written_form().to_string())
            .collect()
    };

    let by_meaning = h.find_items(find("TWICE", None)).await.unwrap();
    let by_term = h
        .find_items(find("idempotent", Some("term")))
        .await
        .unwrap();

    assert_eq!(forms(by_meaning), ["idempotent"]);
    assert_eq!(forms(by_term), ["idempotent"]);
}

#[tokio::test]
async fn get_stats_counts_a_term_under_kind_term() {
    let h = Harness::new();
    h.add_items("tech", vec![term("mutex", &["a lock"])])
        .await
        .unwrap();

    let stats = h.get_stats(None, None, None).await.unwrap();

    assert_eq!(stats.kinds["term"].stages.new, 2);
    assert_eq!(stats.directions["recall"].stages.new, 1);
}

#[tokio::test]
async fn the_unknown_kind_error_lists_term() {
    let h = Harness::new();

    let err = h
        .find_items(FindItemsParams {
            kind: Some("terms".into()),
            ..Default::default()
        })
        .await
        .unwrap_err();

    assert!(err.contains("\"term\""), "{err}");
}
