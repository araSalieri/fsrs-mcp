use std::sync::Arc;

use chrono::{DateTime, SecondsFormat, TimeDelta, Utc};
use rmcp::{
    Json, ServerHandler, handler::server::wrapper::Parameters, tool, tool_handler, tool_router,
};
use rs_fsrs::{FSRS, Rating, State};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{config::Config, store::Store};

pub type Clock = Arc<dyn Fn() -> DateTime<Utc> + Send + Sync>;

const ADD_ITEMS: &str = "Add Items to learn to a deck (the deck is created if new). The server makes one Card per direction of each Item. \
A word: `kind` \"word\", its `written_form` (e.g. \"食べる\"), its `reading` in kana (e.g. \"たべる\", may be left out when the written form is all kana) and its English `meanings`. \
A word written with kanji gets meaning, reading and production Cards; a word written only in kana gets meaning and production Cards. \
If any Item is invalid nothing is added and the error names the Item. Returns each Item with its id and Cards.";

// A macro, not a const, so `concat!` can put the rules into both quiz tools.
macro_rules! quiz_rules {
    () => {
        "Quiz rules: ask one Card at a time and never show the answers before the learner answers. \
You grade: pass or fail, then call `review`. \
For a meaning, judge meanings sensibly: \"eat\" passes for \"to eat\", but a different meaning fails. \
A reading or production answer must match the kana exactly, and romaji fails. \
\"I don't know\" is a fail. \
If the learner gave a correct meaning that is not listed, add it to the Item with `update_item` and pass; never pass a wrong answer."
    };
}

const GET_DUE: &str = concat!(
    "Get the Cards to quiz now: due reviews and Learning Cards, oldest due first, then new Cards in the order their Items were added. \
Once a Card of an Item is reviewed, its other Cards wait until tomorrow. \
Each Card has its id, direction, its Item (id, kind, deck, tags and fields), its accepted answers and its SRS Stage (new, beginner, adept, seasoned, expert, master). \
Directions: meaning shows the written form and asks for a meaning; reading shows the written form and asks for the reading in kana; production shows a meaning and asks for the reading in kana. \
The answers are for grading only. \
Filter by deck for a focused session. `limit` defaults to 10, at most 100. ",
    quiz_rules!()
);

const REVIEW: &str = concat!(
    "Record the learner's answer to a Card as pass or fail, and schedule its next review. \
Returns when the Card is next due, the interval until then, its Item, the accepted answers to show the learner now, \
and the Card's SRS Stage after this review, e.g. to tell the learner it is now adept. ",
    quiz_rules!()
);

/// An Item's kind and the fields that kind needs, tagged by `kind`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum ItemFields {
    /// A vocabulary word.
    Word {
        /// How it is written, in kanji, kana or both, e.g. "食べる".
        written_form: String,
        /// How it is read, in kana, e.g. "たべる". May be left out when the written form is all kana.
        reading: Option<String>,
        /// What it means in English, at least one, e.g. "to eat".
        meanings: Vec<String>,
    },
}

impl ItemFields {
    /// The `kind` tag, as stored.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Word { .. } => "word",
        }
    }

    pub fn written_form(&self) -> &str {
        match self {
            Self::Word { written_form, .. } => written_form,
        }
    }

    /// The Cards an Item with these fields has, in the order they are created.
    pub fn directions(&self) -> Vec<Direction> {
        match self {
            Self::Word { written_form, .. } if written_form.chars().any(is_kanji) => {
                vec![
                    Direction::Meaning,
                    Direction::Reading,
                    Direction::Production,
                ]
            }
            Self::Word { .. } => vec![Direction::Meaning, Direction::Production],
        }
    }

    /// What passes a Card in `direction`.
    pub fn answers(&self, direction: Direction) -> Vec<String> {
        match (self, direction) {
            (Self::Word { meanings, .. }, Direction::Meaning) => meanings.clone(),
            (Self::Word { reading, .. }, Direction::Reading | Direction::Production) => {
                reading.iter().cloned().collect()
            }
        }
    }

    /// Trims every field and rejects empty ones, filling a left-out Reading of an all-kana Written Form.
    fn clean(&mut self) -> Result<(), &'static str> {
        match self {
            Self::Word {
                written_form,
                reading,
                meanings,
            } => {
                trim(written_form);
                if written_form.is_empty() {
                    return Err("written_form must not be empty");
                }
                for m in meanings.iter_mut() {
                    trim(m);
                }
                if meanings.is_empty() || meanings.iter().any(String::is_empty) {
                    return Err("needs at least one meaning, and no meaning may be empty");
                }
                if let Some(r) = reading.as_mut() {
                    trim(r);
                }
                if reading.as_ref().is_none_or(String::is_empty) {
                    if !written_form.chars().all(is_kana) {
                        return Err("needs a reading in kana, as the written form is not all kana");
                    }
                    *reading = Some(written_form.clone());
                }
                Ok(())
            }
        }
    }
}

/// One direction of an Item that the learner is quizzed on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Direction {
    /// Show the Written Form, ask for a Meaning.
    Meaning,
    /// Show the Written Form, ask for the Reading in kana.
    Reading,
    /// Show a Meaning, ask for the Reading in kana.
    Production,
}

impl Direction {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Meaning => "meaning",
            Self::Reading => "reading",
            Self::Production => "production",
        }
    }

    // Only `as_str` writes the column.
    pub(crate) fn parse(s: &str) -> Self {
        match s {
            "meaning" => Self::Meaning,
            "reading" => Self::Reading,
            "production" => Self::Production,
            _ => panic!("unknown direction {s:?} in the database"),
        }
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct NewItem {
    #[serde(flatten)]
    pub fields: ItemFields,
    /// Optional labels for studying a slice of the deck, e.g. "jlpt-n4".
    #[serde(default)]
    pub tags: Vec<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct AddItemsParams {
    /// Deck name, e.g. "japanese".
    pub deck: String,
    pub items: Vec<NewItem>,
}

/// An Item with its fields.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct Item {
    pub id: i64,
    pub deck: String,
    #[serde(flatten)]
    pub fields: ItemFields,
    pub tags: Vec<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct CardRef {
    pub id: i64,
    pub direction: Direction,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct AddedItem {
    #[serde(flatten)]
    pub item: Item,
    pub cards: Vec<CardRef>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct AddItemsResult {
    pub items: Vec<AddedItem>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct GetDueParams {
    /// Only Cards in this deck.
    pub deck: Option<String>,
    /// How many Cards to return, default 10, at most 100.
    pub limit: Option<u32>,
}

/// A Card to quiz, with what the agent needs to ask and grade it.
#[derive(Debug, Serialize, JsonSchema)]
pub struct DueCard {
    pub id: i64,
    pub direction: Direction,
    pub item: Item,
    /// For grading only. Never show these before the learner answers.
    pub answers: Vec<String>,
    pub stage: Stage,
}

/// How far along a Card is, read from its current interval. A label only: FSRS decides when the Card comes back.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Stage {
    /// Never reviewed.
    New,
    /// Learning or relearning, or an interval under 2 days.
    Beginner,
    /// 2 to 13 days.
    Adept,
    /// 14 to 119 days.
    Seasoned,
    /// 120 to 179 days.
    Expert,
    /// 180 days or more.
    Master,
}

impl Stage {
    /// The Stage of a Card in FSRS `state` with an interval of `scheduled_days`.
    pub fn of(state: State, scheduled_days: i64) -> Self {
        match (state, scheduled_days) {
            (State::New, _) => Self::New,
            (State::Learning | State::Relearning, _) | (_, ..2) => Self::Beginner,
            (_, 2..14) => Self::Adept,
            (_, 14..120) => Self::Seasoned,
            (_, 120..180) => Self::Expert,
            _ => Self::Master,
        }
    }
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct DueCards {
    pub cards: Vec<DueCard>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ReviewParams {
    /// The Card's id from `get_due`.
    pub card_id: i64,
    /// True if the learner's answer is correct under the quiz rules.
    pub pass: bool,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct ReviewResult {
    /// When the Card is next due, UTC, RFC 3339.
    pub due: String,
    /// Time until the Card is due, e.g. "10 minutes" or "4 days".
    pub interval: String,
    pub item: Item,
    /// Show these to the learner now.
    pub answers: Vec<String>,
    /// The Card's SRS Stage after this Review.
    pub stage: Stage,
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

    #[tool(description = ADD_ITEMS, annotations(destructive_hint = false))]
    pub async fn add_items(
        &self,
        Parameters(mut p): Parameters<AddItemsParams>,
    ) -> Result<Json<AddItemsResult>, String> {
        clean_deck(&mut p.deck)?;
        for (i, item) in (1..).zip(&mut p.items) {
            item.fields.clean().map_err(|e| format!("item {i}: {e}"))?;
        }
        let items = self
            .store
            .add_items(&p.deck, p.items, (self.clock)())
            .map_err(|e| e.to_string())?;
        Ok(Json(AddItemsResult { items }))
    }

    #[tool(description = GET_DUE, annotations(read_only_hint = true))]
    pub async fn get_due(
        &self,
        Parameters(p): Parameters<GetDueParams>,
    ) -> Result<Json<DueCards>, String> {
        let limit = p.limit.unwrap_or(10).min(100);
        let now = (self.clock)();
        let cards = self
            .store
            .due_cards(
                p.deck.as_deref().map(str::trim),
                limit,
                now,
                self.day_start(now),
            )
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
        let (card, direction, item) = self
            .store
            .review(p.card_id, &fsrs, rating, now)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("unknown card id {}", p.card_id))?;
        Ok(Json(ReviewResult {
            due: card.due.to_rfc3339_opts(SecondsFormat::Secs, true),
            interval: interval_text(card.due - now),
            answers: item.fields.answers(direction),
            item,
            stage: Stage::of(card.state, card.scheduled_days),
        }))
    }
}

impl Tools {
    /// The latest local midnight in `TZ` at or before `now`, as UTC.
    fn day_start(&self, now: DateTime<Utc>) -> DateTime<Utc> {
        let tz = self.config.tz;
        let today = now.with_timezone(&tz).date_naive();
        // A DST gap can skip midnight; the day then starts at the first whole hour that exists.
        (0..24)
            .find_map(|h| {
                today
                    .and_hms_opt(h, 0, 0)?
                    .and_local_timezone(tz)
                    .earliest()
            })
            .map_or(now, |t| t.with_timezone(&Utc))
    }
}

/// A duration in the largest whole unit, e.g. "10 minutes", "1 day".
fn interval_text(d: TimeDelta) -> String {
    let (n, unit) = if d < TimeDelta::hours(1) {
        (d.num_minutes(), "minute")
    } else if d < TimeDelta::days(1) {
        (d.num_hours(), "hour")
    } else {
        (d.num_days(), "day")
    };
    format!("{n} {unit}{}", if n == 1 { "" } else { "s" })
}

fn trim(s: &mut String) {
    *s = s.trim().to_string();
}

/// Trims a deck name in place and rejects an empty one.
fn clean_deck(deck: &mut String) -> Result<(), &'static str> {
    trim(deck);
    if deck.is_empty() {
        return Err("deck must not be empty");
    }
    Ok(())
}

/// A CJK ideograph, or the repeat mark 々.
fn is_kanji(c: char) -> bool {
    matches!(c, '\u{3005}' | '\u{3400}'..='\u{4DBF}' | '\u{4E00}'..='\u{9FFF}' | '\u{F900}'..='\u{FAFF}' | '\u{20000}'..='\u{3FFFF}')
}

/// Hiragana or katakana, including the long-vowel mark ー.
fn is_kana(c: char) -> bool {
    matches!(c, '\u{3041}'..='\u{309F}' | '\u{30A0}'..='\u{30FF}')
}

#[tool_handler(name = "fsrs-mcp")]
impl ServerHandler for Tools {}
