// Shared by every test binary; each one uses a different part of it.
#![allow(dead_code)]

use std::sync::{Arc, Mutex};

use chrono::{DateTime, Duration, TimeZone, Utc};
use chrono_tz::Tz;
use fsrs_mcp::{
    config::Config,
    store::Store,
    tools::{
        AddCardsParams, AddCardsResult, Card, DeckCap, DeckSummary, DeleteCardParams, GetDueParams,
        GetStatsParams, NewCard, ReviewParams, ReviewResult, SetDeckNewPerDayParams, StatsResult,
        Tools, UpdateCardParams,
    },
};
use rmcp::{Json, handler::server::wrapper::Parameters};

/// When review result `r` says the card is next due.
pub fn due(r: &ReviewResult) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(&r.due).unwrap().into()
}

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

    pub async fn add_cards(
        &self,
        deck: &str,
        cards: Vec<NewCard>,
    ) -> Result<AddCardsResult, String> {
        let params = AddCardsParams {
            deck: deck.into(),
            cards,
        };
        self.tools
            .add_cards(Parameters(params))
            .await
            .map(|Json(r)| r)
    }

    pub async fn get_due(
        &self,
        deck: Option<&str>,
        tag: Option<&str>,
        limit: Option<u32>,
    ) -> Result<Vec<Card>, String> {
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
        self.tools
            .review(Parameters(ReviewParams { card_id, pass }))
            .await
            .map(|Json(r)| r)
    }

    pub async fn update_card(&self, p: UpdateCardParams) -> Result<Card, String> {
        self.tools.update_card(Parameters(p)).await.map(|Json(c)| c)
    }

    pub async fn delete_card(&self, card_id: i64) -> Result<String, String> {
        self.tools
            .delete_card(Parameters(DeleteCardParams { card_id }))
            .await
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

pub fn card(prompt: &str, answers: &[&str]) -> NewCard {
    NewCard {
        prompt: prompt.into(),
        answers: strings(answers),
        tags: vec![],
    }
}

pub fn strings(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

pub fn prompts(cards: &[Card]) -> Vec<&str> {
    cards.iter().map(|c| c.prompt.as_str()).collect()
}
