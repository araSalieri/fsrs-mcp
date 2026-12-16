use std::{path::Path, sync::Mutex};

use chrono::{DateTime, Utc};
use rs_fsrs::{Card as FsrsCard, FSRS, Rating, State};
use rusqlite::{Connection, OptionalExtension, Row, named_params, params};

use crate::tools::{AddedItem, CardRef, DeckSummary, Direction, DueCard, Item, NewItem, Stage};

/// The `state` column value of a never reviewed Card.
const STATE_NEW: i64 = State::New as i64;

/// Schema steps, applied in order. `user_version` holds how many have run. Timestamps are UTC unix seconds. FSRS columns default to rs-fsrs's `Card::default()`, and state 0 is `State::New`.
const MIGRATIONS: &[&str] = &["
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
"];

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
        let mut stmt = conn.prepare(
            "SELECT i.deck, COUNT(*),
                    SUM(NOT EXISTS (SELECT 1 FROM cards c WHERE c.item_id = i.id AND c.state != :new)),
                    (SELECT COUNT(*) FROM cards c JOIN items t ON t.id = c.item_id
                     WHERE t.deck = i.deck AND c.state != :new AND c.due <= :now),
                    s.new_per_day
             FROM items i LEFT JOIN deck_settings s ON s.deck = i.deck
             GROUP BY i.deck ORDER BY i.deck",
        )?;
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

    /// Cards to quiz now, optionally only in `deck` and with `tag`: reviewed Cards due at or before `now`, oldest due first, then New Cards in the order their Items were added. Leaves out Cards with a Sibling Card reviewed since `day_start`. A New Item is offered through its meaning (or basic) Card only, and only while its Deck has introduced fewer Items since `day_start` than its cap, its own or `new_per_day`.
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
        let mut stmt = conn.prepare(
            "WITH introduced AS (
                 SELECT deck, COUNT(*) AS n FROM (
                     SELECT i.deck FROM items i JOIN cards s ON s.item_id = i.id
                     JOIN reviews r ON r.card_id = s.id
                     GROUP BY i.id HAVING MIN(r.reviewed_at) >= :day_start)
                 GROUP BY deck),
             candidates AS (
                 SELECT c.id, c.direction, c.state, c.scheduled_days, c.due,
                        i.id AS item_id, i.deck, i.fields, i.tags, i.created_at,
                        NOT EXISTS (SELECT 1 FROM cards s
                                    WHERE s.item_id = i.id AND s.state != :new) AS new_item
                 FROM cards c JOIN items i ON i.id = c.item_id
                 WHERE (c.state = :new OR c.due <= :now) AND (:deck IS NULL OR i.deck = :deck)
                   AND NOT EXISTS (SELECT 1 FROM cards s JOIN reviews r ON r.card_id = s.id
                                   WHERE s.item_id = c.item_id AND s.id != c.id
                                     AND r.reviewed_at >= :day_start)
                   AND (:tag IS NULL OR EXISTS (SELECT 1 FROM json_each(i.tags) WHERE value = :tag))),
             ranked AS (
                 SELECT *, ROW_NUMBER() OVER (PARTITION BY deck, new_item
                                              ORDER BY created_at, item_id) AS n
                 FROM candidates
                 WHERE NOT new_item OR direction IN ('meaning', 'basic'))
             SELECT c.id, c.direction, c.item_id, c.deck, c.fields, c.tags, c.state, c.scheduled_days
             FROM ranked c LEFT JOIN introduced t ON t.deck = c.deck
             WHERE NOT c.new_item
                OR c.n <= COALESCE((SELECT new_per_day FROM deck_settings s WHERE s.deck = c.deck),
                                   :new_per_day) - COALESCE(t.n, 0)
             ORDER BY c.state = :new, CASE WHEN c.state = :new THEN c.created_at ELSE c.due END,
                      c.item_id, c.id
             LIMIT :limit",
        )?;
        let args = named_params! {
            ":deck": deck,
            ":tag": tag,
            ":limit": limit,
            ":now": now.timestamp(),
            ":day_start": day_start.timestamp(),
            ":new": STATE_NEW,
            ":new_per_day": new_per_day,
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
            })
        })?
        .collect()
    }

    /// Schedules Card `id` with `rating` and records the Review, all or nothing. Returns the rescheduled Card with its direction and Item, or None if there is no such Card.
    pub fn review(
        &self,
        id: i64,
        fsrs: &FSRS,
        rating: Rating,
        now: DateTime<Utc>,
    ) -> rusqlite::Result<Option<(FsrsCard, Direction, Item)>> {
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
        tx.execute(
            "UPDATE cards SET due = ?2, stability = ?3, difficulty = ?4, elapsed_days = ?5,
                scheduled_days = ?6, reps = ?7, lapses = ?8, state = ?9, last_review = ?10
             WHERE id = ?1",
            params![
                id,
                next.due.timestamp(),
                next.stability,
                next.difficulty,
                next.elapsed_days,
                next.scheduled_days,
                next.reps,
                next.lapses,
                next.state as i64,
                next.last_review.timestamp()
            ],
        )?;
        tx.execute(
            "INSERT INTO reviews (card_id, reviewed_at, pass, state_before, state_after,
                elapsed_days, scheduled_days_before, scheduled_days_after)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                id,
                now.timestamp(),
                rating != Rating::Again,
                card.state as i64,
                next.state as i64,
                next.elapsed_days,
                card.scheduled_days,
                next.scheduled_days
            ],
        )?;
        tx.commit()?;
        Ok(Some((next, direction, item)))
    }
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
