# Hylla

A product catalogue for Norwegian grocery stores, with barcode lookup and search.

I wanted my own copy of what's on Norwegian shelves instead of calling someone else's
API every time. Hylla keeps one by walking through the product catalogues it can read
and merging them into one product per barcode.

## Sources

- **Meny, Spar and Joker**, NorgesGruppen's online stores. The chains' own brands
  (First Price, Eldorado and others) and the cleanest nutrition data.
- **VetDuAt**, Tradesolution's product database. Close to 100,000 products from the
  suppliers, including Coop's own brands.
- **Open Food Facts**, what's in it from Norway. Typed in by volunteers, but it has
  Rema 1000's own brands.
- **[Kassalapp](https://kassal.app)**, imported once. It keeps products after the
  stores drop them, so the older products here come from there. Thanks to them for an
  open API.

When several sources have a product, each field comes from the first one in that
list, and the nutrition comes whole from one of them. Products are fetched again after
two weeks. When a source drops a product, Hylla keeps it, and marks it `discontinued`
once no source has it. Those come last in search.

## API

```
GET /products/7041614000867
GET /search?q=grovbrød&limit=10
GET /stats
GET /status
GET /images/vetduat/<gtin>/<gln>
```

Behind Caddy, send `Authorization: Bearer <HYLLA_API_KEY>`. Pictures don't need it, so
a page can show them. `/status` is a page for the browser, and asks for the user
`hylla` and the password behind `STATUS_PASSWORD_HASH`.

A product looks like this:

```json
{
  "ean": "7041614000867",
  "name": "Hverdagsgrovt",
  "brand": "Bakehuset",
  "vendor": "Bakehuset direkte",
  "category": "Bakeri",
  "origin": "Norge",
  "size": { "amount": 750.0, "unit": "g" },
  "ingredients": "Vann, sammalt hvete (28,1 %), hvetemel, sammalt rug (10,0 %), ...",
  "nutrition": {
    "kcal": 242.0, "kj": 1015.0, "fat": 3.4, "saturated_fat": 0.5, "carbs": 39.6,
    "sugars": 1.4, "fiber": 7.0, "protein": 9.4, "salt": 0.9
  },
  "allergens": { "contains": ["gluten"], "may_contain": ["melk", "sesam", "soya"] },
  "image": "https://bilder.ngdata.no/7041614000867/meny/medium.jpg",
  "sources": ["meny", "spar", "joker"],
  "discontinued": false
}
```

Nutrition is per 100 g or 100 ml. Search returns a list of these, 20 by default and
at most 100. Add `nutrition=true` to leave out products without calories.

VetDuAt only sends its pictures to its own site, so pictures from there are links to
`/images/vetduat/...` on Hylla, which fetches them. Products without a picture from any
source get one from Coop's picture server, or from VetDuAt for REMA 1000's own goods, if
they have it.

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
| `PICTURES_DELAY_MS` | `300` |

With `HEALTHCHECK_URL` set to `https://hc-ping.com/<ping key>`, every finished pass
pings a [healthchecks.io](https://healthchecks.io) check named after the source, and
a failed one pings it as failed. The checks are created on the first ping.

The Kassalapp import needs an API key from them, which is free. Run
`KASSAL_API_KEY=<key> cargo run -- import-kassalapp` with the crawler stopped, since
both write to the database. It takes about an hour and ends by itself.

## Deploying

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

## License

[MIT](LICENSE) for the code. The product data belongs to the sources it comes from, and
the part from Open Food Facts is under the ODbL.
