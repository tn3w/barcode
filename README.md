# barcode

[![OpenSSF Best Practices](https://www.bestpractices.dev/projects/18759/badge)](https://www.bestpractices.dev/projects/18759)
[![M8ven Score](https://m8ven.ai/badge/mcp/tn3w-barcode-6ufjwx?v=6b35555c3b1a9cccd158af917efda07ae61b7c1b4ebd3ba04b360853)](https://m8ven.ai/mcp/tn3w-barcode-6ufjwx?s=readme)

What is behind a barcode? An open database of products by GTIN (EAN, UPC), built to be small.

| Crate | Content |
|---|---|
| `products` | Barcode, facts about a product, sharded files of facts |
| `sources` | Turns open datasets into facts |
| `crawler` | Collects schema.org product data from Common Crawl and from shops |
| `database` | Merges facts into one small file and reads it |
| `details` | Reads a category, measures, labels and allergens out of texts, see its [README](crates/details/README.md) |
| `companies` | Finds the company behind a product, see its [README](crates/companies/README.md) |
| `search` | Finds products by words: which blocks of the database have a word |
| `site` | API and page |

The finished files are at [barcode.tn3w.dev/downloads](https://barcode.tn3w.dev/downloads/),
[DOWNLOADS.md](DOWNLOADS.md) explains them and [CHANGELOG.md](CHANGELOG.md) names what changed.

Every source writes facts to `<directory>/<shard>/<name>.ndjson.zst`. `database` merges the 64
shards one by one, so no step needs all data in memory or on disk. GitHub Actions does all heavy
work and publishes the finished file as a release.

Discogs refuses the servers of GitHub. Its facts are collected elsewhere and uploaded to the
release `facts`, which the build also reads:

```sh
cargo run --release --package sources discogs facts-discogs
(cd facts-discogs && zip --quiet --recurse-paths --compression-method store ../discogs.zip .)
gh release upload facts discogs.zip --clobber
```

Bugs, wrong products and ideas are welcome as [issues](https://github.com/tn3w/barcode/issues).
[CONTRIBUTING.md](.github/CONTRIBUTING.md) explains how to build, test and change the code,
[SECURITY.md](.github/SECURITY.md) how to report a vulnerability.

## API

The [API](https://barcode.tn3w.dev/docs) needs no key.
[`openapi.json`](https://barcode.tn3w.dev/openapi.json) describes every request and field in the
OpenAPI 3.1 format, to generate a client or give to an AI assistant.

Every request, also as [postman.json](crates/site/postman.json) to import:

[![Run in Postman](https://run.pstmn.io/button.svg)](https://god.gw.postman.com/run-collection/60993900-3848afff-9c11-4ed8-ae71-d7b7f147e2d8?action=collection%2Ffork&source=rip_markdown&collection-url=entityId%3D60993900-3848afff-9c11-4ed8-ae71-d7b7f147e2d8%26entityType%3Dcollection%26workspaceId%3D61ef819d-90b0-44c4-b83b-412733065f77)

## Labels

Labels, allergens, categories and packaging are identifiers of the
[taxonomies of Open Food Facts](https://static.openfoodfacts.org/data/taxonomies/). The table
`crates/products/src/labels.tsv` gives well-known labels an English name, a region, a kind and synonyms.
Nutrients that Open Food Facts estimates from the ingredients are left out.

## Licenses

The code is Apache-2.0. `crates/details/model/categories.tsv` is a part of the
[Shopify Product Taxonomy](https://github.com/Shopify/product-taxonomy) under the
[MIT license](crates/details/model/LICENSE). The database is under the
[Open Database License](https://opendatacommons.org/licenses/odbl/1-0/) and contains data from
[Nudger](https://nudger.fr/opendata), [Open Food Facts](https://world.openfoodfacts.org) and its
sister projects, [Common Crawl](https://commoncrawl.org) and:

| Source | License |
|---|---|
| [Discogs](https://data.discogs.com) | [CC0](https://creativecommons.org/publicdomain/zero/1.0/) |
| [Open Product Data](https://github.com/ferrisoxide/brocade_sources) of 2014 | [ODbL](https://opendatacommons.org/licenses/odbl/1-0/) |
| Films and games of the [Bibliothèque nationale de France](https://api.bnf.fr) | [Licence Ouverte](https://www.etalab.gouv.fr/licence-ouverte-open-licence/) |
| [Pricelists.org Global Product Dataset](https://pricelists.org/en/datasets/global-products), Pricelists.org (2026), without the prices | [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/) |
| Core data of [MusicBrainz](https://musicbrainz.org/doc/MusicBrainz_Database) | [CC0](https://creativecommons.org/publicdomain/zero/1.0/) |
| [Universe-HTT barcode reference](https://github.com/papyrussolution/UhttBarcodeReference) of 2023 | No licence stated |

The Open Database License of this database does not cover rights in the Universe-HTT barcode
reference that we were not given.

It also contains these official registers:

| Source | Data | License |
|---|---|---|
| `food-data-central` | [USDA FoodData Central](https://fdc.nal.usda.gov), branded foods | [CC0 1.0](https://fdc.nal.usda.gov/api-guide/) |
| `medical-devices` | [AccessGUDID](https://accessgudid.nlm.nih.gov), FDA and NLM, without GMDN | [CC0 1.0](https://open.fda.gov/license/) |
| `price-lists` | Price lists of shops on [data.gov.rs](https://data.gov.rs), without the prices | [Serbian Open Data License](https://data.gov.rs/sr/terms/) |
| `clothing-labels` | [Affichage environnemental des vêtements](https://www.data.gouv.fr/datasets/6926d87a651def3a68c211ec) | [Licence Ouverte 2.0](https://www.etalab.gouv.fr/licence-ouverte-open-licence) |
| `medicines` | Korea: [HIRA standard codes](https://www.data.go.kr/data/15067462/fileData.do) | [KOGL Type 1](https://www.kogl.or.kr/info/licenseType1.do) |
| `medicines` | Brazil: [ANVISA medicine prices](https://dados.anvisa.gov.br/dados/), without the prices | [Decree 8.777/2016](https://www.planalto.gov.br/ccivil_03/_ato2015-2018/2016/decreto/d8777.htm) |
| `medicines` | Spain: [AEMPS Nomenclátor](https://listadomedicamentos.aemps.gob.es) | [Reuse with attribution](https://www.aemps.gob.es/aviso-legal/) |
| `medicines` | France: [Base de données publique des médicaments](https://base-donnees-publique.medicaments.gouv.fr/telechargement) | [Licence Ouverte](https://www.etalab.gouv.fr/licence-ouverte-open-licence) |
| `medicines` | United States: [openFDA NDC directory](https://open.fda.gov/apis/drug/ndc/) | [CC0 1.0](https://open.fda.gov/license/) |
| `supplement-labels` | [NIH Dietary Supplement Label Database](https://dsld.od.nih.gov) | [CC0 1.0](https://api.ods.od.nih.gov/dsld/v9/) |
| `product-recalls` | [RappelConso](https://www.data.gouv.fr/datasets/rappelconso-v2-rappels-de-produits) of France, only the names of the products | [Licence Ouverte 2.0](https://www.etalab.gouv.fr/licence-ouverte-open-licence) |
| `energy-star` | [ENERGY STAR UPC codes](https://data.energystar.gov/d/8edu-y555) | [Public domain](https://edg.epa.gov/EPA_Data_License.html) |
| `eu-ecolabel` | [EU Ecolabel products](https://data.europa.eu/data/datasets/eu-ecolabel-products) | [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/) |
| `eu-medical-devices` | [EUDAMED UDI extract](https://developer.datalake.sante.service.ec.europa.eu), European Commission | "[Freely available for use](https://developer.datalake.sante.service.ec.europa.eu)" |
| `argentine-prices` | Argentina: [Precios Claros, SEPA](https://datos.produccion.gob.ar/dataset/sepa-precios), from the [archive of preciazo](https://github.com/catdevnull/sepa-precios-metadata), without the prices | [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/) |
| `safety-gate` | [Safety Gate](https://ec.europa.eu/safety-gate-alerts), European Commission: products with a safety alert | [CC0](https://data.europa.eu/data/datasets/rapex-rapid-alert-system-non-food) |

All registers were changed: only barcodes and a few fields are taken, and texts are cleaned.

The companies in `companies.db` come from [GLEIF](https://www.gleif.org/en/about/open-data),
[Wikidata](https://www.wikidata.org/wiki/Wikidata:Copyright) and [openFDA](https://open.fda.gov/license/),
all CC0, and from EUDAMED.
