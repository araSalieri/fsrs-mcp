use std::{path::Path, sync::Mutex};

use chrono::{DateTime, Utc};
use rs_fsrs::State;
use rusqlite::{Connection, OptionalExtension, named_params, params};

use crate::tools::{AddedItem, CardRef, Direction, DueCard, Item, ItemFields, NewItem};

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

    /// Cards to quiz now, optionally only in `deck` and with `tag`: New Cards in the order their Items were added.
    pub fn due_cards(
        &self,
        deck: Option<&str>,
        tag: Option<&str>,
        limit: u32,
    ) -> rusqlite::Result<Vec<DueCard>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT c.id, c.direction, i.id, i.deck, i.fields, i.tags
             FROM cards c JOIN items i ON i.id = c.item_id
             WHERE c.state = :new AND (:deck IS NULL OR i.deck = :deck)
               AND (:tag IS NULL OR EXISTS (SELECT 1 FROM json_each(i.tags) WHERE value = :tag))
             ORDER BY i.created_at, i.id, c.id
             LIMIT :limit",
        )?;
        let args = named_params! { ":deck": deck, ":tag": tag, ":limit": limit, ":new": STATE_NEW };
        stmt.query_map(args, |r| {
            let direction = Direction::parse(&r.get::<_, String>(1)?);
            let fields: ItemFields = from_json(&r.get::<_, String>(4)?);
            Ok(DueCard {
                id: r.get(0)?,
                direction,
                answers: fields.answers(direction),
                item: Item {
                    id: r.get(2)?,
                    deck: r.get(3)?,
                    fields,
                    tags: from_json(&r.get::<_, String>(5)?),
                },
            })
        })?
        .collect()
    }
}

// Only this module writes these columns, always from serde_json.
fn from_json<T: serde::de::DeserializeOwned>(s: &str) -> T {
    serde_json::from_str(s).unwrap()
}
