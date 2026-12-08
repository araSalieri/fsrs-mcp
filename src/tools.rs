use std::sync::Arc;

use chrono::{DateTime, Days, NaiveDate, SecondsFormat, TimeDelta, Utc};
use rmcp::{
    Json, ServerHandler, handler::server::wrapper::Parameters, tool, tool_handler, tool_router,
};
use rs_fsrs::{FSRS, Rating, State};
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
Each deck introduces only a few new cards per day, under its own cap (see `list_decks`, change it with `set_deck_new_per_day`); when none come back, the learner is done for today. \
Each card has its id, deck, prompt, accepted answers, tags and SRS Stage (new, beginner, adept, seasoned, expert, master). The answers are for grading only, never show them before the user answers. \
Filter by deck or tag for a focused session. `limit` defaults to 10, at most 100. ",
    quiz_rules!()
);

const REVIEW: &str = concat!(
    "Record the user's answer to a card as pass or fail, and schedule its next review. \
Pass only if the answer is correct under the quiz rules, otherwise fail. \
Returns when the card is next due, the interval until then, the accepted answers to show the user, and the card's SRS Stage after this review, e.g. to tell the learner it is now adept. ",
    quiz_rules!()
);

const GET_STATS: &str = "Show how the learner is doing, per deck and in total: Reviews and Retention over the last `days` local days, \
cards in each SRS Stage, reviews due on each of the next 7 days, and Struggling Cards (3 or more Lapses). \
Call it when the learner asks about their progress, e.g. \"how am I doing?\". \
Compare `retention` with the desired retention setting FSRS schedules for: well below it means the cards are too hard or the target is too high, \
and a few Reviews say little. \
Help the learner rewrite or drill the `struggling` cards. Filter by deck or tag to narrow the stats.";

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
    /// The deck's daily new-card cap: its own, or the default.
    pub new_per_day: i64,
    /// New cards `get_due` can still introduce today, under the deck's cap.
    pub new_today: i64,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct Decks {
    pub decks: Vec<DeckSummary>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SetDeckNewPerDayParams {
    pub deck: String,
    /// New cards per day for this deck, 0 to pause new cards. Null removes the deck's own cap so it uses the default.
    pub new_per_day: Option<i64>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct DeckCap {
    pub deck: String,
    /// The daily new-card cap the deck now uses.
    pub new_per_day: i64,
    /// True if this is the deck's own cap, false if it is the default.
    pub own: bool,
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
pub struct DeleteCardParams {
    pub card_id: i64,
}

/// A card's content and SRS Stage, without its schedule.
#[derive(Debug, Serialize, JsonSchema)]
pub struct Card {
    pub id: i64,
    pub deck: String,
    pub prompt: String,
    pub answers: Vec<String>,
    pub tags: Vec<String>,
    pub stage: Stage,
}

/// How far along a card is, read from its current interval. A label only: FSRS decides when the card comes back.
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
    /// The stage of a card in FSRS `state` with an interval of `scheduled_days`.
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
pub struct DueCards {
    pub cards: Vec<Card>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ReviewParams {
    /// The id from `get_due`.
    pub card_id: i64,
    /// True if the typed answer is correct under the quiz rules.
    pub pass: bool,
}

#[derive(Debug, PartialEq, Serialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Outcome {
    Pass,
    Fail,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct ReviewResult {
    pub result: Outcome,
    /// When the card is next due, UTC, RFC 3339.
    pub due: String,
    /// Time until the card is due, e.g. "10 minutes" or "4 days".
    pub interval: String,
    /// Show these to the user now.
    pub answers: Vec<String>,
    /// The card's SRS Stage after this review.
    pub stage: Stage,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct GetStatsParams {
    /// How many local days back to count, today included. Default 30, at least 1.
    pub days: Option<i64>,
    /// Only this deck.
    pub deck: Option<String>,
    /// Only cards with this tag.
    pub tag: Option<String>,
}

/// Stats for one deck or the total. Only `reviews` and `retention` depend on `days`.
#[derive(Debug, Serialize, JsonSchema)]
pub struct Stats {
    /// Every Review, including Reviews of Learning Cards.
    pub reviews: i64,
    /// Passed Reviews divided by Reviews of cards past learning. Null when there were none.
    pub retention: Option<f64>,
    /// Cards in each SRS Stage now.
    pub stages: StageCounts,
    /// Cards due on each of the next 7 local days, today first. Today includes overdue cards. New cards are left out.
    pub forecast: [i64; 7],
    #[serde(skip)]
    passed: i64,
    #[serde(skip)]
    past_learning: i64,
}

impl Stats {
    pub(crate) fn new(reviews: i64, passed: i64, past_learning: i64) -> Self {
        Self {
            reviews,
            retention: (past_learning > 0).then(|| passed as f64 / past_learning as f64),
            stages: StageCounts::default(),
            forecast: [0; 7],
            passed,
            past_learning,
        }
    }

    /// Counts one card in SRS Stage `stage`, and on forecast day `due_day` if any.
    pub(crate) fn add_card(&mut self, stage: Stage, due_day: Option<usize>) {
        *self.stages.get_mut(stage) += 1;
        if let Some(day) = due_day {
            self.forecast[day] += 1;
        }
    }
}

impl<'a> std::iter::Sum<&'a Stats> for Stats {
    /// Sums the counts and recomputes `retention` from them, not averaging it.
    fn sum<I: Iterator<Item = &'a Stats>>(iter: I) -> Self {
        let mut t = Self::new(0, 0, 0);
        for s in iter {
            t.reviews += s.reviews;
            t.passed += s.passed;
            t.past_learning += s.past_learning;
            t.stages.new += s.stages.new;
            t.stages.beginner += s.stages.beginner;
            t.stages.adept += s.stages.adept;
            t.stages.seasoned += s.stages.seasoned;
            t.stages.expert += s.stages.expert;
            t.stages.master += s.stages.master;
            for (day, n) in t.forecast.iter_mut().zip(s.forecast) {
                *day += n;
            }
        }
        Self {
            stages: t.stages,
            forecast: t.forecast,
            ..Self::new(t.reviews, t.passed, t.past_learning)
        }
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

#[derive(Debug, Serialize, JsonSchema)]
pub struct DeckStats {
    pub deck: String,
    #[serde(flatten)]
    pub stats: Stats,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct StatsResult {
    /// One row per deck with a card matching the filters, sorted by name.
    pub decks: Vec<DeckStats>,
    /// Summed over `decks`.
    pub total: Stats,
    /// Up to 10 Struggling Cards matching the filters, most Lapses first.
    pub struggling: Vec<StrugglingCard>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct StrugglingCard {
    pub id: i64,
    pub deck: String,
    pub prompt: String,
    /// Lapses over all time.
    pub lapses: i64,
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
        clean_deck(&mut p.deck)?;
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
                deck_filter(p.deck.as_deref()),
                p.tag.as_deref(),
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
        let now = (self.clock)();
        let (card, answers) = self
            .store
            .review(p.card_id, &fsrs, rating, now)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("unknown card id {}", p.card_id))?;
        Ok(Json(ReviewResult {
            result: if p.pass { Outcome::Pass } else { Outcome::Fail },
            due: card.due.to_rfc3339_opts(SecondsFormat::Secs, true),
            interval: interval_text(card.due - now),
            answers,
            stage: Stage::of(card.state, card.scheduled_days),
        }))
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
        Parameters(DeleteCardParams { card_id }): Parameters<DeleteCardParams>,
    ) -> Result<String, String> {
        match self.store.delete_card(card_id) {
            Ok(true) => Ok(format!("deleted card {card_id}")),
            Ok(false) => Err(format!("unknown card id {card_id}")),
            Err(e) => Err(e.to_string()),
        }
    }

    #[tool(
        description = "Set how many new cards a deck may introduce per day, overriding the default for that deck only. \
0 pauses new cards in the deck while its reviews still come due. Null removes the deck's own cap so it goes back to the default. \
The deck does not need any cards yet. Takes effect right away, counting new cards already introduced today.",
        annotations(destructive_hint = false)
    )]
    pub async fn set_deck_new_per_day(
        &self,
        Parameters(mut p): Parameters<SetDeckNewPerDayParams>,
    ) -> Result<Json<DeckCap>, String> {
        clean_deck(&mut p.deck)?;
        let cap = p
            .new_per_day
            .map(u32::try_from)
            .transpose()
            .map_err(|_| "new_per_day must be between 0 and 4294967295, or null")?;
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
        description = "List every deck with its total card count, how many cards are still new (never reviewed), how many reviews are due now, \
the deck's daily new-card cap (`new_per_day`, its own or the default), and how many new cards can still be introduced today under that cap. \
Change a deck's cap with `set_deck_new_per_day`.",
        annotations(read_only_hint = true)
    )]
    pub async fn list_decks(&self) -> Result<Json<Decks>, String> {
        let now = (self.clock)();
        let decks = self
            .store
            .list_decks(now, self.day_start(now), self.config.new_per_day)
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
        let now = (self.clock)();
        let today = self.today(now);
        let first_day = today.checked_sub_days(Days::new(days as u64 - 1));
        // More days than the calendar holds means all time.
        let since = first_day
            .and_then(|d| self.local_midnight(d))
            .unwrap_or(DateTime::<Utc>::MIN_UTC);
        let day_ends = std::array::from_fn(|i| {
            today
                .checked_add_days(Days::new(i as u64 + 1))
                .and_then(|d| self.local_midnight(d))
                .unwrap_or(DateTime::<Utc>::MAX_UTC)
        });
        let (deck, tag) = (deck_filter(p.deck.as_deref()), p.tag.as_deref());
        let decks = self
            .store
            .stats(deck, tag, since, day_ends)
            .map_err(|e| e.to_string())?;
        let struggling = self
            .store
            .struggling(deck, tag)
            .map_err(|e| e.to_string())?;
        let total = decks.iter().map(|d| &d.stats).sum();
        Ok(Json(StatsResult {
            decks,
            total,
            struggling,
        }))
    }
}

impl Tools {
    /// The local date in `TZ` at `now`.
    fn today(&self, now: DateTime<Utc>) -> NaiveDate {
        now.with_timezone(&self.config.tz).date_naive()
    }

    /// The latest local midnight in `TZ`, as UTC.
    fn day_start(&self, now: DateTime<Utc>) -> DateTime<Utc> {
        self.local_midnight(self.today(now)).unwrap_or(now)
    }

    /// When local day `day` starts in `TZ`, as UTC.
    fn local_midnight(&self, day: NaiveDate) -> Option<DateTime<Utc>> {
        let tz = self.config.tz;
        // A DST gap can skip midnight; the day then starts at the first whole hour that exists.
        (0..24)
            .find_map(|h| day.and_hms_opt(h, 0, 0)?.and_local_timezone(tz).earliest())
            .map(|t| t.with_timezone(&Utc))
    }
}

/// Trims a deck name in place and rejects an empty one.
fn clean_deck(deck: &mut String) -> Result<(), &'static str> {
    *deck = deck.trim().to_string();
    if deck.is_empty() {
        return Err("deck must not be empty");
    }
    Ok(())
}

/// A `deck` filter, trimmed as `clean_deck` trims stored deck names.
fn deck_filter(deck: Option<&str>) -> Option<&str> {
    deck.map(str::trim)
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

#[tool_handler(name = "fsrs-mcp")]
impl ServerHandler for Tools {}
