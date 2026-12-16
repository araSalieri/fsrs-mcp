# The agent grades Reviews, not the server

The agent in Discord decides whether a Review passes; the server only stores the result and schedules the Card. Meanings need judgment ("eat" vs "to eat", "good work" vs "thanks for your work") that a string match can't give without listing every synonym, and there is no other client that needs consistent server-side Grading. Answers asking for a Reading are the exception in the agent's instructions: they must match the kana exactly, and romaji fails.

This reverses the server-side Grading planned for the web UI in fsrs-mcp-legacy (issue #24), which was never built. Revisit it if a client without an agent, such as a web UI, is added.
