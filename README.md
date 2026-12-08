# Hylla

A product catalogue for Norwegian grocery stores, with barcode lookup and search.

I wanted my own copy of what's on Norwegian shelves instead of calling someone else's
API every time. Hylla keeps one by walking through the product catalogues it can read
and merging them into one product per barcode.

## Sources

- **VetDuAt**, Tradesolution's product database. Close to 100,000 products from the
  suppliers, including Coop's own brands.
- **Meny's, Spar's and Joker's online stores**, run by NorgesGruppen. They have the
  chains' own brands (First Price, Eldorado and others) and cleaner nutrition data.
  Spar and Joker add a few hundred products Meny doesn't sell.
- **Open Food Facts**, the products sold in Norway. Volunteers type it in, so it comes
  last, but it has Rema 1000's own brands, which the other two don't.

When several have a product, each field comes from the first source that has it, in
the order Meny, Spar, Joker, VetDuAt, Open Food Facts, and the nutrition comes whole
from one of them. A product is fetched again after two weeks. When a source stops
listing it, Hylla keeps what it had, since people still have it in their cupboards.
Once no source lists it, it's marked `"discontinued": true`, and search puts it after
products that are still sold.

## API

```
GET /products/7048840000548
GET /search?q=lettmelk&limit=10
GET /stats
GET /images/vetduat/<gtin>/<gln>
```

Products come back as JSON with nutrition per 100 g or 100 ml, allergens and the
sources they were found in. Add `nutrition=true` to a search to leave out products
without calories. VetDuAt only sends its pictures to its own site, so pictures from
there are links to `/images/vetduat/...` on Hylla, which fetches them.

Behind Caddy, send `Authorization: Bearer <HYLLA_API_KEY>`. Pictures don't need it, so
a page can show them.

## Running it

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

With `HEALTHCHECK_URL` set to `https://hc-ping.com/<ping key>`, every finished pass
pings a [healthchecks.io](https://healthchecks.io) check named after the source, and
a failed one pings it as failed. The checks are created on the first ping.

## Deploying

The smallest ARM server at Hetzner is plenty. Docker Compose runs Hylla,
Meilisearch and Caddy, and Caddy gets the certificate.

1. Point a domain at the server and install Docker.
2. Clone the repository, copy `.env.example` to `.env` and fill it in:
   - `DOMAIN`, the domain from step 1
   - `HYLLA_API_KEY` and `MEILI_MASTER_KEY`, each from `openssl rand -hex 24`
   - `HEALTHCHECK_URL`, if you want it
3. `docker compose up -d --build`

`curl -H "Authorization: Bearer <key>" https://<domain>/stats` shows how far it has
come, and `docker compose logs -f hylla` shows what it's doing. To update, `git pull`
and run the same `docker compose` command again.

The SQLite file in the `hylla` volume is the only thing worth backing up. When the
search index is empty, Hylla fills it from the database at startup.
