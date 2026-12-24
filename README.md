# barcode

What is behind a barcode? An open database of products by GTIN (EAN, UPC), built to be small.

| Crate | Content |
|---|---|
| `products` | Barcode, facts about a product, sharded files of facts |
| `sources` | Turns open datasets into facts |
| `crawler` | Collects schema.org product data from Common Crawl and from shops |
| `database` | Merges facts into one small file and reads it |
| `site` | API and page |

Every source writes facts to `<directory>/<shard>/<name>.ndjson.zst`. `database` merges the 64
shards one by one, so no step needs all data in memory or on disk. GitHub Actions does all heavy
work and publishes the finished file as a release.

## Licenses

The code is Apache-2.0. The database is under the
[Open Database License](https://opendatacommons.org/licenses/odbl/1-0/) and contains data from
[Nudger](https://nudger.fr/opendata), [Open Food Facts](https://world.openfoodfacts.org) and its
sister projects, [Web Data Commons](https://webdatacommons.org),
[Common Crawl](https://commoncrawl.org) and:

| Source | License |
|---|---|
| [Discogs](https://data.discogs.com) | [CC0](https://creativecommons.org/publicdomain/zero/1.0/) |
| [Open Product Data](https://github.com/ferrisoxide/brocade_sources) of 2014 | [ODbL](https://opendatacommons.org/licenses/odbl/1-0/) |
| Films and games of the [Bibliothèque nationale de France](https://api.bnf.fr) | [Licence Ouverte](https://www.etalab.gouv.fr/licence-ouverte-open-licence/) |
| Core data of [MusicBrainz](https://musicbrainz.org/doc/MusicBrainz_Database) | [CC0](https://creativecommons.org/publicdomain/zero/1.0/) |
