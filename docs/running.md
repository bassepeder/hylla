# Running it

It needs Meilisearch for search:

```sh
docker run -p 7700:7700 getmeili/meilisearch:v1.53.1
cargo run
```

The first full pass takes a day or two, since it waits between requests.

| Variable | Default |
|---|---|
| `DATABASE_PATH` | `hylla.db` |
| `LISTEN_ADDR` | `0.0.0.0:3000` |
| `MEILI_URL` | `http://localhost:7700` |
| `MEILI_MASTER_KEY` | none |
| `HEALTHCHECK_URL` | none |
| `MENY_DELAY_MS` | `300` |
| `SPAR_DELAY_MS` | `300` |
| `JOKER_DELAY_MS` | `300` |
| `VETDUAT_DELAY_MS` | `300` |
| `PICTURES_DELAY_MS` | `300` |

With `HEALTHCHECK_URL` set to `https://hc-ping.com/<ping key>`, every finished pass
pings a [healthchecks.io](https://healthchecks.io) check named after the source, and
a failed one pings it as failed. The checks are created on the first ping.

The Kassalapp import needs an API key from them, which is free. Run
`KASSAL_API_KEY=<key> cargo run -- import-kassalapp` with the crawler stopped, since
both write to the database. It takes about an hour and ends by itself.
