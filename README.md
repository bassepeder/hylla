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

When Hylla runs behind Caddy, as in the [deploy guide](docs/deploying.md), every
request needs `Authorization: Bearer <HYLLA_API_KEY>`, except:

- Pictures, so a web page can show them.
- `/status`, which is a page for the browser. Log in as `hylla` with the password you
  hashed for `STATUS_PASSWORD_HASH`.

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

## Running and deploying

- [Running it](docs/running.md): running Hylla locally, the settings, and the
  Kassalapp import.
- [Deploying](docs/deploying.md): hosting it on a small server with Docker Compose
  and Caddy.

## License

[MIT](LICENSE) for the code. The product data belongs to the sources it comes from, and
the part from Open Food Facts is under the ODbL.
