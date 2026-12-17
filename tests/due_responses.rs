mod common;

use common::{Harness, word};

/// A Harness with 食べる added. Returns its meaning Card's id.
async fn eat() -> (Harness, i64) {
    let h = Harness::new();
    let added = h
        .add_items("japanese", vec![word("食べる", "たべる", &["to eat"])])
        .await
        .unwrap();
    (h, added[0].cards[0].id)
}

/// Card `id`'s latest failed Response as `get_due` shows it, or panics if the Card isn't due.
async fn latest_failed(h: &Harness, id: i64) -> Option<String> {
    let due = h.get_due(None, Some(100)).await.unwrap();
    let card = due.into_iter().find(|c| c.id == id).expect("card is due");
    card.latest_failed_response
}

#[tokio::test]
async fn a_due_card_shows_its_latest_failed_response() {
    let (h, id) = eat().await;
    let r = h.review_responding(id, false, "to drink").await.unwrap();
    h.advance_to(&r);

    assert_eq!(latest_failed(&h, id).await.as_deref(), Some("to drink"));
}

#[tokio::test]
async fn a_later_fail_with_no_response_leaves_the_earlier_failed_response() {
    let (h, id) = eat().await;
    let r = h.review_responding(id, false, "to drink").await.unwrap();
    h.advance_to(&r);
    let r = h.review(id, false).await.unwrap();
    h.advance_to(&r);

    assert_eq!(latest_failed(&h, id).await.as_deref(), Some("to drink"));
}

#[tokio::test]
async fn the_newest_failed_response_shows() {
    let (h, id) = eat().await;
    let r = h.review_responding(id, false, "to drink").await.unwrap();
    h.advance_to(&r);
    let r = h.review_responding(id, false, "to sleep").await.unwrap();
    h.advance_to(&r);

    assert_eq!(latest_failed(&h, id).await.as_deref(), Some("to sleep"));
}

#[tokio::test]
async fn a_new_card_carries_no_failed_response() {
    let (h, id) = eat().await;

    assert_eq!(latest_failed(&h, id).await, None);
}

#[tokio::test]
async fn a_card_never_failed_with_a_response_carries_none() {
    let (h, id) = eat().await;
    let r = h.review_responding(id, true, "eat").await.unwrap();
    h.advance_to(&r);
    assert_eq!(latest_failed(&h, id).await, None);

    let r = h.review(id, false).await.unwrap();
    h.advance_to(&r);
    assert_eq!(latest_failed(&h, id).await, None);
}

#[tokio::test]
async fn a_passed_response_never_shows_as_the_failed_one() {
    let (h, id) = eat().await;
    let r = h.review_responding(id, false, "to drink").await.unwrap();
    h.advance_to(&r);
    let r = h.review_responding(id, true, "eat").await.unwrap();
    h.advance_to(&r);

    assert_eq!(latest_failed(&h, id).await.as_deref(), Some("to drink"));
}

#[tokio::test]
async fn a_sibling_cards_failed_response_never_shows_on_another_card() {
    let h = Harness::new();
    let added = h
        .add_items("japanese", vec![word("食べる", "たべる", &["to eat"])])
        .await
        .unwrap();
    h.introduce(&added[0]).await;
    let (meaning, reading) = (added[0].cards[0].id, added[0].cards[1].id);
    h.review_responding(reading, false, "たへる").await.unwrap();
    // Past the Sibling hold and both Cards' due.
    h.advance(chrono::Duration::days(30));

    assert_eq!(latest_failed(&h, meaning).await, None);
    assert_eq!(latest_failed(&h, reading).await.as_deref(), Some("たへる"));
}

#[tokio::test]
async fn an_undone_failed_review_s_response_no_longer_shows() {
    let (h, id) = eat().await;
    let r = h.review_responding(id, false, "to drink").await.unwrap();
    h.advance_to(&r);
    let undone = h.review_responding(id, false, "to sleep").await.unwrap();

    h.undo_review(undone.review_id).await.unwrap();

    assert_eq!(latest_failed(&h, id).await.as_deref(), Some("to drink"));
}
