# fsrs-mcp

Spaced-repetition study run by an agent in Discord, scheduled with FSRS. Japanese is one subject among others, such as tech.

## Content

**Deck**:
A named group of Items, such as `japanese`, `genki` or `rust`. A subject is one or more Decks. It exists once it has an Item.
_Avoid_: Collection, set, category

**Tag**:
A label for a sub-topic inside or across Decks, such as `jlpt-n4` or `slang`. Not a substitute for a Deck.
_Avoid_: Label, topic

**Item**:
One thing you learn, added once and belonging to exactly one Deck. Its kind decides which Cards it has. Within a Deck, no two Items share a kind and Written Form.
_Avoid_: Note, entry

**Kanji**:
An Item for a single kanji character, with its Meanings and its on and kun Readings.
_Avoid_: Character

**Word**:
An Item for a vocabulary word, with its Written Form, Reading and Meanings.
_Avoid_: Vocab, vocabulary

**Phrase**:
An Item for a set expression or sentence, such as お疲れ様です, with its Written Form, Reading and Meanings.
_Avoid_: Sentence, expression

**Term**:
An Item for a word or name from a field of study, such as idempotent or mutex, with its Meanings. Use a Term when a Meaning fits in a sentence and is worth asking both ways.
_Avoid_: Definition card, vocab

**Concept**:
An Item for a question to answer in your own words, such as how a TCP handshake works, with its Key Points. Use a Concept when an answer needs several points.
_Avoid_: Essay, open question

**Key Point**:
One thing an answer to a Concept must cover. A Concept's Key Points change only when the learner asks.
_Avoid_: Criterion, rubric, answer

**Basic**:
An Item with a free prompt and its accepted answers, for anything no other kind fits, such as a command, a piece of syntax or what a code snippet prints.
_Avoid_: Plain card, custom

**Written Form**:
How an Item is written, in kanji, kana or both. A Word written only in kana has no Reading Card.
_Avoid_: Spelling, text, expression

**Reading**:
How an Item is pronounced, written in kana. Romaji is never a Reading.
_Avoid_: Pronunciation, furigana, romaji

**Meaning**:
What an Item means in English. An Item can have several. A Term's Meanings say what the term is.
_Avoid_: Translation, definition

## Studying

**Card**:
One direction of an Item that you are quizzed on, with its own schedule. Kanji has meaning and reading Cards. Word has meaning, reading and recall Cards. Phrase has meaning, recall and listening Cards. Term has meaning and recall Cards. Concept and Basic have one Card each.
_Avoid_: Flashcard, prompt

**Recall Card**:
A Card that shows a Meaning and asks for the Item: its Reading in kana for a Word or Phrase, the term for a Term. The meaning Card is the other way round.
_Avoid_: Production card, reverse card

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

**Response**:
What the learner typed for a Review, as given, before Grading. Kept for passed and failed Reviews. A Review can have none, such as when the learner didn't know.
_Avoid_: Answer, given answer, attempt

**Grading**:
Deciding whether a Review passes. The agent grades every Review; answers asking for a Reading must match it in kana exactly. A Concept answer passes only if it covers every Key Point and says nothing wrong.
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
