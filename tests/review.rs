mod common;

use chrono::Duration;
use common::{Harness, due, word};

/// Adds 犬 and returns its meaning Card's id.
async fn dog(h: &Harness) -> i64 {
    let added = h
        .add_items("japanese", vec![word("犬", "いぬ", &["dog"])])
        .await
        .unwrap();
    added[0].cards[0].id
}

#[tokio::test]
async fn a_pass_schedules_the_card_later_and_returns_its_item_and_answers() {
    let h = Harness::new();
    let id = dog(&h).await;

    let r = h.review(id, true).await.unwrap();

    assert_eq!(due(&r), h.now() + Duration::minutes(10));
    assert_eq!(r.interval, "10 minutes");
    assert_eq!(r.answers, ["dog"]);
    assert_eq!(r.item.fields.written_form(), "犬");
    assert!(!due_ids(&h).await.contains(&id));
    h.advance(Duration::minutes(10));
    assert!(due_ids(&h).await.contains(&id));
}

async fn due_ids(h: &Harness) -> Vec<i64> {
    h.get_due(None, Some(100))
        .await
        .unwrap()
        .iter()
        .map(|c| c.id)
        .collect()
}
