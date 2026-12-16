# fsrs-mcp

Spaced-repetition study for Japanese kanji, words and phrases, run by an agent in Discord, scheduled with FSRS.

## Content

**Deck**:
A named group of Items, such as `japanese` or `genki`. It exists once it has an Item.
_Avoid_: Collection, set, category

**Tag**:
A label for a sub-topic inside or across Decks, such as `jlpt-n4` or `slang`. Not a substitute for a Deck.
_Avoid_: Label, topic

**Item**:
One thing you learn, added once and belonging to exactly one Deck. Its kind decides which Cards it has. Within a Deck, no two Items share a kind and Written Form.
_Avoid_: Note, entry, subject

**Kanji**:
An Item for a single kanji character, with its Meanings and its on and kun Readings.
_Avoid_: Character

**Word**:
An Item for a vocabulary word, with its Written Form, Reading and Meanings.
_Avoid_: Vocab, vocabulary

**Phrase**:
An Item for a set expression or sentence, such as お疲れ様です, with its Written Form, Reading and Meanings.
_Avoid_: Sentence, expression

**Basic**:
An Item with a free prompt and its accepted answers, for anything that is not Japanese.
_Avoid_: Plain card, custom

**Written Form**:
How an Item is written, in kanji, kana or both. A Word written only in kana has no Reading Card.
_Avoid_: Spelling, text, expression

**Reading**:
How an Item is pronounced, written in kana. Romaji is never a Reading.
_Avoid_: Pronunciation, furigana, romaji

**Meaning**:
What an Item means in English. An Item can have several.
_Avoid_: Translation, definition

## Studying

**Card**:
One direction of an Item that you are quizzed on, with its own schedule. Kanji has meaning and reading Cards. Word has meaning, reading and production Cards. Phrase has meaning, production and listening Cards. Basic has one Card.
_Avoid_: Flashcard, prompt

**Production Card**:
A Card that shows a Meaning and asks for the Reading in kana.
_Avoid_: Reverse card, recall card

**Listening Card**:
A Card for a Phrase that is heard but not shown, and asks for its Meaning.
_Avoid_: Audio card

**Sibling Cards**:
The other Cards of the same Item. Once one Card of an Item is reviewed, its Sibling Cards wait until the next day.
_Avoid_: Related cards

**New Item**:
An Item none of whose Cards has been reviewed.

**Suspended Item**:
An Item taken out of study until it is resumed. Its Cards are never offered and keep their schedules and history. Suspending is always the learner's choice.
_Avoid_: Paused, buried, hidden, archived

**Daily New-Item Cap**:
How many New Items a Deck may introduce per day. Each Deck has its own; a Deck without one uses the global default. A cap of 0 pauses New Items in that Deck. A cap can be set for a Deck before it has Items.
_Avoid_: Limit, quota, new-card cap

**Review**:
One graded attempt at a Card, pass or fail. A Card's latest Review can be undone, which puts the Card back as it was and removes the Review as if it never happened.
_Avoid_: Answer, attempt, rep

**Grading**:
Deciding whether a Review passes. The agent grades every Review; answers asking for a Reading must match it in kana exactly.
_Avoid_: Scoring, checking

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
The share of passed Reviews among Reviews of Cards past learning. Reviews of Learning Cards don't count.
_Avoid_: Pass rate, accuracy

**Struggling Card**:
A Card with 3 or more Lapses.
_Avoid_: Leech
