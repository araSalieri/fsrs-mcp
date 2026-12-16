# fsrs-mcp

A self-hosted MCP server for spaced-repetition study of any subject, such as Japanese, tech terms and concepts, or commands. Keep each subject in its own Decks, such as `japanese` or `rust`. Your agent adds Items to a Deck, quizzes you, grades your typed answers pass or fail, and the server schedules each Card with FSRS. Data lives in SQLite on a Docker volume. Clients connect over Streamable HTTP at `/mcp` with a bearer token. See `GLOSSARY.md` for the terms.

## Items and Cards

An Item is one thing you learn, in exactly one Deck. Its kind decides its Cards, one per direction, each with its own schedule:

- Kanji: meaning and reading Cards.
- Word: meaning, reading (only when its Written Form has kanji) and recall Cards.
- Phrase: meaning, recall and listening Cards. The agent plays a listening Card with its own text-to-speech.
- Term: meaning and recall Cards, for a word or name from a field of study, such as idempotent.
- Concept: one Card, for a question answered in your own words, graded on the Key Points it must cover.
- Basic: one Card, for a prompt and its accepted answers. Use it for anything else, such as a command or what a code snippet prints.

A Recall Card shows a Meaning and asks for the Item: its Reading in kana for a Word or Phrase, the term for a Term.

Once one Card of an Item is reviewed, its other Cards wait until the next local day. Each Deck introduces at most its Daily New-Item Cap of New Items per day, counting Items, not Cards. `NEW_PER_DAY` is the default cap. The agent grades every Review (see `docs/adr/0001-agent-grades-reviews.md`).

## Deploy

```sh
git clone https://github.com/araSalieri/fsrs-mcp.git
cd fsrs-mcp
cp .env.example .env
# set FSRS_TOKEN in .env, e.g. to the output of: openssl rand -hex 32
docker compose pull
docker compose up -d
```

The image is `ghcr.io/arasalieri/fsrs-mcp`. To build it from source instead, run `docker compose up -d --build`. The server refuses to start without `FSRS_TOKEN`. If the container keeps restarting, check `docker compose logs`. `.env.example` lists every setting with its default. To upgrade, run `docker compose pull` and `docker compose up -d` again; your Items stay on the `data` volume.

The database is `fsrs-items.db`, so a legacy `fsrs.db` on the same volume is never opened. Nothing is imported from legacy.

## Release

CI runs `scripts/check.sh` (fmt, clippy, tests) on every push and pull request. Run it before committing. Pushing a `v*` tag runs the checks, then publishes the image as the version (`v0.2.0` becomes `0.2.0`) and `latest`:

```sh
git tag v0.1.0
git push origin v0.1.0
```

## Limit access to Tailscale or the LAN

By default the port is published on every interface. Bind it to one address instead by setting `PUBLISH` in `.env`, for example your Tailscale IP (`tailscale ip -4`):

```sh
PUBLISH=100.101.102.103:8080
```

Then run `docker compose up -d` again. Use a LAN IP the same way. The app has no TLS, so don't expose it to the internet.

## Hermes Agent

Add the server to `~/.hermes/config.yaml`:

```yaml
mcp_servers:
  fsrs:
    url: http://<tailscale-host>:8080/mcp
    headers:
      Authorization: "Bearer ${FSRS_TOKEN}"
```

Put the token in `~/.hermes/.env`:

```sh
FSRS_TOKEN=<same token as the server>
```

Hermes stops using a server after a 401 or 403 and does not retry, so after fixing a wrong token, reconnect the server in Hermes.

## Backup

The database is `/data/fsrs-items.db` on the `data` volume. Compose names the volume `<project>_data`, where the project is the directory name, so `fsrs-mcp_data` for a default clone. Back it up from the host with `sqlite3`, which is safe while the server runs:

```sh
sudo sqlite3 "$(docker volume inspect -f '{{.Mountpoint}}' fsrs-mcp_data)/fsrs-items.db" ".backup /backups/fsrs-items-$(date +%F).db"
```

Run it from cron for daily backups (in a crontab, write `%` as `\%`). To restore, stop the container, copy the backup over `fsrs-items.db`, delete any `fsrs-items.db-wal` and `fsrs-items.db-shm` next to it, and `chown 10001 fsrs-items.db` so the server can write to it.
