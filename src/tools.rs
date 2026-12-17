use std::{collections::BTreeMap, sync::Arc};

use chrono::{DateTime, Days, NaiveDate, SecondsFormat, TimeDelta, Utc};
use rmcp::{
    Json, ServerHandler, handler::server::wrapper::Parameters, tool, tool_handler, tool_router,
};
use rs_fsrs::{FSRS, Rating, State};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{
    config::Config,
    store::{Reviewed, Store, UndoRefusal},
};

pub type Clock = Arc<dyn Fn() -> DateTime<Utc> + Send + Sync>;

const ADD_ITEMS: &str = "Add Items to learn to a Deck (the Deck is created if new). Keep each subject in its own Decks, e.g. \"japanese\" or \"rust\". The server makes one Card per direction of each Item. Kinds, set by `kind`: \
\"kanji\": one Japanese kanji as `written_form` (e.g. \"食\"), its English `meanings`, its `on_readings` (e.g. \"ショク\") and `kun_readings` with a dot before the okurigana (e.g. \"た.べる\"); gets meaning and reading Cards. \
\"word\": a Japanese word, its `written_form` (e.g. \"食べる\"), its `reading` (e.g. \"たべる\", may be left out when the Written Form is all kana) and its `meanings`; gets meaning, reading and recall Cards, without the reading Card when written only in kana. \
\"phrase\": a Japanese set expression or sentence, with `written_form` (e.g. \"お疲れ様です\"), `reading` and `meanings` as for a Word; gets meaning, recall and listening Cards. \
Readings are kana only, never romaji. \
\"term\": a word or name from a field of study, its `term` (e.g. \"idempotent\") and its `meanings`; gets meaning and recall Cards. Use it when a Meaning fits in a sentence and is worth asking both ways. \
\"concept\": a `question` to answer in your own words (e.g. \"How does a TCP handshake work?\") and the `key_points` an answer must cover (e.g. \"SYN from client\"); gets one concept Card. Use it when an answer needs several points. \
\"basic\": a `prompt` and its accepted `answers`; gets one Card. Use it for anything else, such as a command, a piece of syntax or what a code snippet prints. \
An Item with the same Deck, kind and Written Form (or term, question or prompt) as an existing one is refused. \
If any Item is invalid nothing is added and the error names the Item. Returns each Item with its id and Cards.";

// A macro, not a const, so `concat!` can put the rules into both quiz tools.
macro_rules! quiz_rules {
    () => {
        "Quiz rules: ask one Card at a time and never show the answers before the learner answers. \
You grade: pass or fail, then call `review`. \
For a meaning or listening Card, pass an answer that means the same: \"eat\" passes for \"to eat\", but a different Meaning fails. \
A reading answer, or a recall answer for a Word or Phrase, must match the kana exactly, and romaji fails. \
On a Term's recall Card the term passes ignoring case, and so does its common abbreviation or expansion (\"TCP\" for \"Transmission Control Protocol\"); a different term that also fits fails; tell the learner it is close. Never add an abbreviation or expansion to the Term. \
A concept answer passes only if it covers every Key Point, in any wording, and says nothing wrong; after grading, show any Key Point it missed and any wrong statement. Never add or change Key Points during a quiz, only when the learner asks. \
A basic answer passes if it means or does the same as an accepted answer: `git reset HEAD~1 --soft` passes for `git reset --soft HEAD~1`. \
\"I don't know\" is a fail. \
If the learner gave a correct Meaning or basic answer that is not listed, add it to the Item with `update_item` and pass; never pass a wrong answer."
    };
}

const GET_DUE: &str = concat!(
    "Get the Cards to quiz now: reviewed Cards that are due and Learning Cards, oldest due first, then new Cards in the order their Items were added. \
Once a Card of an Item is reviewed, its Sibling Cards wait until tomorrow. \
A New Item starts with its meaning, concept or basic Card, and each Deck introduces only a few New Items per day under its Daily New-Item Cap (see `list_decks`, change it with `set_deck_new_per_day`); when no Cards come back, the learner is done for today. \
Each Card has its id, direction, its Item (id, kind, Deck, Tags and fields), its accepted answers and its SRS Stage (new, beginner, adept, seasoned, expert, master). \
Directions: \
meaning shows the Written Form (or a Term's term) and asks for a Meaning; \
reading shows the Written Form and asks for the Reading in kana (for a Kanji, any on or kun Reading passes); \
recall shows a Meaning and asks for the Reading in kana for a Word or Phrase, or the term for a Term; \
listening is for a Phrase: play its Reading with text-to-speech, do not show its text, and ask what it means; show the text only after the answer; \
basic shows the prompt and asks for an answer; \
concept shows the question and asks for an answer in the learner's own words. \
The answers are for grading only. \
A Card failed before may carry `latest_failed_response`, what the learner typed the last time they failed it. Bring it up only after grading the new Review, e.g. to point out a repeated mistake, never before the learner answers. \
Filter by Deck or Tag for a focused session. `limit` defaults to 10, at most 100. ",
    quiz_rules!()
);

/// The longest Response `review` keeps, in characters after trimming.
const RESPONSE_MAX: usize = 2000;

const REVIEW: &str = concat!(
    "Record the learner's answer to a Card as pass or fail, and schedule its next review. \
Pass what the learner typed as `response` every time they typed something, whether it passes or fails; leave it out only when they typed nothing. At most 2000 characters. \
Returns the `review_id` (for `undo_review`), when the Card is next due, the interval until then, its Item, the accepted answers to show the learner now, \
and the Card's SRS Stage after this Review, e.g. to tell the learner it is now adept. ",
    quiz_rules!()
);

const GET_STATS: &str = "Show how the learner is doing: Reviews and Retention over the last `days` local days (default 30), \
Cards in each SRS Stage, Cards due on each of the next 7 local days, per Deck, per kind, per direction and in total, \
and the Struggling Cards (3 or more Lapses) in `struggling`, with their Items and up to 3 of their latest failed Responses (what the learner typed). \
Call it when the learner asks about their progress, e.g. \"how am I doing?\". \
Retention is the share of passed Reviews of Cards past learning. Compare it with the desired retention setting FSRS schedules for: \
well below it means the Cards are too hard or the target too high, and a few Reviews say little. \
A kind or direction well below the rest, such as listening or recall, is a weak spot to point out. \
Offer to drill the Struggling Cards, naming the mistake their failed Responses show the learner repeating, or to rewrite their Items with `update_item` (e.g. a clearer Meaning when the Responses mix it up with another word). \
Filter by Deck or Tag to narrow every count. \
SRS Stages, the forecast and Struggling Cards leave out Suspended Items, while Reviews and Retention still count their past Reviews.";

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
        /// How it is read, in kana, e.g. "たべる". May be left out when the Written Form is all kana.
        reading: Option<String>,
        /// What it means in English, at least one, e.g. "to eat".
        meanings: Vec<String>,
    },
    /// A set expression or sentence.
    Phrase {
        /// How it is written, e.g. "お疲れ様です".
        written_form: String,
        /// How it is read, in kana, e.g. "おつかれさまです". May be left out when the Written Form is all kana.
        reading: Option<String>,
        /// What it means in English, at least one, e.g. "thanks for your work".
        meanings: Vec<String>,
    },
    /// A word or name from a field of study, e.g. "idempotent".
    Term {
        /// The term, e.g. "idempotent".
        term: String,
        /// What it means, at least one, e.g. "calling it twice has the same effect as once".
        meanings: Vec<String>,
    },
    /// A question to answer in your own words, with the Key Points an answer must cover.
    Concept {
        /// The question to show, e.g. "How does a TCP handshake work?".
        question: String,
        /// What an answer must cover, at least one, e.g. "SYN from client".
        key_points: Vec<String>,
    },
    /// Anything no other kind fits, such as a command or what a code snippet prints: a free prompt and its accepted answers.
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
            Self::Term { .. } => "term",
            Self::Concept { .. } => "concept",
            Self::Basic { .. } => "basic",
        }
    }

    /// The Written Form, a Term's term, a Concept's question or a Basic Item's prompt.
    pub fn written_form(&self) -> &str {
        match self {
            Self::Kanji { written_form, .. }
            | Self::Word { written_form, .. }
            | Self::Phrase { written_form, .. }
            | Self::Basic {
                prompt: written_form,
                ..
            }
            | Self::Concept {
                question: written_form,
                ..
            }
            | Self::Term {
                term: written_form, ..
            } => written_form,
        }
    }

    /// The Cards an Item with these fields has, in the order they are created.
    pub fn directions(&self) -> Vec<Direction> {
        match self {
            Self::Kanji { .. } => vec![Direction::Meaning, Direction::Reading],
            Self::Word { written_form, .. } if written_form.chars().any(is_kanji) => {
                vec![Direction::Meaning, Direction::Reading, Direction::Recall]
            }
            Self::Word { .. } => vec![Direction::Meaning, Direction::Recall],
            Self::Phrase { .. } => {
                vec![Direction::Meaning, Direction::Recall, Direction::Listening]
            }
            Self::Basic { .. } => vec![Direction::Basic],
            Self::Concept { .. } => vec![Direction::Concept],
            Self::Term { .. } => vec![Direction::Meaning, Direction::Recall],
        }
    }

    /// What passes a Card in `direction`.
    pub fn answers(&self, direction: Direction) -> Vec<String> {
        match (self, direction) {
            (
                Self::Kanji { meanings, .. }
                | Self::Word { meanings, .. }
                | Self::Phrase { meanings, .. }
                | Self::Term { meanings, .. },
                Direction::Meaning | Direction::Listening,
            ) => meanings.clone(),
            (Self::Term { term, .. }, Direction::Recall) => vec![term.clone()],
            // A Term has no other Cards.
            (Self::Term { .. }, _) => vec![],
            (Self::Basic { answers, .. }, _) => answers.clone(),
            (Self::Concept { key_points, .. }, _) => key_points.clone(),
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
            Self::Basic { prompt, answers } => clean_pair(
                prompt,
                "prompt must not be empty",
                answers,
                "needs at least one answer, and no answer may be empty",
            ),
            Self::Concept {
                question,
                key_points,
            } => clean_pair(
                question,
                "question must not be empty",
                key_points,
                "needs at least one key point, and no key point may be empty",
            ),
            Self::Term { term, meanings } => {
                clean_pair(term, "term must not be empty", meanings, MEANINGS)
            }
        }
    }
}

/// One direction of an Item that the learner is quizzed on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Direction {
    /// Show the Written Form or term, ask for a Meaning.
    Meaning,
    /// Show the Written Form, ask for the Reading in kana.
    Reading,
    /// Show a Meaning, ask for the Reading in kana for a Word or Phrase, or the term for a Term.
    Recall,
    /// Play the Phrase's Reading with text-to-speech without showing its text, ask for a Meaning.
    Listening,
    /// Show a Basic Item's prompt, ask for an answer.
    Basic,
    /// Show a Concept's question, ask for an answer covering its Key Points.
    Concept,
}

impl Direction {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Meaning => "meaning",
            Self::Reading => "reading",
            Self::Recall => "recall",
            Self::Listening => "listening",
            Self::Basic => "basic",
            Self::Concept => "concept",
        }
    }

    // Only `as_str` writes the column.
    pub(crate) fn parse(s: &str) -> Self {
        [
            Self::Meaning,
            Self::Reading,
            Self::Recall,
            Self::Listening,
            Self::Basic,
            Self::Concept,
        ]
        .into_iter()
        .find(|d| d.as_str() == s)
        .unwrap_or_else(|| panic!("unknown direction {s:?} in the database"))
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct NewItem {
    #[serde(flatten)]
    pub fields: ItemFields,
    /// Optional Tags for studying a slice of the Deck, e.g. "jlpt-n4".
    #[serde(default)]
    pub tags: Vec<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct AddItemsParams {
    /// Deck name, e.g. "japanese" or "rust".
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
    /// Only Cards in this Deck.
    pub deck: Option<String>,
    /// Only Cards whose Item has this Tag.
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
    pub stage: Stage,
    /// What the learner typed in this Card's newest failed Review that has a Response. Bring it up only after grading the new Review, never before the learner answers.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub latest_failed_response: Option<String>,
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
    /// What the learner typed, as given, at most 2000 characters after trimming. Pass it whenever they typed an answer, pass or fail; leave it out when they typed nothing.
    pub response: Option<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct ReviewResult {
    /// This Review's id, to undo it with `undo_review`.
    pub review_id: i64,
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

#[derive(Debug, Deserialize, JsonSchema)]
pub struct UndoReviewParams {
    /// The Review's id from `review`, or from a previous `undo_review`.
    pub review_id: i64,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct UndoResult {
    pub card_id: i64,
    pub item: Item,
    /// When the Card is next due, UTC, RFC 3339. Null when it is new again.
    pub due: Option<String>,
    /// The Card's SRS Stage now.
    pub stage: Stage,
    /// The Card's latest Review now, to undo in turn. Null if it has none.
    pub review_id: Option<i64>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SetDeckNewPerDayParams {
    /// Deck name, e.g. "japanese". The Deck does not need any Items yet.
    pub deck: String,
    /// New Items per day for this Deck, 0 to 1000; 0 pauses New Items. Null clears the Deck's own cap so it uses the default.
    pub new_per_day: Option<i64>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct DeckCap {
    pub deck: String,
    /// The Daily New-Item Cap the Deck now uses.
    pub new_per_day: i64,
    /// True if this is the Deck's own cap, false if it is the default.
    pub own: bool,
}

/// A Deck with its counts and Daily New-Item Cap.
#[derive(Debug, PartialEq, Serialize, JsonSchema)]
pub struct DeckSummary {
    pub deck: String,
    pub items: i64,
    /// Items none of whose Cards has been reviewed.
    pub new_items: i64,
    /// Reviewed Cards due now, not counting New Cards or Suspended Items.
    pub due: i64,
    /// New Items the Deck may introduce per day.
    pub new_per_day: i64,
    /// True if `new_per_day` is the Deck's own cap, false if it is the default.
    pub own: bool,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct Decks {
    pub decks: Vec<DeckSummary>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct GetStatsParams {
    /// How many local days back to count, today included. Default 30, at least 1.
    pub days: Option<i64>,
    /// Only this Deck.
    pub deck: Option<String>,
    /// Only Cards whose Item has this Tag.
    pub tag: Option<String>,
}

/// Stats for a group of Cards.
#[derive(Debug, Default, Serialize, JsonSchema)]
pub struct Stats {
    /// Every Review in the window, including Reviews of Learning Cards.
    pub reviews: i64,
    /// Passed Reviews divided by Reviews of Cards past learning, in the window. Null when there were none.
    pub retention: Option<f64>,
    /// Cards in each SRS Stage now, leaving out Suspended Items.
    pub stages: StageCounts,
    /// Cards due on each of the next 7 local days, today first. Today includes overdue Cards. New Cards and Suspended Items are left out.
    pub forecast: [i64; 7],
    #[serde(skip)]
    passed: i64,
    #[serde(skip)]
    past_learning: i64,
}

impl Stats {
    /// Counts one Card in SRS Stage `stage` if any, due on forecast day `due_day` if any, with these Reviews in the window.
    pub(crate) fn add_card(
        &mut self,
        stage: Option<Stage>,
        due_day: Option<usize>,
        reviews: i64,
        passed: i64,
        past_learning: i64,
    ) {
        if let Some(stage) = stage {
            *self.stages.get_mut(stage) += 1;
        }
        if let Some(day) = due_day {
            self.forecast[day] += 1;
        }
        self.reviews += reviews;
        self.passed += passed;
        self.past_learning += past_learning;
        // From the summed counts, never an average of averages.
        self.retention =
            (self.past_learning > 0).then(|| self.passed as f64 / self.past_learning as f64);
    }
}

#[derive(Debug, Default, Serialize, JsonSchema)]
pub struct StageCounts {
    pub new: i64,
    pub beginner: i64,
    pub adept: i64,
    pub seasoned: i64,
    pub expert: i64,
    pub master: i64,
}

impl StageCounts {
    fn get_mut(&mut self, stage: Stage) -> &mut i64 {
        match stage {
            Stage::New => &mut self.new,
            Stage::Beginner => &mut self.beginner,
            Stage::Adept => &mut self.adept,
            Stage::Seasoned => &mut self.seasoned,
            Stage::Expert => &mut self.expert,
            Stage::Master => &mut self.master,
        }
    }
}

#[derive(Debug, Default, Serialize, JsonSchema)]
pub struct StatsResult {
    /// Per Deck with a Card matching the filters.
    pub decks: BTreeMap<String, Stats>,
    /// Over every Card matching the filters.
    pub total: Stats,
    /// Per Item kind, e.g. "word".
    pub kinds: BTreeMap<String, Stats>,
    /// Per Card direction, e.g. "listening".
    pub directions: BTreeMap<String, Stats>,
    /// Up to 10 Struggling Cards matching the filters, leaving out Suspended Items, most Lapses first.
    pub struggling: Vec<StrugglingCard>,
}

/// A Card with 3 or more Lapses.
#[derive(Debug, Serialize, JsonSchema)]
pub struct StrugglingCard {
    pub id: i64,
    pub direction: Direction,
    pub item: Item,
    /// Lapses over all time.
    pub lapses: i64,
    /// What the learner typed in up to 3 of this Card's latest failed Reviews that have a Response, newest first.
    pub failed_responses: Vec<String>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct FindItemsParams {
    /// Text to find in any field (Written Form, Reading, Meanings, term, question, Key Points, prompt or answers), ignoring case. Omit to list every Item.
    pub query: Option<String>,
    /// Only Items in this Deck.
    pub deck: Option<String>,
    /// Only Items of this kind: "kanji", "word", "phrase", "term", "concept" or "basic".
    pub kind: Option<String>,
    /// Only Items with this Tag.
    pub tag: Option<String>,
    /// True for only Suspended Items, false for only active ones. Omit for both.
    pub suspended: Option<bool>,
    /// How many Items to return, default 20, at most 100.
    pub limit: Option<u32>,
}

/// One of an Item's Cards and how far along it is.
#[derive(Debug, Serialize, JsonSchema)]
pub struct CardStatus {
    pub id: i64,
    pub direction: Direction,
    pub stage: Stage,
    /// When the Card is next due, UTC, RFC 3339. Null while it is new.
    pub due: Option<String>,
}

/// An Item with each of its Cards.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ItemCards {
    #[serde(flatten)]
    pub item: Item,
    /// Whether it is a Suspended Item.
    pub suspended: bool,
    pub cards: Vec<CardStatus>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct FoundItems {
    pub items: Vec<ItemCards>,
}

/// Fields to change. Each one left out keeps its current value. Give only fields the Item's kind has.
#[derive(Debug, Default, Serialize, Deserialize, JsonSchema)]
pub struct FieldChanges {
    /// New Written Form (Kanji, Word or Phrase).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub written_form: Option<String>,
    /// New Reading in kana (Word or Phrase).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reading: Option<String>,
    /// New full list of Meanings (Kanji, Word, Phrase or Term).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub meanings: Option<Vec<String>>,
    /// New full list of on Readings (Kanji).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub on_readings: Option<Vec<String>>,
    /// New full list of kun Readings (Kanji).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kun_readings: Option<Vec<String>>,
    /// New prompt (Basic).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prompt: Option<String>,
    /// New full list of accepted answers (Basic).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub answers: Option<Vec<String>>,
    /// New question (Concept).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub question: Option<String>,
    /// New full list of Key Points (Concept).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key_points: Option<Vec<String>>,
    /// New term (Term).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub term: Option<String>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct UpdateItemParams {
    /// The Item's id, e.g. from `find_items`.
    pub item_id: i64,
    #[serde(flatten)]
    pub fields: FieldChanges,
    /// New full list of Tags. Omit to keep the current ones.
    pub tags: Option<Vec<String>>,
    /// True to suspend the Item, false to resume it. Omit to keep it as it is.
    pub suspended: Option<bool>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct DeleteItemParams {
    /// The Item's id, e.g. from `find_items`.
    pub item_id: i64,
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
            item.fields
                .clean()
                .and_then(|()| clean_tags(&mut item.tags))
                .map_err(|e| format!("item {i}: {e}"))?;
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
            self.check_unique(&p.deck, &item.fields, None)
                .map_err(|e| format!("item {i}: {e}"))?;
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
                trimmed(&p.deck),
                trimmed(&p.tag),
                limit,
                now,
                self.day_start(now),
                self.config.new_per_day,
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
        let response = p
            .response
            .as_deref()
            .map(str::trim)
            .filter(|r| !r.is_empty());
        if let Some(n) = response
            .map(|r| r.chars().count())
            .filter(|&n| n > RESPONSE_MAX)
        {
            return Err(format!(
                "response is {n} characters, at most {RESPONSE_MAX} allowed"
            ));
        }
        let now = (self.clock)();
        let Reviewed {
            card,
            direction,
            item,
            review_id,
        } = self
            .store
            .review(p.card_id, &fsrs, rating, response, now)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("unknown card id {}", p.card_id))?;
        Ok(Json(ReviewResult {
            review_id,
            due: card.due.to_rfc3339_opts(SecondsFormat::Secs, true),
            interval: interval_text(card.due - now),
            answers: item.fields.answers(direction),
            item,
            stage: Stage::of(card.state, card.scheduled_days),
        }))
    }

    #[tool(
        description = "Undo a Card's latest Review: the Card goes back as it was before it, and the Review is removed as if it never happened. \
Use only when the learner disputes a grade or asks to retry. To fix a grade, undo and then call `review` again with the right one. \
Only a Card's latest Review can be undone, and not Reviews recorded before undo existed. \
Returns the Card's id, its Item, when it is next due (null when new again), its SRS Stage, and its latest `review_id` now (null if none), which can be undone in turn.",
        annotations(destructive_hint = true)
    )]
    pub async fn undo_review(
        &self,
        Parameters(p): Parameters<UndoReviewParams>,
    ) -> Result<Json<UndoResult>, String> {
        let id = p.review_id;
        match self.store.undo_review(id).map_err(|e| e.to_string())? {
            Ok(undone) => Ok(Json(undone)),
            Err(UndoRefusal::UnknownId) => Err(format!("unknown review id {id}")),
            Err(UndoRefusal::RecordedBeforeUndo) => Err(format!(
                "review {id} was recorded before undo existed and can't be undone"
            )),
            Err(UndoRefusal::NotLatest) => Err(format!(
                "review {id} is not its card's latest review; only the latest can be undone"
            )),
        }
    }

    #[tool(
        description = "Set a Deck's Daily New-Item Cap, how many New Items it may introduce per day; other Decks keep the default. \
0 pauses New Items while reviewed Cards still come when due. Null clears the Deck's own cap so it uses the default again. \
The Deck does not need any Items yet. Takes effect right away, counting the Items already introduced today.",
        annotations(destructive_hint = false)
    )]
    pub async fn set_deck_new_per_day(
        &self,
        Parameters(mut p): Parameters<SetDeckNewPerDayParams>,
    ) -> Result<Json<DeckCap>, String> {
        clean_deck(&mut p.deck)?;
        if p.new_per_day.is_some_and(|n| !(0..=1000).contains(&n)) {
            return Err("new_per_day must be between 0 and 1000, or null".into());
        }
        let cap = p.new_per_day.map(|n| n as u32);
        self.store
            .set_deck_new_per_day(&p.deck, cap)
            .map_err(|e| e.to_string())?;
        Ok(Json(DeckCap {
            deck: p.deck,
            new_per_day: cap.unwrap_or(self.config.new_per_day).into(),
            own: cap.is_some(),
        }))
    }

    #[tool(
        description = "List every Deck with its Item count, how many are New Items (none of their Cards reviewed), \
how many reviewed Cards are due now (leaving out Suspended Items), and its Daily New-Item Cap (`new_per_day`) with whether it is the Deck's own (`own`) or the default. \
Change a Deck's cap with `set_deck_new_per_day`.",
        annotations(read_only_hint = true)
    )]
    pub async fn list_decks(&self) -> Result<Json<Decks>, String> {
        let decks = self
            .store
            .list_decks((self.clock)(), self.config.new_per_day)
            .map_err(|e| e.to_string())?;
        Ok(Json(Decks { decks }))
    }

    #[tool(description = GET_STATS, annotations(read_only_hint = true))]
    pub async fn get_stats(
        &self,
        Parameters(p): Parameters<GetStatsParams>,
    ) -> Result<Json<StatsResult>, String> {
        let days = p.days.unwrap_or(30);
        if days < 1 {
            return Err(format!("days must be at least 1, got {days}"));
        }
        let today = self.today((self.clock)());
        // More days than the calendar holds means all time.
        let since = today
            .checked_sub_days(Days::new(days as u64 - 1))
            .and_then(|d| self.local_midnight(d))
            .unwrap_or(DateTime::<Utc>::MIN_UTC);
        let day_ends = std::array::from_fn(|i| {
            today
                .checked_add_days(Days::new(i as u64 + 1))
                .and_then(|d| self.local_midnight(d))
                .unwrap_or(DateTime::<Utc>::MAX_UTC)
        });
        let (deck, tag) = (trimmed(&p.deck), trimmed(&p.tag));
        let mut stats = self
            .store
            .stats(deck, tag, since, day_ends)
            .map_err(|e| e.to_string())?;
        stats.struggling = self
            .store
            .struggling(deck, tag)
            .map_err(|e| e.to_string())?;
        Ok(Json(stats))
    }

    #[tool(
        description = "Find Items by text in any of their fields (Written Form, Reading, Meanings, term, question, Key Points, prompt or answers), ignoring case, to get their ids for `update_item` or `delete_item`. Filter by Deck, kind, Tag or whether it is suspended. Returns each Item with whether it is suspended and its Cards' SRS Stage and next due, oldest Item first.",
        annotations(read_only_hint = true)
    )]
    pub async fn find_items(
        &self,
        Parameters(p): Parameters<FindItemsParams>,
    ) -> Result<Json<FoundItems>, String> {
        let kind = trimmed(&p.kind);
        if let Some(k) = kind
            && !KINDS.contains(&k)
        {
            return Err(format!("unknown kind {k:?}: use one of {KINDS:?}"));
        }
        let items = self
            .store
            .find_items(
                trimmed(&p.query),
                trimmed(&p.deck),
                kind,
                trimmed(&p.tag),
                p.suspended,
                p.limit.unwrap_or(20).min(100),
            )
            .map_err(|e| e.to_string())?;
        Ok(Json(FoundItems { items }))
    }

    #[tool(
        description = "Change an Item's fields or Tags, or suspend or resume it. Only the fields given change, and every Card keeps its schedule and history. \
A Reading left out on add follows a new all-kana Written Form. \
If the change alters which Cards the Item needs (e.g. a kana-only Word gains kanji and so a reading Card), the new Card starts as new and a Card no longer needed is deleted with its history. \
Validated like `add_items`; a change that would duplicate another Item in the Deck is refused. \
`suspended: true` makes it a Suspended Item, whose Cards are never offered but keep their schedules; `false` resumes it, and Cards that fell due meanwhile come up at once. Suspend only when the learner asks. Change Key Points only when the learner asks. \
Returns the Item with whether it is suspended and its Cards.",
        annotations(destructive_hint = false)
    )]
    pub async fn update_item(
        &self,
        Parameters(p): Parameters<UpdateItemParams>,
    ) -> Result<Json<ItemCards>, String> {
        let id = p.item_id;
        let mut item = self
            .store
            .item(id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("unknown item id {id}"))?;
        // A Reading filled from an all-kana Written Form is filled again from a new all-kana one. Gaining kanji keeps it: it is likely the new form's Reading.
        if let ItemFields::Word {
            written_form,
            reading,
            ..
        }
        | ItemFields::Phrase {
            written_form,
            reading,
            ..
        } = &mut item.fields
            && p.fields.reading.is_none()
            && p.fields
                .written_form
                .as_deref()
                .is_some_and(|f| f.trim().chars().all(is_kana))
            && reading.as_ref() == Some(written_form)
        {
            *reading = None;
        }
        let kind = item.fields.kind();
        let mut fields = serde_json::to_value(&item.fields).unwrap();
        for (key, value) in serde_json::to_value(p.fields).unwrap().as_object().unwrap() {
            let Some(old) = fields.get_mut(key) else {
                return Err(format!("a {kind} has no {key}"));
            };
            *old = value.clone();
        }
        item.fields = serde_json::from_value(fields).unwrap();
        item.fields.clean()?;
        if let Some(mut tags) = p.tags {
            clean_tags(&mut tags)?;
            item.tags = tags;
        }
        self.check_unique(&item.deck, &item.fields, Some(id))?;
        let updated = self
            .store
            .update_item(item, p.suspended, (self.clock)())
            .map_err(|e| e.to_string())?;
        Ok(Json(updated))
    }

    #[tool(
        description = "Delete an Item with all its Cards and their review history, for good. Use only when the learner asks to remove it.",
        annotations(destructive_hint = true)
    )]
    pub async fn delete_item(
        &self,
        Parameters(DeleteItemParams { item_id }): Parameters<DeleteItemParams>,
    ) -> Result<String, String> {
        match self.store.delete_item(item_id) {
            Ok(true) => Ok(format!("deleted item {item_id}")),
            Ok(false) => Err(format!("unknown item id {item_id}")),
            Err(e) => Err(e.to_string()),
        }
    }
}

impl Tools {
    /// The local date in `TZ` at `now`.
    fn today(&self, now: DateTime<Utc>) -> NaiveDate {
        now.with_timezone(&self.config.tz).date_naive()
    }

    /// When local day `day` starts in `TZ`, as UTC.
    fn local_midnight(&self, day: NaiveDate) -> Option<DateTime<Utc>> {
        let tz = self.config.tz;
        // A DST gap can skip midnight; the day then starts at the first whole hour that exists.
        (0..24)
            .find_map(|h| day.and_hms_opt(h, 0, 0)?.and_local_timezone(tz).earliest())
            .map(|t| t.with_timezone(&Utc))
    }

    /// The latest local midnight in `TZ` at or before `now`, as UTC.
    fn day_start(&self, now: DateTime<Utc>) -> DateTime<Utc> {
        self.local_midnight(self.today(now)).unwrap_or(now)
    }

    /// Refuses `fields` if an Item in `deck` other than `except` has the same kind and Written Form.
    fn check_unique(
        &self,
        deck: &str,
        fields: &ItemFields,
        except: Option<i64>,
    ) -> Result<(), String> {
        let (kind, form) = (fields.kind(), fields.written_form());
        match self
            .store
            .item_id(deck, kind, form)
            .map_err(|e| e.to_string())?
        {
            Some(id) if Some(id) != except => Err(format!(
                "deck {deck:?} already has the {kind} {form:?}, with id {id}"
            )),
            _ => Ok(()),
        }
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

/// A filter trimmed, or None if left out or blank.
fn trimmed(s: &Option<String>) -> Option<&str> {
    s.as_deref().map(str::trim).filter(|s| !s.is_empty())
}

fn trim(s: &mut String) {
    *s = s.trim().to_string();
}

/// Every `kind` tag, as `ItemFields::kind` gives it.
const KINDS: [&str; 6] = ["kanji", "word", "phrase", "term", "concept", "basic"];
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

/// Trims `text` and every entry of `list`, rejecting an empty `text` with `empty` and a bad `list` with `err`.
fn clean_pair(
    text: &mut String,
    empty: &'static str,
    list: &mut [String],
    err: &'static str,
) -> Result<(), &'static str> {
    trim(text);
    if text.is_empty() {
        return Err(empty);
    }
    clean_all(list, err)
}

/// Trims every Tag and rejects an empty one.
fn clean_tags(tags: &mut [String]) -> Result<(), &'static str> {
    tags.iter_mut().for_each(trim);
    if tags.iter().any(String::is_empty) {
        return Err("no tag may be empty");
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

/// Kana only, or when `dot`, kana with at most one dot between kana marking the okurigana.
fn is_reading(r: &str, dot: bool) -> bool {
    let kana = |s: &str| !s.is_empty() && s.chars().all(is_kana);
    match r.split_once('.') {
        Some((stem, okurigana)) if dot => kana(stem) && kana(okurigana),
        _ => kana(r),
    }
}

/// A hiragana or katakana letter, or the long-vowel mark ー.
fn is_kana(c: char) -> bool {
    matches!(c, 'ぁ'..='ゖ' | 'ァ'..='ヺ' | 'ー')
}

#[tool_handler(name = "fsrs-mcp")]
impl ServerHandler for Tools {}
