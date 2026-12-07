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
