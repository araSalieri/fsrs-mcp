use std::{path::Path, sync::Mutex};

use chrono::{DateTime, Utc};
use rs_fsrs::{Card as FsrsCard, FSRS, Rating, State};
use rusqlite::{Connection, OptionalExtension, Row, named_params, params};

use crate::tools::{
    AddCardsResult, Card, DeckStats, DeckSummary, NewCard, Stage, Stats, StrugglingCard,
    UpdateCardParams,
};

/// The `state` column value of a never reviewed card, bound to `:new` in queries.
const STATE_NEW: i64 = State::New as i64;
const STATE_LEARNING: i64 = State::Learning as i64;
/// The `state` column value of a card past learning.
const STATE_REVIEW: i64 = State::Review as i64;
/// The `rating` column value of a failed review.
const RATING_AGAIN: i64 = Rating::Again as i64;
/// A Struggling Card has at least this many Lapses.
const STRUGGLING_LAPSES: i64 = 3;
/// `get_stats` lists at most this many Struggling Cards.
const STRUGGLING_MAX: i64 = 10;

/// The daily new-card cap deck `c.deck` uses: its own in `deck_settings`, else `:new_per_day`.
macro_rules! cap {
    () => {
        "COALESCE((SELECT new_per_day FROM deck_settings s WHERE s.deck = c.deck), :new_per_day)"
    };
}

/// How many more new cards deck `c.deck` may introduce today: its cap minus its cards first reviewed (before-state New) since `:day_start`. Negative once over the cap.
const LEFT_TODAY: &str = concat!(
    "(",
    cap!(),
    " - (SELECT COUNT(*) FROM review_log l JOIN cards i ON i.id = l.card_id
    WHERE i.deck = c.deck AND l.state = :new AND l.reviewed_at >= :day_start))"
);

/// Schema steps, applied in order. `user_version` holds how many have run. Timestamps are UTC unix seconds. FSRS columns default to rs-fsrs's `Card::default()`, and state 0 is `State::New`.
const MIGRATIONS: &[&str] = &[
    "
    CREATE TABLE cards (
        id INTEGER PRIMARY KEY,
        deck TEXT NOT NULL,
        prompt TEXT NOT NULL,
        answers TEXT NOT NULL,
        tags TEXT NOT NULL,
        created_at INTEGER NOT NULL,
        due INTEGER NOT NULL,
        stability REAL NOT NULL DEFAULT 0,
        difficulty REAL NOT NULL DEFAULT 0,
        elapsed_days INTEGER NOT NULL DEFAULT 0,
        scheduled_days INTEGER NOT NULL DEFAULT 0,
        reps INTEGER NOT NULL DEFAULT 0,
        lapses INTEGER NOT NULL DEFAULT 0,
        state INTEGER NOT NULL DEFAULT 0,
        last_review INTEGER NOT NULL,
        UNIQUE (deck, prompt)
    );
    CREATE TABLE review_log (
        id INTEGER PRIMARY KEY,
        card_id INTEGER NOT NULL REFERENCES cards(id) ON DELETE CASCADE,
        rating INTEGER NOT NULL,
        state INTEGER NOT NULL,
        elapsed_days INTEGER NOT NULL,
        scheduled_days INTEGER NOT NULL,
        reviewed_at INTEGER NOT NULL
    );
    CREATE INDEX review_log_card ON review_log(card_id);
",
    "
    CREATE TABLE deck_settings (
        deck TEXT PRIMARY KEY,
        new_per_day INTEGER NOT NULL CHECK (new_per_day >= 0)
    );
",
];

/// The single SQLite connection. One user, so one mutex is enough.
pub struct Store {
    conn: Mutex<Connection>,
}

impl Store {
    pub fn open(path: impl AsRef<Path>) -> rusqlite::Result<Self> {
        let conn = Connection::open(path)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        Self::init(conn)
    }

    pub fn open_in_memory() -> rusqlite::Result<Self> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(mut conn: Connection) -> rusqlite::Result<Self> {
        conn.pragma_update(None, "foreign_keys", true)?;
        let version: i64 = conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
        for (i, sql) in (1..).zip(MIGRATIONS).skip(version as usize) {
            let tx = conn.transaction()?;
            tx.execute_batch(sql)?;
            tx.pragma_update(None, "user_version", i)?;
            tx.commit()?;
        }
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    /// Inserts already validated cards as New. A card whose prompt is already in the deck, or repeats an earlier card in `cards`, is skipped.
    pub fn add_cards(
        &self,
        deck: &str,
        cards: &[NewCard],
        now: DateTime<Utc>,
    ) -> rusqlite::Result<AddCardsResult> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        let mut result = AddCardsResult {
            created: vec![],
            skipped: vec![],
        };
        for c in cards {
            let inserted = tx.execute(
                "INSERT INTO cards (deck, prompt, answers, tags, created_at, due, last_review)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?5, ?5) ON CONFLICT (deck, prompt) DO NOTHING",
                params![
                    deck,
                    c.prompt,
                    json(&c.answers),
                    json(&c.tags),
                    now.timestamp()
                ],
            )?;
            if inserted == 1 {
                result.created.push(tx.last_insert_rowid());
            } else {
                result.skipped.push(c.prompt.clone());
            }
        }
        tx.commit()?;
        Ok(result)
    }

    /// Sets the given content fields of a card and leaves its schedule alone. Returns None for an unknown id, and a constraint error when the prompt clashes in the deck.
    pub fn update_card(&self, p: &UpdateCardParams) -> rusqlite::Result<Option<Card>> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "UPDATE cards SET prompt = COALESCE(?2, prompt), answers = COALESCE(?3, answers),
             tags = COALESCE(?4, tags) WHERE id = ?1
             RETURNING id, deck, prompt, answers, tags, state, scheduled_days",
            params![
                p.card_id,
                p.prompt,
                p.answers.as_deref().map(json),
                p.tags.as_deref().map(json)
            ],
            card,
        )
        .optional()
    }

    /// Deletes a card; its review log rows go with it (ON DELETE CASCADE). Returns false for an unknown id.
    pub fn delete_card(&self, id: i64) -> rusqlite::Result<bool> {
        let conn = self.conn.lock().unwrap();
        Ok(conn.execute("DELETE FROM cards WHERE id = ?1", [id])? == 1)
    }

    /// Sets deck `deck`'s own daily new-card cap, or removes it with None. The deck needs no cards yet.
    pub fn set_deck_new_per_day(
        &self,
        deck: &str,
        new_per_day: Option<u32>,
    ) -> rusqlite::Result<()> {
        let conn = self.conn.lock().unwrap();
        match new_per_day {
            Some(n) => conn.execute(
                "INSERT INTO deck_settings (deck, new_per_day) VALUES (?1, ?2)
                 ON CONFLICT (deck) DO UPDATE SET new_per_day = excluded.new_per_day",
                params![deck, n],
            ),
            None => conn.execute("DELETE FROM deck_settings WHERE deck = ?1", [deck]),
        }?;
        Ok(())
    }

    /// Cards to quiz now, optionally only in `deck` or with `tag`: reviews due at or before `now`, oldest due first, then new cards in creation order, at most `new_per_day` per deck counting those introduced since `day_start`.
    pub fn due_cards(
        &self,
        deck: Option<&str>,
        tag: Option<&str>,
        limit: u32,
        now: DateTime<Utc>,
        day_start: DateTime<Utc>,
        new_per_day: u32,
    ) -> rusqlite::Result<Vec<Card>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(&format!(
            "SELECT id, deck, prompt, answers, tags, state, scheduled_days FROM (
                SELECT *, ROW_NUMBER() OVER (PARTITION BY deck, state ORDER BY created_at, id) AS n
                FROM cards
                WHERE (state = :new OR due <= :now)
                  AND (:deck IS NULL OR deck = :deck)
                  AND (:tag IS NULL OR EXISTS (SELECT 1 FROM json_each(tags) WHERE value = :tag))
             ) AS c
             WHERE state != :new OR n <= {LEFT_TODAY}
             ORDER BY state = :new, CASE WHEN state = :new THEN created_at ELSE due END, id
             LIMIT :limit"
        ))?;
        let args = named_params! {
            ":deck": deck,
            ":tag": tag,
            ":limit": limit,
            ":now": now.timestamp(),
            ":day_start": day_start.timestamp(),
            ":new_per_day": new_per_day,
            ":new": STATE_NEW,
        };
        stmt.query_map(args, card)?.collect()
    }

    /// Schedules card `id` with `rating` and logs the review, in one transaction. Returns the rescheduled card and its accepted answers, or None if there is no such card.
    pub fn review(
        &self,
        id: i64,
        fsrs: &FSRS,
        rating: Rating,
        now: DateTime<Utc>,
    ) -> rusqlite::Result<Option<(FsrsCard, Vec<String>)>> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        let Some((card, answers)) = tx
            .query_row(
                "SELECT due, stability, difficulty, elapsed_days, scheduled_days,
                        reps, lapses, state, last_review, answers
                 FROM cards WHERE id = ?1",
                [id],
                |r| Ok((fsrs_card(r)?, from_json(&r.get::<_, String>(9)?))),
            )
            .optional()?
        else {
            return Ok(None);
        };
        let next = fsrs.next(card, now, rating);
        let c = &next.card;
        tx.execute(
            "UPDATE cards SET due = ?2, stability = ?3, difficulty = ?4, elapsed_days = ?5,
                scheduled_days = ?6, reps = ?7, lapses = ?8, state = ?9, last_review = ?10
             WHERE id = ?1",
            params![
                id,
                c.due.timestamp(),
                c.stability,
                c.difficulty,
                c.elapsed_days,
                c.scheduled_days,
                c.reps,
                c.lapses,
                c.state as i64,
                c.last_review.timestamp()
            ],
        )?;
        let log = &next.review_log;
        tx.execute(
            "INSERT INTO review_log (card_id, rating, state, elapsed_days, scheduled_days, reviewed_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                id,
                log.rating as i64,
                log.state as i64,
                log.elapsed_days,
                log.scheduled_days,
                log.reviewed_date.timestamp()
            ],
        )?;
        tx.commit()?;
        Ok(Some((next.card, answers)))
    }

    /// Counts per deck; `new_today` uses the same cap as `due_cards`.
    pub fn list_decks(
        &self,
        now: DateTime<Utc>,
        day_start: DateTime<Utc>,
        new_per_day: u32,
    ) -> rusqlite::Result<Vec<DeckSummary>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(&format!(
            "SELECT deck, COUNT(*), SUM(state = :new), SUM(state != :new AND due <= :now),
                {cap}, MIN(SUM(state = :new), MAX(0, {LEFT_TODAY}))
             FROM cards AS c GROUP BY deck ORDER BY deck",
            cap = cap!()
        ))?;
        let args = named_params! {
            ":now": now.timestamp(),
            ":day_start": day_start.timestamp(),
            ":new_per_day": new_per_day,
            ":new": STATE_NEW,
        };
        stmt.query_map(args, |r| {
            Ok(DeckSummary {
                deck: r.get(0)?,
                total: r.get(1)?,
                new: r.get(2)?,
                due: r.get(3)?,
                new_per_day: r.get(4)?,
                new_today: r.get(5)?,
            })
        })?
        .collect()
    }

    /// Stats per deck with a card in `deck` or with `tag`, over reviews since `since`, sorted by deck. Forecast day `i` ends at `day_ends[i]`.
    pub fn stats(
        &self,
        deck: Option<&str>,
        tag: Option<&str>,
        since: DateTime<Utc>,
        day_ends: [DateTime<Utc>; 7],
    ) -> rusqlite::Result<Vec<DeckStats>> {
        let conn = self.conn.lock().unwrap();
        // One row per card; the decks are summed below.
        let mut stmt = conn.prepare(
            "SELECT c.deck, COALESCE(l.reviews, 0), COALESCE(l.passed, 0),
                COALESCE(l.past_learning, 0), c.state, c.scheduled_days, c.due
             FROM cards c LEFT JOIN (
                SELECT card_id, COUNT(*) AS reviews,
                    SUM(state = :review AND rating != :again) AS passed,
                    SUM(state = :review) AS past_learning
                FROM review_log WHERE reviewed_at >= :since GROUP BY card_id
             ) l ON l.card_id = c.id
             WHERE (:deck IS NULL OR c.deck = :deck)
               AND (:tag IS NULL OR EXISTS (SELECT 1 FROM json_each(c.tags) WHERE value = :tag))
             ORDER BY c.deck",
        )?;
        let args = named_params! {
            ":deck": deck,
            ":tag": tag,
            ":since": since.timestamp(),
            ":review": STATE_REVIEW,
            ":again": RATING_AGAIN,
        };
        let cards = stmt
            .query_map(args, |r| {
                let mut s = Stats::new(r.get(1)?, r.get(2)?, r.get(3)?);
                let fsrs_state = state(r.get(4)?);
                let due: i64 = r.get(6)?;
                // Overdue cards fall in day 0, as it ends first.
                let due_day = day_ends.iter().position(|end| due < end.timestamp());
                s.add_card(
                    Stage::of(fsrs_state, r.get(5)?),
                    due_day.filter(|_| fsrs_state != State::New),
                );
                Ok((r.get::<_, String>(0)?, s))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(cards
            .chunk_by(|a, b| a.0 == b.0)
            .map(|deck| DeckStats {
                deck: deck[0].0.clone(),
                stats: deck.iter().map(|(_, s)| s).sum(),
            })
            .collect())
    }

    /// Up to `STRUGGLING_MAX` Struggling Cards in `deck` or with `tag`, most Lapses first, then by id.
    pub fn struggling(
        &self,
        deck: Option<&str>,
        tag: Option<&str>,
    ) -> rusqlite::Result<Vec<StrugglingCard>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT id, deck, prompt, lapses FROM cards
             WHERE lapses >= :min_lapses
               AND (:deck IS NULL OR deck = :deck)
               AND (:tag IS NULL OR EXISTS (SELECT 1 FROM json_each(tags) WHERE value = :tag))
             ORDER BY lapses DESC, id LIMIT :max",
        )?;
        let args = named_params! {
            ":deck": deck,
            ":tag": tag,
            ":min_lapses": STRUGGLING_LAPSES,
            ":max": STRUGGLING_MAX,
        };
        stmt.query_map(args, |r| {
            Ok(StrugglingCard {
                id: r.get(0)?,
                deck: r.get(1)?,
                prompt: r.get(2)?,
                lapses: r.get(3)?,
            })
        })?
        .collect()
    }
}

fn json(v: &[String]) -> String {
    serde_json::to_string(v).unwrap()
}

/// Reads the first seven columns as `id, deck, prompt, answers, tags, state, scheduled_days`.
fn card(r: &Row) -> rusqlite::Result<Card> {
    Ok(Card {
        id: r.get(0)?,
        deck: r.get(1)?,
        prompt: r.get(2)?,
        answers: from_json(&r.get::<_, String>(3)?),
        tags: from_json(&r.get::<_, String>(4)?),
        stage: Stage::of(state(r.get(5)?), r.get(6)?),
    })
}

/// Reads the first nine columns, in `cards` order from `due`, as an rs-fsrs card.
fn fsrs_card(r: &Row) -> rusqlite::Result<FsrsCard> {
    let time = |i| r.get(i).map(|t| DateTime::from_timestamp(t, 0).unwrap());
    Ok(FsrsCard {
        due: time(0)?,
        stability: r.get(1)?,
        difficulty: r.get(2)?,
        elapsed_days: r.get(3)?,
        scheduled_days: r.get(4)?,
        reps: r.get(5)?,
        lapses: r.get(6)?,
        state: state(r.get(7)?),
        last_review: time(8)?,
    })
}

/// The rs-fsrs state stored as `v` in a `state` column.
fn state(v: i64) -> State {
    match v {
        STATE_NEW => State::New,
        STATE_LEARNING => State::Learning,
        STATE_REVIEW => State::Review,
        _ => State::Relearning,
    }
}

// Only this module writes these columns, always from `json`.
fn from_json(s: &str) -> Vec<String> {
    serde_json::from_str(s).unwrap()
}
