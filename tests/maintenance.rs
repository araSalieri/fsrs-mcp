mod common;

use std::path::PathBuf;

use common::{Harness, card};
use fsrs_mcp::{
    store::Store,
    tools::{Card, DeleteCardParams, UpdateCardParams},
};
use rmcp::{Json, handler::server::wrapper::Parameters};
use rusqlite::Connection;

/// A file-backed store, so the test can open a second connection to set up and read
/// FSRS state that no tool exposes yet. Files are removed on drop.
struct TempDb(PathBuf);

impl TempDb {
    fn new(name: &str) -> Self {
        let db =
            Self(std::env::temp_dir().join(format!("fsrs-mcp-{name}-{}.db", std::process::id())));
        db.remove();
        db
    }

    fn harness(&self) -> Harness {
        Harness::with_store(Store::open(&self.0).unwrap())
    }

    fn conn(&self) -> Connection {
        Connection::open(&self.0).unwrap()
    }

    fn remove(&self) {
        for ext in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{ext}", self.0.display()));
        }
    }
}

impl Drop for TempDb {
    fn drop(&mut self) {
        self.remove();
    }
}

type Scheduling = (i64, f64, f64, i64, i64, i64, i64, i64, i64);

fn scheduling(conn: &Connection, id: i64) -> Scheduling {
    conn.query_row(
        "SELECT due, stability, difficulty, elapsed_days, scheduled_days, reps, lapses, state, last_review
         FROM cards WHERE id = ?1",
        [id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?, r.get(7)?, r.get(8)?)),
    )
    .unwrap()
}

async fn update_card(h: &Harness, p: UpdateCardParams) -> Result<Card, String> {
    h.tools.update_card(Parameters(p)).await.map(|Json(c)| c)
}

async fn delete_card(h: &Harness, card_id: i64) -> Result<String, String> {
    h.tools.delete_card(Parameters(DeleteCardParams { card_id })).await
}

fn update(card_id: i64) -> UpdateCardParams {
    UpdateCardParams {
        card_id,
        prompt: None,
        answers: None,
        tags: None,
    }
}

fn strings(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

#[tokio::test]
async fn an_update_changes_only_the_given_fields_and_keeps_scheduling() {
    let db = TempDb::new("update-keeps");
    let h = db.harness();
    let id = h
        .add_cards("kanji", vec![card("日 (meaning)", &["sun"])])
        .await
        .unwrap()
        .created[0];
    // A card that has been reviewed: due in 3 days, in Review state (2).
    db.conn()
        .execute(
            "UPDATE cards SET due = due + 259200, stability = 3.2, difficulty = 5.1,
             scheduled_days = 3, reps = 2, lapses = 1, state = 2, last_review = due
             WHERE id = ?1",
            [id],
        )
        .unwrap();
    let before = scheduling(&db.conn(), id);

    let c = update_card(
        &h,
        UpdateCardParams {
            answers: Some(strings(&[" sun ", "day"])),
            ..update(id)
        },
    )
    .await
    .unwrap();

    assert_eq!(c.id, id);
    assert_eq!(c.deck, "kanji");
    assert_eq!(c.prompt, "日 (meaning)", "an omitted prompt is kept");
    assert_eq!(c.answers, ["sun", "day"]);
    assert!(c.tags.is_empty());
    assert_eq!(scheduling(&db.conn(), id), before);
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

    let err = update_card(
        &h,
        UpdateCardParams {
            prompt: Some(" 山 ".into()),
            ..update(ids[1])
        },
    )
    .await
    .unwrap_err();
    assert!(err.contains("山"), "{err}");

    let c = update_card(
        &h,
        UpdateCardParams {
            prompt: Some("山".into()),
            ..update(ids[0])
        },
    )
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
        update_card(&h, p).await.unwrap_err();
    }

    let c = update_card(&h, update(id)).await.unwrap();
    assert_eq!(
        (c.prompt.as_str(), c.answers),
        ("山", strings(&["mountain"]))
    );
}

#[tokio::test]
async fn unknown_card_ids_are_errors() {
    let h = Harness::new();

    let err = update_card(&h, update(42)).await.unwrap_err();
    assert!(err.contains("42"), "{err}");
    let err = delete_card(&h, 42).await.unwrap_err();
    assert!(err.contains("42"), "{err}");
}

#[tokio::test]
async fn a_deleted_card_and_its_review_log_are_gone() {
    let db = TempDb::new("delete");
    let h = db.harness();
    let ids = h
        .add_cards(
            "kanji",
            vec![card("山", &["mountain"]), card("川", &["river"])],
        )
        .await
        .unwrap()
        .created;
    // No review tool on this branch yet, so log a review by hand.
    db.conn()
        .execute(
            "INSERT INTO review_log (card_id, rating, state, elapsed_days, scheduled_days, reviewed_at)
             VALUES (?1, 3, 0, 0, 0, 0)",
            [ids[0]],
        )
        .unwrap();

    delete_card(&h, ids[0]).await.unwrap();

    let Json(r) = h.tools.list_decks().await.unwrap();
    assert_eq!((r.decks[0].total, r.decks[0].new), (1, 1));
    let logged: i64 = db
        .conn()
        .query_row("SELECT COUNT(*) FROM review_log", [], |r| r.get(0))
        .unwrap();
    assert_eq!(logged, 0);
    delete_card(&h, ids[0]).await.unwrap_err();

    delete_card(&h, ids[1]).await.unwrap();
    let Json(r) = h.tools.list_decks().await.unwrap();
    assert!(r.decks.is_empty(), "a deck with no cards is gone");
}
