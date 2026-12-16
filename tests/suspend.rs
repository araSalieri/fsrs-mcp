mod common;

use chrono::Duration;
use common::{Harness, cards, config, word};
use fsrs_mcp::tools::{Direction::*, FieldChanges, FindItemsParams, UpdateItemParams};
use fsrs_mcp::{config::Config, store::Store};

/// An update of Item `item_id` that only suspends or resumes it.
fn suspend(item_id: i64, suspended: bool) -> UpdateItemParams {
    UpdateItemParams {
        item_id,
        fields: FieldChanges::default(),
        tags: None,
        suspended: Some(suspended),
    }
}

/// Every Item, only Suspended Items or only active ones.
fn find(suspended: Option<bool>) -> FindItemsParams {
    FindItemsParams {
        query: None,
        deck: None,
        kind: None,
        tag: None,
        suspended,
        limit: None,
    }
}

#[tokio::test]
async fn a_suspended_items_cards_are_never_offered_until_it_is_resumed() {
    let h = Harness::new();
    let added = h
        .add_items(
            "japanese",
            vec![word("犬", "いぬ", &["dog"]), word("ねこ", "", &["cat"])],
        )
        .await
        .unwrap();
    h.introduce(&added[0]).await;

    let updated = h
        .update_item(suspend(added[0].item.id, true))
        .await
        .unwrap();
    h.update_item(suspend(added[1].item.id, true))
        .await
        .unwrap();

    assert!(updated.suspended);
    assert!(h.get_due(None, None).await.unwrap().is_empty());

    let updated = h
        .update_item(suspend(added[0].item.id, false))
        .await
        .unwrap();
    assert!(!updated.suspended);
    assert_eq!(
        cards(&h.get_due(None, None).await.unwrap()),
        [("犬", Meaning), ("犬", Reading), ("犬", Production)]
    );
}

#[tokio::test]
async fn find_items_shows_the_suspended_flag_and_filters_by_it() {
    let h = Harness::new();
    let added = h
        .add_items(
            "japanese",
            vec![word("犬", "いぬ", &["dog"]), word("ねこ", "", &["cat"])],
        )
        .await
        .unwrap();
    h.update_item(suspend(added[1].item.id, true))
        .await
        .unwrap();

    let flags = |found: Vec<fsrs_mcp::tools::ItemCards>| {
        found
            .iter()
            .map(|f| (f.item.fields.written_form().to_string(), f.suspended))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        flags(h.find_items(find(None)).await.unwrap()),
        [("犬".into(), false), ("ねこ".into(), true)]
    );
    assert_eq!(
        flags(h.find_items(find(Some(true))).await.unwrap()),
        [("ねこ".into(), true)]
    );
    assert_eq!(
        flags(h.find_items(find(Some(false))).await.unwrap()),
        [("犬".into(), false)]
    );
}

#[tokio::test]
async fn a_suspended_new_item_takes_no_cap_slot() {
    let h = Harness::with(
        Store::open_in_memory().unwrap(),
        Config {
            new_per_day: 1,
            ..config()
        },
    );
    let added = h
        .add_items(
            "japanese",
            vec![word("犬", "いぬ", &["dog"]), word("ねこ", "", &["cat"])],
        )
        .await
        .unwrap();

    h.update_item(suspend(added[0].item.id, true))
        .await
        .unwrap();

    assert_eq!(
        cards(&h.get_due(None, None).await.unwrap()),
        [("ねこ", Meaning)]
    );
}

#[tokio::test]
async fn resuming_offers_cards_that_fell_due_at_once_and_keeps_the_others_due_dates() {
    let h = Harness::new();
    let added = h
        .add_items("japanese", vec![word("犬", "いぬ", &["dog"])])
        .await
        .unwrap();
    let [meaning, _, production] = [0, 1, 2].map(|i| added[0].cards[i].id);
    h.introduce(&added[0]).await;
    let passed = h.review(meaning, true).await.unwrap();
    let failed = h.review(production, false).await.unwrap();
    let id = added[0].item.id;
    h.update_item(suspend(id, true)).await.unwrap();

    h.advance(Duration::days(1));
    assert!(common::due(&failed) < h.now() && h.now() < common::due(&passed));
    let resumed = h.update_item(suspend(id, false)).await.unwrap();

    assert_eq!(
        cards(&h.get_due(None, None).await.unwrap()),
        [("犬", Production), ("犬", Reading)]
    );
    let dues: Vec<_> = resumed.cards.iter().map(|c| c.due.clone()).collect();
    assert_eq!(dues, [Some(passed.due), None, Some(failed.due)]);
}

#[tokio::test]
async fn changing_a_suspended_items_fields_or_tags_keeps_it_suspended() {
    let h = Harness::new();
    let added = h
        .add_items("japanese", vec![word("ねこ", "", &["cat"])])
        .await
        .unwrap();
    let id = added[0].item.id;
    h.update_item(suspend(id, true)).await.unwrap();

    let updated = h
        .update_item(UpdateItemParams {
            fields: FieldChanges {
                meanings: Some(common::strings(&["cat", "kitty"])),
                ..Default::default()
            },
            tags: Some(common::strings(&["animals"])),
            suspended: None,
            ..suspend(id, true)
        })
        .await
        .unwrap();

    assert!(updated.suspended);
    assert!(h.get_due(None, None).await.unwrap().is_empty());
}

#[tokio::test]
async fn a_suspended_item_can_be_deleted() {
    let h = Harness::new();
    let added = h
        .add_items("japanese", vec![word("ねこ", "", &["cat"])])
        .await
        .unwrap();
    let id = added[0].item.id;
    h.update_item(suspend(id, true)).await.unwrap();

    h.delete_item(id).await.unwrap();

    assert!(h.find_items(find(None)).await.unwrap().is_empty());
}
