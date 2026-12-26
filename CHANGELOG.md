# Changes

What users of the files and the API notice. Releases are named by the day they were built.

## Next release

- Files come with signed build provenance, see
  [how to verify them](.github/SECURITY.md#verify-a-release)
- A second release on the same day gets its own name instead of replacing the first
- A damaged `search.db` gives an error instead of wrong results or too much memory

## data-2026-12-25

- Search for products by words of their name and brand, with `search.db` as a new file
- Start page with live search, tables, pictures and product cards
- `products.db` comes in parts of 256 MiB
- API: choice of fields, `ETag`, problem details, GS1 digital links, an MCP server and pages as
  Markdown
- Units and spellings are unified, and readable names win over abbreviations
- Contradictions between fields, placeholders and wrong owners of brands are left out
- Drinks without alcohol and nutrients no longer show a wrong energy

## data-2026-12-24

- First release: products by barcode from open datasets, official registers, Common Crawl and
  shops, with an API and the companies behind the products
