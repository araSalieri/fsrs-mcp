use std::sync::Arc;

use chrono::{DateTime, Utc};
use rmcp::{
    Json, ServerHandler, handler::server::wrapper::Parameters, tool, tool_handler, tool_router,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{config::Config, store::Store};

pub type Clock = Arc<dyn Fn() -> DateTime<Utc> + Send + Sync>;

const ADD_ITEMS: &str = "Add Items to learn to a deck (the deck is created if new). The server makes one Card per direction of each Item. Every Reading is kana only, never romaji. Kinds, set by `kind`: \
\"kanji\": one kanji as `written_form` (e.g. \"食\"), its English `meanings`, its `on_readings` (e.g. \"ショク\") and `kun_readings` with a dot before the okurigana (e.g. \"た.べる\"); gets meaning and reading Cards. \
\"word\": its `written_form` (e.g. \"食べる\"), its `reading` (e.g. \"たべる\", may be left out when the written form is all kana) and its `meanings`; gets meaning, reading and production Cards, without the reading Card when written only in kana. \
\"phrase\": a set expression or sentence, with `written_form` (e.g. \"お疲れ様です\"), `reading` and `meanings` as for a word; gets meaning, production and listening Cards. \
\"basic\": anything not Japanese, a `prompt` and its accepted `answers`; gets one Card. \
An Item with the same deck, kind and written form (or prompt) as an existing one is refused. \
If any Item is invalid nothing is added and the error names the Item. Returns each Item with its id and Cards.";

const GET_DUE: &str = "Get the Cards to quiz now: new Cards in the order their Items were added. \
Each Card has its id, direction, its Item (id, kind, deck, tags and fields) and its accepted answers. Directions: \
meaning shows the written form and asks for a meaning; \
reading shows the written form and asks for the reading in kana (for a kanji, any on or kun reading passes); \
production shows a meaning and asks for the reading in kana; \
listening is for a phrase: play its reading with text-to-speech, do not show its text, and ask what it means; show the text only after the answer; \
basic shows the prompt and asks for an answer. \
The answers are for grading only, never show them before the learner answers. \
Filter by deck or tag for a focused session. `limit` defaults to 10, at most 100.";

/// An Item's kind and the fields that kind needs, tagged by `kind`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum ItemFields {
    /// A single kanji character.
    Kanji {
        /// The kanji, exactly one character, e.g. "食".
        written_form: String,
        /// What it means in English, at least one, e.g. "eat".
        meanings: Vec<String>,
        /// On Readings in kana, e.g. "ショク".
        #[serde(default)]
        on_readings: Vec<String>,
        /// Kun Readings in kana, with a dot before the okurigana, e.g. "た.べる".
        #[serde(default)]
        kun_readings: Vec<String>,
    },
    /// A vocabulary word.
    Word {
        /// How it is written, in kanji, kana or both, e.g. "食べる".
        written_form: String,
        /// How it is read, in kana, e.g. "たべる". May be left out when the written form is all kana.
        reading: Option<String>,
        /// What it means in English, at least one, e.g. "to eat".
        meanings: Vec<String>,
    },
    /// A set expression or sentence.
    Phrase {
        /// How it is written, e.g. "お疲れ様です".
        written_form: String,
        /// How it is read, in kana, e.g. "おつかれさまです". May be left out when the written form is all kana.
        reading: Option<String>,
        /// What it means in English, at least one, e.g. "thanks for your work".
        meanings: Vec<String>,
    },
    /// Anything that is not Japanese: a free prompt and its accepted answers.
    Basic {
        /// The question to show, e.g. "Capital of France?".
        prompt: String,
        /// What passes, at least one, e.g. "Paris".
        answers: Vec<String>,
    },
}

impl ItemFields {
    /// The `kind` tag, as stored.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Kanji { .. } => "kanji",
            Self::Word { .. } => "word",
            Self::Phrase { .. } => "phrase",
            Self::Basic { .. } => "basic",
        }
    }

    /// The Written Form, or a Basic Item's prompt.
    pub fn written_form(&self) -> &str {
        match self {
            Self::Kanji { written_form, .. }
            | Self::Word { written_form, .. }
            | Self::Phrase { written_form, .. }
            | Self::Basic {
                prompt: written_form,
                ..
            } => written_form,
        }
    }

    /// The Cards an Item with these fields has, in the order they are created.
    pub fn directions(&self) -> Vec<Direction> {
        match self {
            Self::Kanji { .. } => vec![Direction::Meaning, Direction::Reading],
            Self::Word { written_form, .. } if written_form.chars().any(is_kanji) => {
                vec![
                    Direction::Meaning,
                    Direction::Reading,
                    Direction::Production,
                ]
            }
            Self::Word { .. } => vec![Direction::Meaning, Direction::Production],
            Self::Phrase { .. } => vec![
                Direction::Meaning,
                Direction::Production,
                Direction::Listening,
            ],
            Self::Basic { .. } => vec![Direction::Basic],
        }
    }

    /// What passes a Card in `direction`.
    pub fn answers(&self, direction: Direction) -> Vec<String> {
        match (self, direction) {
            (
                Self::Kanji { meanings, .. }
                | Self::Word { meanings, .. }
                | Self::Phrase { meanings, .. },
                Direction::Meaning | Direction::Listening,
            ) => meanings.clone(),
            (Self::Basic { answers, .. }, _) => answers.clone(),
            (
                Self::Kanji {
                    on_readings,
                    kun_readings,
                    ..
                },
                _,
            ) => on_readings
                .iter()
                .chain(kun_readings)
                .map(|r| r.replace('.', ""))
                .collect(),
            (Self::Word { reading, .. } | Self::Phrase { reading, .. }, _) => {
                reading.iter().cloned().collect()
            }
        }
    }

    /// Trims every field and rejects empty ones, filling a left-out Reading of an all-kana Written Form.
    fn clean(&mut self) -> Result<(), &'static str> {
        match self {
            Self::Kanji {
                written_form,
                meanings,
                on_readings,
                kun_readings,
            } => {
                trim(written_form);
                let mut chars = written_form.chars();
                if !(chars.next().is_some_and(is_kanji) && chars.next().is_none()) {
                    return Err("written_form must be exactly one kanji");
                }
                clean_all(meanings, MEANINGS)?;
                for r in on_readings.iter_mut().chain(kun_readings.iter_mut()) {
                    trim(r);
                }
                if on_readings.is_empty() && kun_readings.is_empty() {
                    return Err("needs at least one on or kun reading");
                }
                if !on_readings.iter().all(|r| is_reading(r, false)) {
                    return Err(KANA);
                }
                if !kun_readings.iter().all(|r| is_reading(r, true)) {
                    return Err(
                        "kun readings must be kana only, with an optional dot before the okurigana, never romaji",
                    );
                }
                Ok(())
            }
            Self::Word {
                written_form,
                reading,
                meanings,
            }
            | Self::Phrase {
                written_form,
                reading,
                meanings,
            } => {
                trim(written_form);
                if written_form.is_empty() {
                    return Err("written_form must not be empty");
                }
                clean_all(meanings, MEANINGS)?;
                if let Some(r) = reading.as_mut() {
                    trim(r);
                }
                if reading.as_ref().is_none_or(String::is_empty) {
                    if !written_form.chars().all(is_kana) {
                        return Err("needs a reading in kana, as the written form is not all kana");
                    }
                    *reading = Some(written_form.clone());
                }
                if !reading.as_deref().is_some_and(|r| is_reading(r, false)) {
                    return Err(KANA);
                }
                Ok(())
            }
            Self::Basic { prompt, answers } => {
                trim(prompt);
                if prompt.is_empty() {
                    return Err("prompt must not be empty");
                }
                clean_all(
                    answers,
                    "needs at least one answer, and no answer may be empty",
                )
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
    /// Play the Phrase's Reading with text-to-speech without showing its text, ask for a Meaning.
    Listening,
    /// Show a Basic Item's prompt, ask for an answer.
    Basic,
}

impl Direction {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Meaning => "meaning",
            Self::Reading => "reading",
            Self::Production => "production",
            Self::Listening => "listening",
            Self::Basic => "basic",
        }
    }

    // Only `as_str` writes the column.
    pub(crate) fn parse(s: &str) -> Self {
        match s {
            "meaning" => Self::Meaning,
            "reading" => Self::Reading,
            "production" => Self::Production,
            "listening" => Self::Listening,
            "basic" => Self::Basic,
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
    /// Only Cards whose Item has this tag.
    pub tag: Option<String>,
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
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct DueCards {
    pub cards: Vec<DueCard>,
}

/// The MCP tool handler. `clock` gives "now", so tests can control time.
#[derive(Clone)]
pub struct Tools {
    store: Arc<Store>,
    clock: Clock,
    #[allow(dead_code)] // Read by the review and cap tools.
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
        for (i, item) in (1..).zip(&p.items) {
            let (kind, form) = (item.fields.kind(), item.fields.written_form());
            let same = |o: &NewItem| o.fields.kind() == kind && o.fields.written_form() == form;
            if let Some(j) = p.items.iter().position(same).filter(|&j| j + 1 < i) {
                return Err(format!(
                    "item {i}: same kind and written form as item {}",
                    j + 1
                ));
            }
            if let Some(id) = self
                .store
                .item_id(&p.deck, kind, form)
                .map_err(|e| e.to_string())?
            {
                return Err(format!(
                    "item {i}: deck {:?} already has the {kind} {form:?}, with id {id}",
                    p.deck
                ));
            }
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
        let cards = self
            .store
            .due_cards(
                p.deck.as_deref().map(str::trim),
                p.tag.as_deref().map(str::trim),
                limit,
            )
            .map_err(|e| e.to_string())?;
        Ok(Json(DueCards { cards }))
    }
}

fn trim(s: &mut String) {
    *s = s.trim().to_string();
}

const KANA: &str = "readings must be kana only, never romaji";
const MEANINGS: &str = "needs at least one meaning, and no meaning may be empty";

/// Trims every entry and rejects an empty list or an empty entry with `err`.
fn clean_all(list: &mut [String], err: &'static str) -> Result<(), &'static str> {
    list.iter_mut().for_each(trim);
    if list.is_empty() || list.iter().any(String::is_empty) {
        return Err(err);
    }
    Ok(())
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

/// Kana, or also a dot marking okurigana when `dots`, with at least one kana.
fn is_reading(r: &str, dots: bool) -> bool {
    r.chars().any(is_kana) && r.chars().all(|c| is_kana(c) || dots && c == '.')
}

/// Hiragana or katakana, including the long-vowel mark ー.
fn is_kana(c: char) -> bool {
    matches!(c, '\u{3041}'..='\u{309F}' | '\u{30A0}'..='\u{30FF}')
}

#[tool_handler(name = "fsrs-mcp")]
impl ServerHandler for Tools {}
