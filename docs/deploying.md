# Deploying

The smallest ARM server at Hetzner is plenty. Docker Compose runs Hylla,
Meilisearch and Caddy, and Caddy gets the certificate.

1. Point a domain at the server and install Docker.
2. Clone the repository, copy `.env.example` to `.env` and fill it in:
   - `DOMAIN`, the domain from step 1
   - `HYLLA_API_KEY` and `MEILI_MASTER_KEY`, each from `openssl rand -hex 24`
   - `STATUS_PASSWORD_HASH`, from `docker run --rm caddy:2 caddy hash-password`,
     in single quotes
   - `HEALTHCHECK_URL`, if you want it
3. `docker compose up -d --build`

`https://<domain>/status` shows how far it has come, and `docker compose logs -f hylla`
shows what it's doing. To update, `git pull` and run the same `docker compose`
command again.

On the server, the Kassalapp import is:

```sh
docker compose stop hylla
docker compose run --rm -e KASSAL_API_KEY=<key> hylla hylla import-kassalapp
docker compose start hylla
```

The SQLite file in the `hylla` volume is the only thing worth backing up. When the
search index is empty, Hylla fills it from the database at startup.
