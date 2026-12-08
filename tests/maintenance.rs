mod common;

use chrono::Duration;
use common::{Harness, card, prompts, strings};
use fsrs_mcp::tools::{Stage, UpdateCardParams};

fn update(card_id: i64) -> UpdateCardParams {
    UpdateCardParams {
        card_id,
        prompt: None,
        answers: None,
        tags: None,
    }
}

#[tokio::test]
async fn an_update_changes_only_the_given_fields_and_keeps_scheduling() {
    let h = Harness::new();
    let ids = h
        .add_cards(
            "kanji",
            vec![card("日 (meaning)", &["sun"]), card("山", &["mountain"])],
        )
        .await
        .unwrap()
        .created;
    // Two passes put both cards 4 days out. 山 is left alone to compare against.
    for &id in &ids {
        h.review(id, true).await.unwrap();
    }
    h.advance(Duration::minutes(10));
    for &id in &ids {
        h.review(id, true).await.unwrap();
    }

    let c = h
        .update_card(UpdateCardParams {
            answers: Some(strings(&[" sun ", "day"])),
            ..update(ids[0])
        })
        .await
        .unwrap();

    assert_eq!(c.id, ids[0]);
    assert_eq!(c.deck, "kanji");
    assert_eq!(c.prompt, "日 (meaning)", "an omitted prompt is kept");
    assert_eq!(c.answers, ["sun", "day"]);
    assert!(c.tags.is_empty());
    assert_eq!(c.stage, Stage::Adept);
    let decks = h.list_decks().await.unwrap();
    assert_eq!((decks[0].total, decks[0].new, decks[0].due), (2, 0, 0));
    assert!(h.get_due(None, None, None).await.unwrap().is_empty());

    h.advance(Duration::days(4));
    let due = h.get_due(None, None, None).await.unwrap();
    assert_eq!(prompts(&due), ["日 (meaning)", "山"]);
    assert_eq!(due[0].answers, ["sun", "day"]);
    let updated = h.review(ids[0], true).await.unwrap();
    let untouched = h.review(ids[1], true).await.unwrap();
    assert_eq!(updated.interval, untouched.interval);
}

#[tokio::test]
async fn a_new_prompt_already_in_the_deck_is_refused() {
    let h = Harness::new();
    let ids = h
        .add_cards(
            "kanji",
            vec![card("山", &["mountain"]), card("川", &["river"])],
        )
        .await
        .unwrap()
        .created;

    let err = h
        .update_card(UpdateCardParams {
            prompt: Some(" 山 ".into()),
            ..update(ids[1])
        })
        .await
        .unwrap_err();
    assert!(err.contains("山"), "{err}");

    let c = h
        .update_card(UpdateCardParams {
            prompt: Some("山".into()),
            ..update(ids[0])
        })
        .await
        .expect("a card keeping its own prompt is not a clash");
    assert_eq!(c.prompt, "山");
}

#[tokio::test]
async fn an_update_rejects_an_empty_prompt_or_answers() {
    let h = Harness::new();
    let id = h
        .add_cards("kanji", vec![card("山", &["mountain"])])
        .await
        .unwrap()
        .created[0];

    let bad = [
        UpdateCardParams {
            prompt: Some("  ".into()),
            ..update(id)
        },
        UpdateCardParams {
            answers: Some(vec![]),
            ..update(id)
        },
        UpdateCardParams {
            answers: Some(strings(&["mountain", " "])),
            ..update(id)
        },
    ];
    for p in bad {
        h.update_card(p).await.unwrap_err();
    }

    let c = h.update_card(update(id)).await.unwrap();
    assert_eq!(
        (c.prompt.as_str(), c.answers),
        ("山", strings(&["mountain"]))
    );
}

#[tokio::test]
async fn unknown_card_ids_are_errors() {
    let h = Harness::new();

    let err = h.update_card(update(42)).await.unwrap_err();
    assert!(err.contains("42"), "{err}");
    let err = h.delete_card(42).await.unwrap_err();
    assert!(err.contains("42"), "{err}");
}

#[tokio::test]
async fn a_deleted_card_is_gone_from_get_due_and_list_decks() {
    let h = Harness::new();
    let ids = h
        .add_cards(
            "kanji",
            vec![card("山", &["mountain"]), card("川", &["river"])],
        )
        .await
        .unwrap()
        .created;
    h.review(ids[0], true).await.unwrap();

    h.delete_card(ids[0]).await.unwrap();

    // Past the time 山 would have been due again.
    h.advance(Duration::minutes(10));
    assert_eq!(prompts(&h.get_due(None, None, None).await.unwrap()), ["川"]);
    let decks = h.list_decks().await.unwrap();
    assert_eq!((decks[0].total, decks[0].new, decks[0].due), (1, 1, 0));
    h.delete_card(ids[0]).await.unwrap_err();

    h.delete_card(ids[1]).await.unwrap();
    assert!(h.get_due(None, None, None).await.unwrap().is_empty());
    assert!(
        h.list_decks().await.unwrap().is_empty(),
        "a deck with no cards is gone"
    );
}
