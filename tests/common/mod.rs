// Shared by every test binary; each one uses a different part of it.
#![allow(dead_code)]

use std::sync::{Arc, Mutex};

use chrono::{DateTime, Duration, TimeZone, Utc};
use chrono_tz::Tz;
use fsrs_mcp::{
    config::Config,
    store::{MIGRATIONS, Store},
    tools::{
        AddItemsParams, AddedItem, DeckCap, DeckSummary, DeleteItemParams, Direction, DueCard,
        FindItemsParams, GetDueParams, GetStatsParams, ItemCards, ItemFields, NewItem,
        ReviewParams, ReviewResult, SetDeckNewPerDayParams, StatsResult, Tools, UndoResult,
        UndoReviewParams, UpdateItemParams,
    },
};
use rmcp::{Json, handler::server::wrapper::Parameters};

/// Tools over an in-memory store, with a clock the test controls.
pub struct Harness {
    pub tools: Tools,
    now: Arc<Mutex<DateTime<Utc>>>,
}

impl Harness {
    pub fn new() -> Self {
        Self::with_store(Store::open_in_memory().unwrap())
    }

    pub fn with_store(store: Store) -> Self {
        Self::with(store, config())
    }

    pub fn with(store: Store, config: Config) -> Self {
        let now = Arc::new(Mutex::new(
            Utc.with_ymd_and_hms(2026, 1, 1, 12, 0, 0).unwrap(),
        ));
        let clock = now.clone();
        let tools = Tools::new(store, Arc::new(move || *clock.lock().unwrap()), config);
        Self { tools, now }
    }

    pub fn now(&self) -> DateTime<Utc> {
        *self.now.lock().unwrap()
    }

    pub fn advance(&self, by: Duration) {
        *self.now.lock().unwrap() += by;
    }

    pub async fn add_items(
        &self,
        deck: &str,
        items: Vec<NewItem>,
    ) -> Result<Vec<AddedItem>, String> {
        let params = AddItemsParams {
            deck: deck.into(),
            items,
        };
        self.tools
            .add_items(Parameters(params))
            .await
            .map(|Json(r)| r.items)
    }

    pub async fn get_due(
        &self,
        deck: Option<&str>,
        limit: Option<u32>,
    ) -> Result<Vec<DueCard>, String> {
        self.get_due_filtered(deck, None, limit).await
    }

    /// Due Cards with this Tag, optionally only in `deck`.
    pub async fn get_due_tagged(
        &self,
        deck: Option<&str>,
        tag: &str,
    ) -> Result<Vec<DueCard>, String> {
        self.get_due_filtered(deck, Some(tag), None).await
    }

    async fn get_due_filtered(
        &self,
        deck: Option<&str>,
        tag: Option<&str>,
        limit: Option<u32>,
    ) -> Result<Vec<DueCard>, String> {
        let params = GetDueParams {
            deck: deck.map(Into::into),
            tag: tag.map(Into::into),
            limit,
        };
        self.tools
            .get_due(Parameters(params))
            .await
            .map(|Json(r)| r.cards)
    }
    pub async fn review(&self, card_id: i64, pass: bool) -> Result<ReviewResult, String> {
        self.review_params(ReviewParams {
            card_id,
            pass,
            response: None,
        })
        .await
    }

    /// Reviews with what the learner typed as the Response.
    pub async fn review_responding(
        &self,
        card_id: i64,
        pass: bool,
        response: &str,
    ) -> Result<ReviewResult, String> {
        self.review_params(ReviewParams {
            card_id,
            pass,
            response: Some(response.into()),
        })
        .await
    }

    async fn review_params(&self, p: ReviewParams) -> Result<ReviewResult, String> {
        self.tools.review(Parameters(p)).await.map(|Json(r)| r)
    }

    pub async fn undo_review(&self, review_id: i64) -> Result<UndoResult, String> {
        self.tools
            .undo_review(Parameters(UndoReviewParams { review_id }))
            .await
            .map(|Json(r)| r)
    }

    pub async fn set_deck_new_per_day(
        &self,
        deck: &str,
        new_per_day: Option<i64>,
    ) -> Result<DeckCap, String> {
        let params = SetDeckNewPerDayParams {
            deck: deck.into(),
            new_per_day,
        };
        self.tools
            .set_deck_new_per_day(Parameters(params))
            .await
            .map(|Json(r)| r)
    }

    pub async fn get_stats(
        &self,
        days: Option<i64>,
        deck: Option<&str>,
        tag: Option<&str>,
    ) -> Result<StatsResult, String> {
        let params = GetStatsParams {
            days,
            deck: deck.map(Into::into),
            tag: tag.map(Into::into),
        };
        self.tools
            .get_stats(Parameters(params))
            .await
            .map(|Json(r)| r)
    }

    pub async fn list_decks(&self) -> Result<Vec<DeckSummary>, String> {
        self.tools.list_decks().await.map(|Json(r)| r.decks)
    }

    /// Passes an Item's first Card and moves a day on, so its other Cards come.
    pub async fn introduce(&self, item: &AddedItem) {
        self.review(item.cards[0].id, true).await.unwrap();
        self.advance(Duration::days(1));
    }

    /// Moves the clock to when a reviewed Card is next due.
    pub fn advance_to(&self, r: &ReviewResult) {
        *self.now.lock().unwrap() = due(r);
    }

    pub async fn find_items(&self, p: FindItemsParams) -> Result<Vec<ItemCards>, String> {
        self.tools
            .find_items(Parameters(p))
            .await
            .map(|Json(r)| r.items)
    }

    pub async fn update_item(&self, p: UpdateItemParams) -> Result<ItemCards, String> {
        self.tools.update_item(Parameters(p)).await.map(|Json(r)| r)
    }

    pub async fn delete_item(&self, item_id: i64) -> Result<String, String> {
        self.tools
            .delete_item(Parameters(DeleteItemParams { item_id }))
            .await
    }
}

/// When a reviewed Card is next due.
pub fn due(r: &ReviewResult) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(&r.due).unwrap().into()
}

/// The defaults `Config::from_env` would give, with a test token.
pub fn config() -> Config {
    Config {
        token: "test".into(),
        desired_retention: 0.9,
        new_per_day: 20,
        tz: Tz::UTC,
        db_path: ":memory:".into(),
        listen_addr: "127.0.0.1:0".into(),
    }
}

/// A database file path in the temp dir, unique per name and process. Its files are removed on creation and on drop, even if the test panics.
pub struct TempDb(pub std::path::PathBuf);

impl TempDb {
    pub fn new(name: &str) -> Self {
        let db =
            Self(std::env::temp_dir().join(format!("fsrs-mcp-{name}-{}.db", std::process::id())));
        db.remove();
        db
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

/// Builds the database at `db` as it was before Responses, with a Basic Item (id 1) "Capital of France?", then runs `seed` to add its Cards and Reviews.
pub fn before_responses(db: &TempDb, seed: &str) {
    let old = rusqlite::Connection::open(&db.0).unwrap();
    for sql in &MIGRATIONS[..4] {
        old.execute_batch(sql).unwrap();
    }
    old.execute_batch(
        r#"PRAGMA user_version = 4;
        INSERT INTO items (id, deck, kind, written_form, fields, tags, created_at)
        VALUES (1, 'trivia', 'basic', 'Capital of France?',
                '{"kind":"basic","prompt":"Capital of France?","answers":["Paris"]}', '[]', 1764547200);"#,
    )
    .unwrap();
    old.execute_batch(seed).unwrap();
}

/// A Harness with 食べる added, and the added Item. Its first Card is the meaning Card.
pub async fn eat() -> (Harness, AddedItem) {
    let h = Harness::new();
    let mut added = h
        .add_items("japanese", vec![word("食べる", "たべる", &["to eat"])])
        .await
        .unwrap();
    (h, added.remove(0))
}

/// Card `id`'s latest failed Response as `get_due` shows it, or panics if the Card isn't due.
pub async fn latest_failed(h: &Harness, id: i64) -> Option<String> {
    let due = h.get_due(None, Some(100)).await.unwrap();
    let card = due.into_iter().find(|c| c.id == id).expect("card is due");
    card.latest_failed_response
}

/// A Word Item with no Tags. An empty `reading` leaves it out.
pub fn word(written_form: &str, reading: &str, meanings: &[&str]) -> NewItem {
    NewItem {
        fields: ItemFields::Word {
            written_form: written_form.into(),
            reading: (!reading.is_empty()).then(|| reading.into()),
            meanings: strings(meanings),
        },
        tags: vec![],
    }
}

pub fn strings(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

/// Each due Card as its Item's Written Form and its direction.
pub fn cards(due: &[DueCard]) -> Vec<(&str, Direction)> {
    due.iter()
        .map(|c| (c.item.fields.written_form(), c.direction))
        .collect()
}

/// A Kanji Item with no Tags.
pub fn kanji(written_form: &str, on: &[&str], kun: &[&str], meanings: &[&str]) -> NewItem {
    NewItem {
        fields: ItemFields::Kanji {
            written_form: written_form.into(),
            meanings: strings(meanings),
            on_readings: strings(on),
            kun_readings: strings(kun),
        },
        tags: vec![],
    }
}

/// A Phrase Item with no Tags. An empty `reading` leaves it out.
pub fn phrase(written_form: &str, reading: &str, meanings: &[&str]) -> NewItem {
    NewItem {
        fields: ItemFields::Phrase {
            written_form: written_form.into(),
            reading: (!reading.is_empty()).then(|| reading.into()),
            meanings: strings(meanings),
        },
        tags: vec![],
    }
}

/// A Basic Item with no Tags.
pub fn basic(prompt: &str, answers: &[&str]) -> NewItem {
    NewItem {
        fields: ItemFields::Basic {
            prompt: prompt.into(),
            answers: strings(answers),
        },
        tags: vec![],
    }
}

/// A Term Item with no Tags.
pub fn term(term: &str, meanings: &[&str]) -> NewItem {
    NewItem {
        fields: ItemFields::Term {
            term: term.into(),
            meanings: strings(meanings),
        },
        tags: vec![],
    }
}

/// A Concept Item with no Tags.
pub fn concept(question: &str, key_points: &[&str]) -> NewItem {
    NewItem {
        fields: ItemFields::Concept {
            question: question.into(),
            key_points: strings(key_points),
        },
        tags: vec![],
    }
}

/// Each found Item's Written Form, term, question or prompt.
pub fn forms(found: &[ItemCards]) -> Vec<&str> {
    found.iter().map(|f| f.item.fields.written_form()).collect()
}
