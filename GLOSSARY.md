# fsrs-mcp

Spaced-repetition flashcards that an agent writes and quizzes you on, scheduled with FSRS.

## Language

**Card**:
One short-answer prompt with its accepted answers, belonging to exactly one Deck.
_Avoid_: Note, flashcard item

**Deck**:
A named group of Cards for one subject or language, such as `japanese` or `english`. It exists once it has a Card.
_Avoid_: Collection, set, category

**Tag**:
A label for a sub-topic inside or across Decks, such as `jlpt-n4` or `kanji`. Not a substitute for a Deck.
_Avoid_: Label, topic

**New Card**:
A Card that has never been reviewed.

**Daily New-Card Cap**:
How many New Cards a Deck may introduce per day. Each Deck has its own; a Deck without one uses the global default. A cap of 0 pauses New Cards in that Deck. A cap can be set for a Deck before it has Cards.
_Avoid_: Limit, quota

**Review**:
One graded attempt at a Card, pass or fail.
_Avoid_: Answer, attempt, rep

**Learning Card**:
A Card in its short first steps after being introduced, or relearning after a Lapse. It comes back within minutes or hours.
_Avoid_: Relearning card

**SRS Stage**:
How far along a Card is, read from its current interval: New, Beginner (learning, or under 2 days), Adept (2 to 13 days), Seasoned (14 to 119 days), Expert (120 to 179 days), Master (180 days or more). A label only, since FSRS decides when a Card comes back, and Master Cards are still reviewed.
_Avoid_: Level, rank, young, mature

**Lapse**:
A failed Review of a Card that was past learning, which sends it back to learning.
_Avoid_: Miss, forget

**Retention**:
The share of passed Reviews among Reviews of Cards past learning. Reviews of Learning Cards don't count. It is the measured counterpart of the desired retention FSRS aims for.
_Avoid_: Pass rate, accuracy

**Struggling Card**:
A Card with 3 or more Lapses.
_Avoid_: Leech
