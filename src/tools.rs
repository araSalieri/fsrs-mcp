use std::sync::Arc;

use chrono::{DateTime, SecondsFormat, TimeDelta, Utc};
use rmcp::{
    Json, ServerHandler, handler::server::wrapper::Parameters, tool, tool_handler, tool_router,
};
use rs_fsrs::{FSRS, Rating};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{config::Config, store::Store};

pub type Clock = Arc<dyn Fn() -> DateTime<Utc> + Send + Sync>;

const ADD_CARDS: &str = "Add flashcards to a deck (the deck is created if new). \
Write short-answer cards: a prompt with one clear answer of a word or short phrase, never open-ended questions. \
List every accepted answer, e.g. synonyms like \"sun\" and \"day\". \
For kanji and vocab, make separate cards for meaning and for reading, e.g. \"日 (meaning)\" -> \"sun\" and \"日 (reading)\" -> \"にち\", with readings in kana. \
A card whose prompt is already in the deck, or repeats an earlier card in the same call, is skipped and listed in `skipped`. \
If any card is invalid (empty prompt, no answers, an empty answer) nothing is added and the error names the card.";

// A macro, not a const, so `concat!` can put the rules into both descriptions.
macro_rules! quiz_rules {
    () => {
        "Quiz rules: ask one card at a time. Show only the prompt, never the answers, and never offer choices or hints. \
Wait for the user's typed answer. Grade strictly as pass or fail: ignore case and extra spaces; \
allow at most one typo in answers of 5 or more Latin letters; kana must match exactly; never accept a different meaning. \
Then call `review` with the result, and show the user the accepted answers."
    };
}

const GET_DUE: &str = concat!(
    "Get the cards to quiz now: reviews that are due, oldest first, then new cards in the order they were added. \
Each card has its id, deck, prompt, accepted answers and tags. The answers are for grading only, never show them before the user answers. \
Filter by deck or tag for a focused session. `limit` defaults to 10, at most 100. ",
    quiz_rules!()
);

const REVIEW: &str = concat!(
    "Record the user's answer to a card as pass or fail, and schedule its next review. \
Pass only if the answer is correct under the quiz rules, otherwise fail. \
Returns when the card is next due, the interval until then, and the accepted answers to show the user. ",
    quiz_rules!()
);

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
    /// Reviews due now.
    pub due: i64,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct Decks {
    pub decks: Vec<DeckSummary>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct GetDueParams {
    /// Only cards in this deck.
    pub deck: Option<String>,
    /// Only cards with this tag.
    pub tag: Option<String>,
    /// How many cards to return, default 10, at most 100.
    pub limit: Option<u32>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct DueCard {
    pub id: i64,
    pub deck: String,
    pub prompt: String,
    /// Accepted answers, for grading. Do not show them before the user answers.
    pub answers: Vec<String>,
    pub tags: Vec<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct DueCards {
    pub cards: Vec<DueCard>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ReviewParams {
    /// The id from `get_due`.
    pub card_id: i64,
    /// True if the typed answer is correct under the quiz rules.
    pub pass: bool,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct ReviewResult {
    /// "pass" or "fail".
    pub result: String,
    /// When the card is next due, UTC, RFC 3339.
    pub due: String,
    /// Time until the card is due, e.g. "10 minutes" or "4 days".
    pub interval: String,
    /// Show these to the user now.
    pub answers: Vec<String>,
}

/// The MCP tool handler. `clock` gives "now", so tests can control time.
#[derive(Clone)]
pub struct Tools {
    store: Arc<Store>,
    clock: Clock,
    config: Arc<Config>,
}

#[tool_router]
impl Tools {
    pub fn new(store: Store, clock: Clock, config: Config) -> Self {
        Self {
            store: Arc::new(store),
            clock,
            config: Arc::new(config),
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

    #[tool(description = GET_DUE, annotations(read_only_hint = true))]
    pub async fn get_due(
        &self,
        Parameters(p): Parameters<GetDueParams>,
    ) -> Result<Json<DueCards>, String> {
        let limit = p.limit.unwrap_or(10).min(100);
        let cards = self
            .store
            .due_cards(p.deck.as_deref(), p.tag.as_deref(), limit, (self.clock)())
            .map_err(|e| e.to_string())?;
        Ok(Json(DueCards { cards }))
    }

    #[tool(description = REVIEW, annotations(destructive_hint = false))]
    pub async fn review(
        &self,
        Parameters(p): Parameters<ReviewParams>,
    ) -> Result<Json<ReviewResult>, String> {
        let fsrs = FSRS::new(rs_fsrs::Parameters {
            request_retention: self.config.desired_retention,
            ..Default::default()
        });
        let rating = if p.pass { Rating::Good } else { Rating::Again };
        let now = (self.clock)();
        let (card, answers) = self
            .store
            .review(p.card_id, &fsrs, rating, now)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("no card with id {}", p.card_id))?;
        Ok(Json(ReviewResult {
            result: if p.pass { "pass" } else { "fail" }.into(),
            due: card.due.to_rfc3339_opts(SecondsFormat::Secs, true),
            interval: human(card.due - now),
            answers,
        }))
    }

    #[tool(
        description = "List every deck with its total card count, how many cards are still new (never reviewed), and how many reviews are due now.",
        annotations(read_only_hint = true)
    )]
    pub async fn list_decks(&self) -> Result<Json<Decks>, String> {
        let decks = self
            .store
            .list_decks((self.clock)())
            .map_err(|e| e.to_string())?;
        Ok(Json(Decks { decks }))
    }
}

/// A duration in the largest whole unit, e.g. "10 minutes", "1 day".
fn human(d: TimeDelta) -> String {
    let (n, unit) = if d < TimeDelta::hours(1) {
        (d.num_minutes(), "minute")
    } else if d < TimeDelta::days(1) {
        (d.num_hours(), "hour")
    } else {
        (d.num_days(), "day")
    };
    format!("{n} {unit}{}", if n == 1 { "" } else { "s" })
}

#[tool_handler(name = "fsrs-mcp")]
impl ServerHandler for Tools {}
