use std::sync::Arc;

use chrono::{DateTime, Utc};
use rmcp::{
    Json, ServerHandler, handler::server::wrapper::Parameters, tool, tool_handler, tool_router,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::store::Store;

pub type Clock = Arc<dyn Fn() -> DateTime<Utc> + Send + Sync>;

const ADD_CARDS: &str = "Add flashcards to a deck (the deck is created if new). \
Write short-answer cards: a prompt with one clear answer of a word or short phrase, never open-ended questions. \
List every accepted answer, e.g. synonyms like \"sun\" and \"day\". \
For kanji and vocab, make separate cards for meaning and for reading, e.g. \"日 (meaning)\" -> \"sun\" and \"日 (reading)\" -> \"にち\", with readings in kana. \
A card whose prompt is already in the deck, or repeats an earlier card in the same call, is skipped and listed in `skipped`. \
If any card is invalid (empty prompt, no answers, an empty answer) nothing is added and the error names the card.";

#[derive(Debug, Deserialize, JsonSchema)]
pub struct NewCard {
    /// What the learner is shown, e.g. "日 (meaning)".
    pub prompt: String,
    /// Every accepted answer. At least one, none empty.
    pub answers: Vec<String>,
    /// Optional labels for studying a slice of the deck, e.g. "n5".
    #[serde(default)]
    pub tags: Vec<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct AddCardsParams {
    /// Deck name, e.g. "japanese-kanji".
    pub deck: String,
    pub cards: Vec<NewCard>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct AddCardsResult {
    /// Ids of the cards created.
    pub created: Vec<i64>,
    /// Prompts skipped as duplicates.
    pub skipped: Vec<String>,
}

#[derive(Debug, PartialEq, Serialize, JsonSchema)]
pub struct DeckSummary {
    pub deck: String,
    pub total: i64,
    pub new: i64,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct Decks {
    pub decks: Vec<DeckSummary>,
}

/// The MCP tool handler. `clock` gives "now", so tests can control time.
#[derive(Clone)]
pub struct Tools {
    store: Arc<Store>,
    clock: Clock,
}

#[tool_router]
impl Tools {
    pub fn new(store: Store, clock: Clock) -> Self {
        Self {
            store: Arc::new(store),
            clock,
        }
    }

    #[tool(description = ADD_CARDS, annotations(destructive_hint = false))]
    pub async fn add_cards(
        &self,
        Parameters(mut p): Parameters<AddCardsParams>,
    ) -> Result<Json<AddCardsResult>, String> {
        p.deck = p.deck.trim().to_string();
        if p.deck.is_empty() {
            return Err("deck must not be empty".into());
        }
        for (i, c) in (1..).zip(&mut p.cards) {
            c.prompt = c.prompt.trim().to_string();
            if c.prompt.is_empty() {
                return Err(format!("card {i}: prompt must not be empty"));
            }
            for a in &mut c.answers {
                *a = a.trim().to_string();
            }
            if c.answers.is_empty() || c.answers.iter().any(String::is_empty) {
                return Err(format!(
                    "card {i} ({:?}): needs at least one answer, and no answer may be empty",
                    c.prompt
                ));
            }
        }
        let now = (self.clock)();
        self.store
            .add_cards(&p.deck, &p.cards, now)
            .map(Json)
            .map_err(|e| e.to_string())
    }

    #[tool(
        description = "List every deck with its total card count and how many cards are still new (never reviewed).",
        annotations(read_only_hint = true)
    )]
    pub async fn list_decks(&self) -> Result<Json<Decks>, String> {
        let decks = self.store.list_decks().map_err(|e| e.to_string())?;
        Ok(Json(Decks { decks }))
    }
}

#[tool_handler(name = "fsrs-mcp")]
impl ServerHandler for Tools {}
