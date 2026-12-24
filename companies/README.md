# companies

Finds the company behind a product: legal name, country, address, website, industry, parent company, LEI,
register and VAT number, Wikidata id. Each company is stored once, and only if a brand, a manufacturer or a
barcode prefix of the database leads to it.

```sh
companies products.db companies.db
```

This downloads the registers below, in a few minutes. `companies::Companies` reads the file into memory,
`find` returns the company of a product and how it was found. No company is better than a wrong one:

| Found by | When |
|---|---|
| Manufacturer | The whole name with its legal form is in a register, which knows it in one country only. If only GLEIF knows it, 30 % of its barcodes must be from there |
| Brand | The same, or Wikidata knows the brand. Its website, the country of the barcodes, the number of products and how many other companies have this name decide whether it is the right one |
| Prefix | Only without brand and manufacturer: at least 95 % of 10 or more products whose barcodes start with the same 7 to 11 digits belong to one company. Shown as derived |

| Source | Data | License |
|---|---|---|
| [GLEIF](https://www.gleif.org/en/about/open-data) | Legal entities and their parents, without sole proprietors | [CC0](https://www.gleif.org/en/meta/lei-data-terms-of-use) |
| [Wikidata](https://www.wikidata.org), asked at [QLever](https://qlever.dev/wikidata) | Brands, their owners, companies | [CC0](https://www.wikidata.org/wiki/Wikidata:Copyright) |
| [EUDAMED](https://developer.datalake.sante.service.ec.europa.eu) | Makers and sellers of medical devices, without contact persons | "[Freely available for use](https://developer.datalake.sante.service.ec.europa.eu)" |
| [openFDA](https://open.fda.gov/apis/device/registrationlisting/) | Registered makers of medical devices, without contact persons | [CC0 1.0](https://open.fda.gov/license/) |

## Format

JSON in one zstd frame. The numbers are positions in `companies`, names are written as `names::normalize`
does, prefixes are ranges of 12 digits without the check digit.

```json
{
    "built": "2026-12-24",
    "companies": [{"name": "Werner & Mertz", "country": "DE", "address": "Mainz"}],
    "manufacturers": {"werner mertz gmbh": 0},
    "brands": {"frosch": 0},
    "prefixes": [[400949900000, 400949999999, 0]]
}
```
