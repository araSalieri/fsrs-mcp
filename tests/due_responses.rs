mod common;

use common::{eat, latest_failed};

#[tokio::test]
async fn a_due_card_shows_its_latest_failed_response() {
    let (h, item) = eat().await;
    let id = item.cards[0].id;
    let r = h.review_responding(id, false, "to drink").await.unwrap();
    h.advance_to(&r);

    assert_eq!(latest_failed(&h, id).await.as_deref(), Some("to drink"));
}

#[tokio::test]
async fn a_later_fail_with_no_response_leaves_the_earlier_failed_response() {
    let (h, item) = eat().await;
    let id = item.cards[0].id;
    let r = h.review_responding(id, false, "to drink").await.unwrap();
    h.advance_to(&r);
    let r = h.review(id, false).await.unwrap();
    h.advance_to(&r);

    assert_eq!(latest_failed(&h, id).await.as_deref(), Some("to drink"));
}

#[tokio::test]
async fn the_newest_failed_response_shows() {
    let (h, item) = eat().await;
    let id = item.cards[0].id;
    let r = h.review_responding(id, false, "to drink").await.unwrap();
    h.advance_to(&r);
    let r = h.review_responding(id, false, "to sleep").await.unwrap();
    h.advance_to(&r);

    assert_eq!(latest_failed(&h, id).await.as_deref(), Some("to sleep"));
}

#[tokio::test]
async fn a_new_card_carries_no_failed_response() {
    let (h, item) = eat().await;
    let id = item.cards[0].id;

    assert_eq!(latest_failed(&h, id).await, None);
}

#[tokio::test]
async fn a_card_never_failed_with_a_response_carries_none() {
    let (h, item) = eat().await;
    let id = item.cards[0].id;
    let r = h.review_responding(id, true, "eat").await.unwrap();
    h.advance_to(&r);
    assert_eq!(latest_failed(&h, id).await, None);

    let r = h.review(id, false).await.unwrap();
    h.advance_to(&r);
    assert_eq!(latest_failed(&h, id).await, None);
}

#[tokio::test]
async fn a_passed_response_never_shows_as_the_failed_one() {
    let (h, item) = eat().await;
    let id = item.cards[0].id;
    let r = h.review_responding(id, false, "to drink").await.unwrap();
    h.advance_to(&r);
    let r = h.review_responding(id, true, "eat").await.unwrap();
    h.advance_to(&r);

    assert_eq!(latest_failed(&h, id).await.as_deref(), Some("to drink"));
}

#[tokio::test]
async fn a_sibling_cards_failed_response_never_shows_on_another_card() {
    let (h, item) = eat().await;
    h.introduce(&item).await;
    let (meaning, reading) = (item.cards[0].id, item.cards[1].id);
    h.review_responding(reading, false, "たへる").await.unwrap();
    // Past the Sibling hold and both Cards' due.
    h.advance(chrono::Duration::days(30));

    assert_eq!(latest_failed(&h, meaning).await, None);
    assert_eq!(latest_failed(&h, reading).await.as_deref(), Some("たへる"));
}

#[tokio::test]
async fn undoing_a_failed_review_brings_back_the_earlier_failed_response() {
    let (h, item) = eat().await;
    let id = item.cards[0].id;
    let r = h.review_responding(id, false, "to drink").await.unwrap();
    h.advance_to(&r);
    let undone = h.review_responding(id, false, "to sleep").await.unwrap();

    h.undo_review(undone.review_id).await.unwrap();

    assert_eq!(latest_failed(&h, id).await.as_deref(), Some("to drink"));
}
