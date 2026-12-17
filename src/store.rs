use std::{path::Path, sync::Mutex};

use chrono::{DateTime, SecondsFormat, Utc};
use rs_fsrs::{Card as FsrsCard, FSRS, Rating, State};
use rusqlite::{
    Connection, OptionalExtension, Row, functions::FunctionFlags, named_params, params,
};

use crate::tools::{
    AddedItem, CardRef, CardStatus, DeckSummary, Direction, DueCard, Item, ItemCards, NewItem,
    Stage, StatsResult, StrugglingCard, UndoResult,
};

/// The `state` column value of a never reviewed Card.
const STATE_NEW: i64 = State::New as i64;
/// The `state` column value of a Card past learning.
const STATE_REVIEW: i64 = State::Review as i64;
/// A Struggling Card has at least this many Lapses.
const STRUGGLING_LAPSES: i64 = 3;
/// `get_stats` lists at most this many Struggling Cards.
const STRUGGLING_MAX: i64 = 10;
/// `get_stats` lists at most this many failed Responses per Struggling Card.
const STRUGGLING_RESPONSES: i64 = 3;
/// Matches an Item `i` in Deck `:deck` and with Tag `:tag`, each filter off when null.
const IN_DECK_WITH_TAG: &str = "(:deck IS NULL OR i.deck = :deck)
    AND (:tag IS NULL OR EXISTS (SELECT 1 FROM json_each(i.tags) WHERE value = :tag))";
/// A Card `c`'s failed Reviews `r` that have a Response, newest first.
const FAILED_RESPONSES: &str = "FROM reviews r
    WHERE r.card_id = c.id AND NOT r.pass AND r.response IS NOT NULL ORDER BY r.id DESC";
/// Matches a New Item `i`, with `:new` bound to `STATE_NEW`.
const IS_NEW_ITEM: &str =
    "NOT EXISTS (SELECT 1 FROM cards n WHERE n.item_id = i.id AND n.state != :new)";

/// Schema steps, applied in order, public so tests can build an older database. `user_version` holds how many have run. Timestamps are UTC unix seconds. FSRS columns default to rs-fsrs's `Card::default()`, and state 0 is `State::New`.
pub const MIGRATIONS: &[&str] = &["
    -- `fields` is the Item's `ItemFields` as JSON; `kind` and `written_form` repeat it for the unique key.
    CREATE TABLE items (
        id INTEGER PRIMARY KEY,
        deck TEXT NOT NULL,
        kind TEXT NOT NULL,
        written_form TEXT NOT NULL,
        fields TEXT NOT NULL,
        tags TEXT NOT NULL,
        created_at INTEGER NOT NULL,
        UNIQUE (deck, kind, written_form)
    );
    CREATE TABLE cards (
        id INTEGER PRIMARY KEY,
        item_id INTEGER NOT NULL REFERENCES items(id) ON DELETE CASCADE,
        direction TEXT NOT NULL,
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
        UNIQUE (item_id, direction)
    );
    -- One row per Review: the Card's FSRS state and interval before and after it.
    CREATE TABLE reviews (
        id INTEGER PRIMARY KEY,
        card_id INTEGER NOT NULL REFERENCES cards(id) ON DELETE CASCADE,
        reviewed_at INTEGER NOT NULL,
        pass INTEGER NOT NULL,
        state_before INTEGER NOT NULL,
        state_after INTEGER NOT NULL,
        elapsed_days INTEGER NOT NULL,
        scheduled_days_before INTEGER NOT NULL,
        scheduled_days_after INTEGER NOT NULL
    );
    CREATE INDEX reviews_card ON reviews(card_id);
    CREATE TABLE deck_settings (
        deck TEXT PRIMARY KEY,
        new_per_day INTEGER NOT NULL CHECK (new_per_day >= 0)
    );
", "
    ALTER TABLE items ADD COLUMN suspended INTEGER NOT NULL DEFAULT 0;
", "
    -- The rest of the Card's FSRS state before each Review, so it can be undone. Null for Reviews recorded before this step.
    ALTER TABLE reviews ADD COLUMN due_before INTEGER;
    ALTER TABLE reviews ADD COLUMN stability_before REAL;
    ALTER TABLE reviews ADD COLUMN difficulty_before REAL;
    ALTER TABLE reviews ADD COLUMN elapsed_days_before INTEGER;
    ALTER TABLE reviews ADD COLUMN reps_before INTEGER;
    ALTER TABLE reviews ADD COLUMN lapses_before INTEGER;
    ALTER TABLE reviews ADD COLUMN last_review_before INTEGER;
", "
    UPDATE cards SET direction = 'recall' WHERE direction = 'production';
", "
    -- What the learner typed for the Review, trimmed. Null when nothing was typed, and for Reviews recorded before this step.
    ALTER TABLE reviews ADD COLUMN response TEXT;
"];

/// Why `Store::undo_review` refused a Review.
#[derive(Debug)]
pub enum UndoRefusal {
    UnknownId,
    RecordedBeforeUndo,
    NotLatest,
}

/// A Card rescheduled by `Store::review`, with the id of the Review recorded.
pub struct Reviewed {
    pub card: FsrsCard,
    pub direction: Direction,
    pub item: Item,
    pub review_id: i64,
}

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
        // SQLite's own `lower` folds ASCII only.
        conn.create_scalar_function(
            "unicode_lower",
            1,
            FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC,
            |ctx| Ok(ctx.get::<String>(0)?.to_lowercase()),
        )?;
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

    /// Inserts already validated Items into `deck`, each with a New Card per direction, all or nothing.
    pub fn add_items(
        &self,
        deck: &str,
        items: Vec<NewItem>,
        now: DateTime<Utc>,
    ) -> rusqlite::Result<Vec<AddedItem>> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        let mut added = vec![];
        for NewItem { fields, tags } in items {
            tx.execute(
                "INSERT INTO items (deck, kind, written_form, fields, tags, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    deck,
                    fields.kind(),
                    fields.written_form(),
                    serde_json::to_string(&fields).unwrap(),
                    serde_json::to_string(&tags).unwrap(),
                    now.timestamp()
                ],
            )?;
            let item_id = tx.last_insert_rowid();
            let mut cards = vec![];
            for direction in fields.directions() {
                tx.execute(
                    "INSERT INTO cards (item_id, direction, created_at, due, last_review)
                     VALUES (?1, ?2, ?3, ?3, ?3)",
                    params![item_id, direction.as_str(), now.timestamp()],
                )?;
                cards.push(CardRef {
                    id: tx.last_insert_rowid(),
                    direction,
                });
            }
            added.push(AddedItem {
                item: Item {
                    id: item_id,
                    deck: deck.into(),
                    fields,
                    tags,
                },
                cards,
            });
        }
        tx.commit()?;
        Ok(added)
    }

    /// The id of the Item in `deck` with this kind and Written Form, if any.
    pub fn item_id(
        &self,
        deck: &str,
        kind: &str,
        written_form: &str,
    ) -> rusqlite::Result<Option<i64>> {
        self.conn
            .lock()
            .unwrap()
            .query_row(
                "SELECT id FROM items WHERE deck = ?1 AND kind = ?2 AND written_form = ?3",
                params![deck, kind, written_form],
                |r| r.get(0),
            )
            .optional()
    }

    /// Sets `deck`'s own Daily New-Item Cap, or clears it with None.
    pub fn set_deck_new_per_day(&self, deck: &str, cap: Option<u32>) -> rusqlite::Result<()> {
        let conn = self.conn.lock().unwrap();
        match cap {
            Some(n) => conn.execute(
                "INSERT INTO deck_settings (deck, new_per_day) VALUES (?1, ?2)
                 ON CONFLICT (deck) DO UPDATE SET new_per_day = excluded.new_per_day",
                params![deck, n],
            ),
            None => conn.execute("DELETE FROM deck_settings WHERE deck = ?1", [deck]),
        }?;
        Ok(())
    }

    /// Every Deck with an Item, by name, with the cap it uses: its own, else `new_per_day`.
    pub fn list_decks(
        &self,
        now: DateTime<Utc>,
        new_per_day: u32,
    ) -> rusqlite::Result<Vec<DeckSummary>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(&format!(
            "SELECT i.deck, COUNT(*), SUM({IS_NEW_ITEM}),
                    (SELECT COUNT(*) FROM cards c JOIN items t ON t.id = c.item_id
                     WHERE t.deck = i.deck AND NOT t.suspended AND c.state != :new AND c.due <= :now),
                    s.new_per_day
             FROM items i LEFT JOIN deck_settings s ON s.deck = i.deck
             GROUP BY i.deck ORDER BY i.deck"
        ))?;
        let args = named_params! { ":now": now.timestamp(), ":new": STATE_NEW };
        stmt.query_map(args, |r| {
            let own: Option<i64> = r.get(4)?;
            Ok(DeckSummary {
                deck: r.get(0)?,
                items: r.get(1)?,
                new_items: r.get(2)?,
                due: r.get(3)?,
                new_per_day: own.unwrap_or(new_per_day.into()),
                own: own.is_some(),
            })
        })?
        .collect()
    }

    /// Cards to quiz now, optionally only in `deck` and with `tag`, never of a Suspended Item: reviewed Cards due at or before `now`, oldest due first, then New Cards in the order their Items were added. Leaves out Cards with a Sibling Card reviewed since `day_start`. A New Item is offered through its meaning, basic or concept Card only, and only while its Deck has introduced fewer Items since `day_start` than its cap, its own or `new_per_day`. Each Card carries its newest failed Response.
    pub fn due_cards(
        &self,
        deck: Option<&str>,
        tag: Option<&str>,
        limit: u32,
        now: DateTime<Utc>,
        day_start: DateTime<Utc>,
        new_per_day: u32,
    ) -> rusqlite::Result<Vec<DueCard>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(&format!(
            "WITH introduced AS (
                 SELECT deck, COUNT(*) AS n FROM (
                     SELECT i.deck FROM items i JOIN cards s ON s.item_id = i.id
                     JOIN reviews r ON r.card_id = s.id
                     GROUP BY i.id HAVING MIN(r.reviewed_at) >= :day_start)
                 GROUP BY deck),
             candidates AS (
                 SELECT c.id, c.direction, c.state, c.scheduled_days, c.due,
                        i.id AS item_id, i.deck, i.fields, i.tags, i.created_at,
                        {IS_NEW_ITEM} AS new_item
                 FROM cards c JOIN items i ON i.id = c.item_id
                 WHERE (c.state = :new OR c.due <= :now) AND NOT i.suspended AND {IN_DECK_WITH_TAG}
                   AND NOT EXISTS (SELECT 1 FROM cards s JOIN reviews r ON r.card_id = s.id
                                   WHERE s.item_id = c.item_id AND s.id != c.id
                                     AND r.reviewed_at >= :day_start)),
             ranked AS (
                 SELECT *, ROW_NUMBER() OVER (PARTITION BY deck, new_item
                                              ORDER BY created_at, item_id) AS n
                 FROM candidates
                 WHERE NOT new_item OR direction IN (:meaning, :basic, :concept))
             SELECT c.id, c.direction, c.item_id, c.deck, c.fields, c.tags, c.state, c.scheduled_days,
                    (SELECT r.response {FAILED_RESPONSES} LIMIT 1)
             FROM ranked c LEFT JOIN introduced t ON t.deck = c.deck
             WHERE NOT c.new_item
                OR c.n <= COALESCE((SELECT new_per_day FROM deck_settings s WHERE s.deck = c.deck),
                                   :new_per_day) - COALESCE(t.n, 0)
             ORDER BY c.state = :new, CASE WHEN c.state = :new THEN c.created_at ELSE c.due END,
                      c.item_id, c.id
             LIMIT :limit"
        ))?;
        let args = named_params! {
            ":deck": deck,
            ":tag": tag,
            ":limit": limit,
            ":now": now.timestamp(),
            ":day_start": day_start.timestamp(),
            ":new": STATE_NEW,
            ":new_per_day": new_per_day,
            ":meaning": Direction::Meaning.as_str(),
            ":basic": Direction::Basic.as_str(),
            ":concept": Direction::Concept.as_str(),
        };
        stmt.query_map(args, |r| {
            let direction = Direction::parse(&r.get::<_, String>(1)?);
            let item = item(r, 2)?;
            Ok(DueCard {
                id: r.get(0)?,
                direction,
                answers: item.fields.answers(direction),
                item,
                stage: Stage::of(state(r.get(6)?), r.get(7)?),
                latest_failed_response: r.get(8)?,
            })
        })?
        .collect()
    }

    /// Schedules Card `id` with `rating` and records the Review with the Card's state before it and the learner's `response`, all or nothing. Returns the rescheduled Card, or None if there is no such Card.
    pub fn review(
        &self,
        id: i64,
        fsrs: &FSRS,
        rating: Rating,
        response: Option<&str>,
        now: DateTime<Utc>,
    ) -> rusqlite::Result<Option<Reviewed>> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        let Some((card, direction, item)) = tx
            .query_row(
                "SELECT c.due, c.stability, c.difficulty, c.elapsed_days, c.scheduled_days,
                        c.reps, c.lapses, c.state, c.last_review, c.direction,
                        i.id, i.deck, i.fields, i.tags
                 FROM cards c JOIN items i ON i.id = c.item_id WHERE c.id = ?1",
                [id],
                |r| {
                    Ok((
                        fsrs_card(r)?,
                        Direction::parse(&r.get::<_, String>(9)?),
                        item(r, 10)?,
                    ))
                },
            )
            .optional()?
        else {
            return Ok(None);
        };
        let next = fsrs.next(card.clone(), now, rating).card;
        set_card(&tx, id, &next)?;
        tx.execute(
            "INSERT INTO reviews (card_id, reviewed_at, pass, state_before, state_after,
                elapsed_days, scheduled_days_before, scheduled_days_after, due_before,
                stability_before, difficulty_before, elapsed_days_before, reps_before,
                lapses_before, last_review_before, response)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)",
            params![
                id,
                now.timestamp(),
                rating != Rating::Again,
                card.state as i64,
                next.state as i64,
                next.elapsed_days,
                card.scheduled_days,
                next.scheduled_days,
                card.due.timestamp(),
                card.stability,
                card.difficulty,
                card.elapsed_days,
                card.reps,
                card.lapses,
                card.last_review.timestamp(),
                response
            ],
        )?;
        let review_id = tx.last_insert_rowid();
        tx.commit()?;
        Ok(Some(Reviewed {
            card: next,
            direction,
            item,
            review_id,
        }))
    }

    /// Puts Review `id`'s Card back as it was before it and deletes the Review, all or nothing. Refuses a Review that is unknown, recorded before undo existed, or not its Card's latest.
    pub fn undo_review(&self, id: i64) -> rusqlite::Result<Result<UndoResult, UndoRefusal>> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        let Some((card_id, before, has_later_review)) = tx
            .query_row(
                "SELECT r.due_before, r.stability_before, r.difficulty_before,
                        r.elapsed_days_before, r.scheduled_days_before, r.reps_before,
                        r.lapses_before, r.state_before, r.last_review_before, r.card_id,
                        EXISTS (SELECT 1 FROM reviews l WHERE l.card_id = r.card_id
                                AND (l.reviewed_at, l.id) > (r.reviewed_at, r.id))
                 FROM reviews r WHERE r.id = ?1",
                [id],
                |r| {
                    let before = match r.get::<_, Option<i64>>(0)? {
                        Some(_) => Some(fsrs_card(r)?),
                        None => None,
                    };
                    Ok((r.get::<_, i64>(9)?, before, r.get::<_, bool>(10)?))
                },
            )
            .optional()?
        else {
            return Ok(Err(UndoRefusal::UnknownId));
        };
        let Some(before) = before else {
            return Ok(Err(UndoRefusal::RecordedBeforeUndo));
        };
        if has_later_review {
            return Ok(Err(UndoRefusal::NotLatest));
        }
        set_card(&tx, card_id, &before)?;
        tx.execute("DELETE FROM reviews WHERE id = ?1", [id])?;
        let item = tx.query_row(
            "SELECT i.id, i.deck, i.fields, i.tags FROM items i JOIN cards c ON c.item_id = i.id
             WHERE c.id = ?1",
            [card_id],
            |r| item(r, 0),
        )?;
        let review_id = tx
            .query_row(
                "SELECT id FROM reviews WHERE card_id = ?1 ORDER BY reviewed_at DESC, id DESC LIMIT 1",
                [card_id],
                |r| r.get(0),
            )
            .optional()?;
        tx.commit()?;
        let stage = Stage::of(before.state, before.scheduled_days);
        Ok(Ok(UndoResult {
            card_id,
            item,
            due: next_due(stage, before.due),
            stage,
            review_id,
        }))
    }

    /// Stats over Cards in `deck` and with `tag`, counting Reviews since `since`, with Suspended Items left out of SRS Stages and the forecast. Forecast day `i` ends at `day_ends[i]`.
    pub fn stats(
        &self,
        deck: Option<&str>,
        tag: Option<&str>,
        since: DateTime<Utc>,
        day_ends: [DateTime<Utc>; 7],
    ) -> rusqlite::Result<StatsResult> {
        let conn = self.conn.lock().unwrap();
        // One row per Card, summed below.
        let mut stmt = conn.prepare(&format!(
            "SELECT i.deck, COALESCE(r.reviews, 0), COALESCE(r.passed, 0),
                    COALESCE(r.past_learning, 0), i.kind, c.direction,
                    c.state, c.scheduled_days, c.due, i.suspended
             FROM cards c JOIN items i ON i.id = c.item_id LEFT JOIN (
                SELECT card_id, COUNT(*) AS reviews,
                       SUM(state_before = :review AND pass) AS passed,
                       SUM(state_before = :review) AS past_learning
                FROM reviews WHERE reviewed_at >= :since GROUP BY card_id
             ) r ON r.card_id = c.id
             WHERE {IN_DECK_WITH_TAG}"
        ))?;
        let args = named_params! {
            ":deck": deck,
            ":tag": tag,
            ":since": since.timestamp(),
            ":review": STATE_REVIEW,
        };
        let mut rows = stmt.query(args)?;
        let mut s = StatsResult::default();
        while let Some(r) = rows.next()? {
            let fsrs_state = state(r.get(6)?);
            // A Suspended Item's Cards count only toward Reviews and Retention.
            let active = !r.get::<_, bool>(9)?;
            let stage = active.then_some(Stage::of(fsrs_state, r.get(7)?));
            let due: i64 = r.get(8)?;
            // Overdue Cards fall in day 0, as it ends first.
            let due_day = day_ends
                .iter()
                .position(|end| due < end.timestamp())
                .filter(|_| active && fsrs_state != State::New);
            let (reviews, passed, past_learning) = (r.get(1)?, r.get(2)?, r.get(3)?);
            for stats in [
                &mut s.total,
                s.decks.entry(r.get(0)?).or_default(),
                s.kinds.entry(r.get(4)?).or_default(),
                s.directions.entry(r.get(5)?).or_default(),
            ] {
                stats.add_card(stage, due_day, reviews, passed, past_learning);
            }
        }
        Ok(s)
    }

    /// Up to `STRUGGLING_MAX` Struggling Cards in `deck` and with `tag`, never of a Suspended Item, most Lapses first, then by id.
    pub fn struggling(
        &self,
        deck: Option<&str>,
        tag: Option<&str>,
    ) -> rusqlite::Result<Vec<StrugglingCard>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(&format!(
            "SELECT c.id, c.direction, c.lapses, i.id, i.deck, i.fields, i.tags,
                    (SELECT json_group_array(response ORDER BY id DESC) FROM (
                        SELECT r.id, r.response {FAILED_RESPONSES} LIMIT :max_responses))
             FROM cards c JOIN items i ON i.id = c.item_id
             WHERE c.lapses >= :min_lapses AND NOT i.suspended AND {IN_DECK_WITH_TAG}
             ORDER BY c.lapses DESC, c.id LIMIT :max"
        ))?;
        let args = named_params! {
            ":deck": deck,
            ":tag": tag,
            ":min_lapses": STRUGGLING_LAPSES,
            ":max": STRUGGLING_MAX,
            ":max_responses": STRUGGLING_RESPONSES,
        };
        stmt.query_map(args, |r| {
            Ok(StrugglingCard {
                id: r.get(0)?,
                direction: Direction::parse(&r.get::<_, String>(1)?),
                lapses: r.get(2)?,
                item: item(r, 3)?,
                failed_responses: serde_json::from_str(&r.get::<_, String>(7)?).unwrap(),
            })
        })?
        .collect()
    }
    /// Item `id`, if there is one.
    pub fn item(&self, id: i64) -> rusqlite::Result<Option<Item>> {
        self.conn
            .lock()
            .unwrap()
            .query_row(
                "SELECT id, deck, fields, tags FROM items WHERE id = ?1",
                [id],
                |r| item(r, 0),
            )
            .optional()
    }

    /// Saves an already validated `item`'s fields and tags, and `suspended` unless None, adds the Cards its fields now need as New and deletes those they no longer need with their Reviews, all or nothing.
    pub fn update_item(
        &self,
        item: Item,
        suspended: Option<bool>,
        now: DateTime<Utc>,
    ) -> rusqlite::Result<ItemCards> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        let suspended = tx.query_row(
            "UPDATE items SET written_form = ?2, fields = ?3, tags = ?4,
                suspended = COALESCE(?5, suspended) WHERE id = ?1 RETURNING suspended",
            params![
                item.id,
                item.fields.written_form(),
                serde_json::to_string(&item.fields).unwrap(),
                serde_json::to_string(&item.tags).unwrap(),
                suspended
            ],
            |r| r.get(0),
        )?;
        let directions: Vec<_> = item
            .fields
            .directions()
            .iter()
            .map(|d| d.as_str())
            .collect();
        tx.execute(
            "DELETE FROM cards WHERE item_id = ?1 AND direction NOT IN (SELECT value FROM json_each(?2))",
            params![item.id, serde_json::to_string(&directions).unwrap()],
        )?;
        for direction in directions {
            tx.execute(
                "INSERT OR IGNORE INTO cards (item_id, direction, created_at, due, last_review)
                 VALUES (?1, ?2, ?3, ?3, ?3)",
                params![item.id, direction, now.timestamp()],
            )?;
        }
        let updated = item_cards(&tx, item, suspended)?;
        tx.commit()?;
        Ok(updated)
    }

    /// Deletes Item `id` with its Cards and their Reviews. Returns false if there is no such Item.
    pub fn delete_item(&self, id: i64) -> rusqlite::Result<bool> {
        let conn = self.conn.lock().unwrap();
        Ok(conn.execute("DELETE FROM items WHERE id = ?1", [id])? > 0)
    }

    /// Items whose text fields contain `query` ignoring case, optionally only in `deck`, of `kind`, with `tag` and `suspended` or not, oldest first, each with its Cards.
    pub fn find_items(
        &self,
        query: Option<&str>,
        deck: Option<&str>,
        kind: Option<&str>,
        tag: Option<&str>,
        suspended: Option<bool>,
        limit: u32,
    ) -> rusqlite::Result<Vec<ItemCards>> {
        let conn = self.conn.lock().unwrap();
        let items = conn
            .prepare(&format!(
                "SELECT i.id, i.deck, i.fields, i.tags, i.suspended FROM items i
                 WHERE {IN_DECK_WITH_TAG} AND (:kind IS NULL OR i.kind = :kind)
                   AND (:suspended IS NULL OR i.suspended = :suspended)
                   AND (:query IS NULL OR EXISTS (
                       SELECT 1 FROM json_tree(i.fields)
                       WHERE type = 'text' AND key IS NOT 'kind'
                         AND instr(unicode_lower(value), unicode_lower(:query)) > 0))
                 ORDER BY i.id LIMIT :limit"
            ))?
            .query_map(
                named_params! {
                    ":query": query,
                    ":deck": deck,
                    ":kind": kind,
                    ":tag": tag,
                    ":suspended": suspended,
                    ":limit": limit,
                },
                |r| Ok((item(r, 0)?, r.get(4)?)),
            )?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        items
            .into_iter()
            .map(|(i, suspended)| item_cards(&conn, i, suspended))
            .collect()
    }
}

/// `item` with whether it is `suspended` and each of its Cards, in the order they were made.
fn item_cards(conn: &Connection, item: Item, suspended: bool) -> rusqlite::Result<ItemCards> {
    let cards = conn
        .prepare("SELECT id, direction, state, scheduled_days, due FROM cards WHERE item_id = ?1 ORDER BY id")?
        .query_map([item.id], |r| {
            let stage = Stage::of(state(r.get(2)?), r.get(3)?);
            let due = DateTime::from_timestamp(r.get(4)?, 0).unwrap();
            Ok(CardStatus {
                id: r.get(0)?,
                direction: Direction::parse(&r.get::<_, String>(1)?),
                stage,
                due: next_due(stage, due),
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(ItemCards {
        item,
        suspended,
        cards,
    })
}

/// When a Card in SRS Stage `stage` is next due, UTC, RFC 3339, or None for a New Card.
fn next_due(stage: Stage, due: DateTime<Utc>) -> Option<String> {
    (stage != Stage::New).then(|| due.to_rfc3339_opts(SecondsFormat::Secs, true))
}

/// Writes rs-fsrs Card `card`'s state to Card `id`.
fn set_card(conn: &Connection, id: i64, card: &FsrsCard) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE cards SET due = ?2, stability = ?3, difficulty = ?4, elapsed_days = ?5,
            scheduled_days = ?6, reps = ?7, lapses = ?8, state = ?9, last_review = ?10
         WHERE id = ?1",
        params![
            id,
            card.due.timestamp(),
            card.stability,
            card.difficulty,
            card.elapsed_days,
            card.scheduled_days,
            card.reps,
            card.lapses,
            card.state as i64,
            card.last_review.timestamp()
        ],
    )?;
    Ok(())
}

/// Reads columns `id, deck, fields, tags` of `items`, from column `at`.
fn item(r: &Row, at: usize) -> rusqlite::Result<Item> {
    Ok(Item {
        id: r.get(at)?,
        deck: r.get(at + 1)?,
        fields: from_json(&r.get::<_, String>(at + 2)?),
        tags: from_json(&r.get::<_, String>(at + 3)?),
    })
}

/// Reads the first nine columns, in `cards` order from `due`, as an rs-fsrs Card.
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
        1 => State::Learning,
        2 => State::Review,
        _ => State::Relearning,
    }
}

// Only this module writes these columns, always from serde_json.
fn from_json<T: serde::de::DeserializeOwned>(s: &str) -> T {
    serde_json::from_str(s).unwrap()
}
