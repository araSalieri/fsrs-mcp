// Shared by every test binary; each one uses a different part of it.
#![allow(dead_code)]

use std::sync::{Arc, Mutex};

use chrono::{DateTime, Duration, TimeZone, Utc};
use chrono_tz::Tz;
use fsrs_mcp::{
    config::Config,
    store::Store,
    tools::{
        AddCardsParams, AddCardsResult, DueCard, GetDueParams, NewCard, ReviewParams, ReviewResult,
        Tools,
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
        self.tools
            .review(Parameters(ReviewParams { card_id, pass }))
            .await
            .map(|Json(r)| r)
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

pub fn card(prompt: &str, answers: &[&str]) -> NewCard {
    NewCard {
        prompt: prompt.into(),
        answers: answers.iter().map(|a| a.to_string()).collect(),
        tags: vec![],
    }
}
