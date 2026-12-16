mod common;

use common::{Harness, TempDb, cards, word};
use fsrs_mcp::{store::Store, tools::Direction::*};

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

    assert_eq!(
        cards(&due),
        [
            ("食べる", Meaning),
            ("食べる", Reading),
            ("食べる", Production)
        ]
    );
    assert_eq!(due[0].item, added[0].item);
}
