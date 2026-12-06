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

#[derive(Debug, Deserialize, JsonSchema)]
pub struct UpdateCardParams {
    pub card_id: i64,
    /// New prompt. Omit to keep the current one.
    pub prompt: Option<String>,
    /// New full list of accepted answers. Omit to keep the current ones.
    pub answers: Option<Vec<String>>,
    /// New full list of tags. Omit to keep the current ones.
    pub tags: Option<Vec<String>>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct CardId {
    pub card_id: i64,
}

/// A card's content, without its schedule.
#[derive(Debug, Serialize, JsonSchema)]
pub struct Card {
    pub id: i64,
    pub deck: String,
    pub prompt: String,
    pub answers: Vec<String>,
    pub tags: Vec<String>,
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
            clean_prompt(&mut c.prompt).map_err(|e| format!("card {i}: {e}"))?;
            clean_answers(&mut c.answers).map_err(|e| format!("card {i} ({:?}): {e}", c.prompt))?;
        }
        let now = (self.clock)();
        self.store
            .add_cards(&p.deck, &p.cards, now)
            .map(Json)
            .map_err(|e| e.to_string())
    }

    #[tool(
        description = "Fix a card's prompt, answers or tags. Only the fields given change, and the card keeps its review schedule and history. \
A new prompt must not already be used by another card in the same deck.",
        annotations(destructive_hint = false)
    )]
    pub async fn update_card(
        &self,
        Parameters(mut p): Parameters<UpdateCardParams>,
    ) -> Result<Json<Card>, String> {
        if let Some(prompt) = &mut p.prompt {
            clean_prompt(prompt)?;
        }
        if let Some(answers) = &mut p.answers {
            clean_answers(answers)?;
        }
        let id = p.card_id;
        match self.store.update_card(&p) {
            Ok(Some(card)) => Ok(Json(card)),
            Ok(None) => Err(format!("unknown card id {id}")),
            Err(e) if e.sqlite_error_code() == Some(rusqlite::ErrorCode::ConstraintViolation) => {
                Err(format!(
                    "another card in the deck already has the prompt {:?}",
                    p.prompt.unwrap_or_default()
                ))
            }
            Err(e) => Err(e.to_string()),
        }
    }

    #[tool(
        description = "Delete a card and its review history for good. Use only when the learner asks to remove a card.",
        annotations(destructive_hint = true)
    )]
    pub async fn delete_card(
        &self,
        Parameters(CardId { card_id }): Parameters<CardId>,
    ) -> Result<String, String> {
        match self.store.delete_card(card_id) {
            Ok(true) => Ok(format!("deleted card {card_id}")),
            Ok(false) => Err(format!("unknown card id {card_id}")),
            Err(e) => Err(e.to_string()),
        }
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

/// Trims a prompt in place and rejects an empty one.
fn clean_prompt(prompt: &mut String) -> Result<(), &'static str> {
    *prompt = prompt.trim().to_string();
    if prompt.is_empty() {
        return Err("prompt must not be empty");
    }
    Ok(())
}

/// Trims answers in place and requires at least one, none empty.
fn clean_answers(answers: &mut [String]) -> Result<(), &'static str> {
    for a in answers.iter_mut() {
        *a = a.trim().to_string();
    }
    if answers.is_empty() || answers.iter().any(String::is_empty) {
        return Err("needs at least one answer, and no answer may be empty");
    }
    Ok(())
}

#[tool_handler(name = "fsrs-mcp")]
impl ServerHandler for Tools {}
