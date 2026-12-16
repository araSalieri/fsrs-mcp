mod common;

use common::{Harness, TempDb, cards, word};
use fsrs_mcp::{
    store::Store,
    tools::{Direction::*, FindItemsParams},
};

#[tokio::test]
async fn items_and_cards_survive_reopening_the_database() {
    let db = TempDb::new("persistence");
    let added = Harness::with_store(Store::open(&db.0).unwrap())
        .add_items("japanese", vec![word("食べる", "たべる", &["to eat"])])
        .await
        .unwrap();

    let due = Harness::with_store(Store::open(&db.0).unwrap())
        .get_due(None, None)
        .await
        .unwrap();

    assert_eq!(cards(&due), [("食べる", Meaning)]);
    assert_eq!(due[0].item, added[0].item);
}

#[tokio::test]
async fn a_reviews_schedule_and_stats_survive_reopening_the_database() {
    let db = TempDb::new("persistence-review");
    let h = Harness::with_store(Store::open(&db.0).unwrap());
    let added = h
        .add_items("japanese", vec![word("ねこ", "", &["cat"])])
        .await
        .unwrap();
    let reviewed = h.review(added[0].cards[0].id, true).await.unwrap();
    drop(h);

    let h = Harness::with_store(Store::open(&db.0).unwrap());
    let found = h
        .find_items(FindItemsParams {
            query: None,
            deck: None,
            kind: None,
            tag: None,
            suspended: None,
            limit: None,
        })
        .await
        .unwrap();
    let card = &found[0].cards[0];
    assert_eq!(
        (card.stage, card.due.as_deref()),
        (reviewed.stage, Some(reviewed.due.as_str()))
    );
    let stats = h.get_stats(None, None, None).await.unwrap();
    assert_eq!((stats.total.reviews, stats.total.stages.beginner), (1, 1));
}
