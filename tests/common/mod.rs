// Shared by every test binary; each one uses a different part of it.
#![allow(dead_code)]

use std::sync::{Arc, Mutex};

use chrono::{DateTime, Duration, TimeZone, Utc};
use fsrs_mcp::{
    store::Store,
    tools::{AddCardsParams, AddCardsResult, NewCard, Tools},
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
        let now = Arc::new(Mutex::new(
            Utc.with_ymd_and_hms(2026, 1, 1, 12, 0, 0).unwrap(),
        ));
        let clock = now.clone();
        let tools = Tools::new(store, Arc::new(move || *clock.lock().unwrap()));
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
}

pub fn card(prompt: &str, answers: &[&str]) -> NewCard {
    NewCard {
        prompt: prompt.into(),
        answers: answers.iter().map(|a| a.to_string()).collect(),
        tags: vec![],
    }
}
