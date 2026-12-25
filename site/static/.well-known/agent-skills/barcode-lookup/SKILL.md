---
name: barcode-lookup
description: Find the product behind a barcode (EAN, UPC, GTIN) with name, brand, company, category, ingredients, allergens and nutrition, for one barcode, up to 100 at once, all products of a barcode prefix, or products by words of their name. Use when a task involves barcodes, product data or food labels.
---

# Barcode lookup

Use the free API at https://barcode.tn3w.dev. It needs no key. With MCP, use the tools
`look_up_barcodes` and `search_products` of https://barcode.tn3w.dev/mcp instead.

| Question | Request |
| --- | --- |
| Which product is this? | `GET /api/gtin/{barcode}`, JSON |
| Which barcode has this product? | `GET /api/search?q=red+bull+250+ml` |
| Only some fields | `GET /api/gtin/{barcode}?fields=name,brand` |
| Many barcodes | `POST /api/batch` with `{"barcodes": ["…", "…"]}`, up to 100 |
| All products of a prefix | `GET /api/prefix/{first 7 to 13 digits}`, then `?cursor={next_cursor}` |
| Sources and licence | `GET /api/stats` |

## Reading the answer

- `confidence` is `low` if only one marketplace knows the product or the sources disagree.
- `derived` holds values read out of the name and other texts. No source states them.
- `issuing_country` is where the barcode was registered, not where the product was made.
- Fields without a known value are left out. A missing allergen does not mean the product is free of it:
  never decide about health with this data.
- 404 means the product is unknown, 400 that the barcode is wrong. `error` says which.
- Books are not here: use https://shlf.bid.
- If requests fail, https://status.tn3w.dev/api/status says whether the service is down.
