mod common;

use common::{Harness, card};
use fsrs_mcp::{store::Store, tools::DeckSummary};

#[tokio::test]
async fn added_cards_show_up_in_list_decks_as_new() {
    let h = Harness::new();

    let r = h
        .add_cards(
            "kanji",
            vec![
                card("日 (meaning)", &["sun", "day"]),
                card("日 (reading)", &["にち"]),
            ],
        )
        .await
        .unwrap();
    h.add_cards(
        "rust",
        vec![card("Keyword for an immutable binding", &["let"])],
    )
    .await
    .unwrap();

    assert_eq!(r.created.len(), 2);
    assert!(r.skipped.is_empty());
    assert_eq!(
        h.list_decks().await.unwrap(),
        vec![
            DeckSummary {
                deck: "kanji".into(),
                total: 2,
                new: 2,
                due: 0,
                new_per_day: 20,
                new_today: 2
            },
            DeckSummary {
                deck: "rust".into(),
                total: 1,
                new: 1,
                due: 0,
                new_per_day: 20,
                new_today: 1
            },
        ]
    );
}

#[tokio::test]
async fn duplicate_prompts_are_skipped_in_the_deck_and_within_one_call() {
    let h = Harness::new();
    h.add_cards("kanji", vec![card("山", &["mountain"])])
        .await
        .unwrap();

    let r = h
        .add_cards(
            "kanji",
            vec![
                card("  山 ", &["mountain"]),
                card("川", &["river"]),
                card("川  ", &["stream"]),
            ],
        )
        .await
        .unwrap();

    assert_eq!(r.created.len(), 1);
    assert_eq!(r.skipped, vec!["山", "川"]);
    assert_eq!(
        h.list_decks().await.unwrap(),
        vec![DeckSummary {
            deck: "kanji".into(),
            total: 2,
            new: 2,
            due: 0,
            new_per_day: 20,
            new_today: 2
        }]
    );
}

#[tokio::test]
async fn the_same_prompt_in_another_deck_is_not_a_duplicate() {
    let h = Harness::new();
    h.add_cards("kanji", vec![card("日", &["sun"])])
        .await
        .unwrap();

    let r = h
        .add_cards("kanji-2", vec![card("日", &["day"])])
        .await
        .unwrap();

    assert_eq!(r.created.len(), 1);
    assert!(r.skipped.is_empty());
}

#[tokio::test]
async fn an_empty_deck_name_rejects_the_call() {
    let h = Harness::new();

    let err = h
        .add_cards("  ", vec![card("日", &["sun"])])
        .await
        .unwrap_err();

    assert!(err.contains("deck"), "{err}");
    assert!(h.list_decks().await.unwrap().is_empty());
}

#[tokio::test]
async fn an_invalid_card_rejects_the_whole_call_and_is_named() {
    let bad_cards = [
        card("  ", &["x"]),
        card("川", &[]),
        card("川", &["river", " "]),
    ];
    for bad in bad_cards {
        let h = Harness::new();

        let err = h
            .add_cards("kanji", vec![card("山", &["mountain"]), bad])
            .await
            .unwrap_err();

        assert!(err.contains("card 2"), "{err}");
        assert!(
            h.list_decks().await.unwrap().is_empty(),
            "nothing is added when a card is invalid"
        );
    }
}

#[tokio::test]
async fn cards_survive_closing_and_reopening_the_database() {
    let path = std::env::temp_dir().join(format!("fsrs-mcp-persistence-{}.db", std::process::id()));
    let remove = || {
        for ext in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{ext}", path.display()));
        }
    };
    remove();

    let h = Harness::with_store(Store::open(&path).unwrap());
    h.add_cards("kanji", vec![card("日", &["sun"])])
        .await
        .unwrap();
    drop(h);
    let h = Harness::with_store(Store::open(&path).unwrap());

    assert_eq!(
        h.list_decks().await.unwrap(),
        vec![DeckSummary {
            deck: "kanji".into(),
            total: 1,
            new: 1,
            due: 0,
            new_per_day: 20,
            new_today: 1
        }]
    );
    let r = h
        .add_cards("kanji", vec![card("日", &["sun"])])
        .await
        .unwrap();
    assert_eq!(
        r.skipped,
        vec!["日"],
        "the reopened store still knows the prompt"
    );
    drop(h);
    remove();
}
