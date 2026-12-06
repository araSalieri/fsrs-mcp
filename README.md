# fsrs-mcp

A self-hosted MCP server for spaced-repetition flashcards. Your agent writes short-answer cards, quizzes you, grades your typed answers pass or fail, and the server schedules each card with FSRS. Cards live in SQLite on a Docker volume. Clients connect over Streamable HTTP at `/mcp` with a bearer token.

## Deploy

```sh
git clone https://github.com/araSalieri/fsrs-mcp.git
cd fsrs-mcp
cp .env.example .env
# set FSRS_TOKEN in .env, e.g. to the output of: openssl rand -hex 32
docker compose pull
docker compose up -d
```

The image is `ghcr.io/arasalieri/fsrs-mcp`. To build it from source instead, run `docker compose up -d --build`. The server refuses to start without `FSRS_TOKEN`. If the container keeps restarting, check `docker compose logs`. `.env.example` lists every setting with its default. To upgrade, run `docker compose pull` and `docker compose up -d` again; the cards stay on the `data` volume.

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

The database is `/data/fsrs.db` on the `data` volume. Compose names the volume `<project>_data`, where the project is the directory name, so `fsrs-mcp_data` for a default clone. Back it up from the host with `sqlite3`, which is safe while the server runs:

```sh
sudo sqlite3 "$(docker volume inspect -f '{{.Mountpoint}}' fsrs-mcp_data)/fsrs.db" ".backup /backups/fsrs-$(date +%F).db"
```

Run it from cron for daily backups (in a crontab, write `%` as `\%`). To restore, stop the container, copy the backup over `fsrs.db`, delete any `fsrs.db-wal` and `fsrs.db-shm` next to it, and `chown 10001 fsrs.db` so the server can write to it.
