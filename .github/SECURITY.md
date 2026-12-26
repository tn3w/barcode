# Security policy

## Supported versions

The latest release of the database and the current `main`. Older versions get no fixes.

## Reporting a vulnerability

Report privately through
[GitHub security advisories](https://github.com/tn3w/barcode/security/advisories/new).
Please do not open a public issue.

Include the version or address, steps to reproduce and the impact you see. Expect a first reply
within seven days, and a fix or a plan before anything is published. The advisory names you
unless you prefer otherwise.

## Scope

Relevant reports: crashes, hangs or endless memory caused by a request or a crafted database,
foreign code running on [barcode.tn3w.dev](https://barcode.tn3w.dev), replaced downloads, and
workflows that others can abuse.

A wrong product is not a vulnerability. Please [open an issue](https://github.com/tn3w/barcode/issues)
for it.

## What you can expect

- The API needs no account or key and changes nothing: every request only reads.
- A damaged or crafted `products.db` gives an error. It cannot run code.
- Your own copy of the API answers from its files and sends no barcodes to anyone.

## How it is protected

Everything that comes from outside is untrusted:

| From outside | What could go wrong | Protection |
|---|---|---|
| Requests to the API | Endless input, too much work at once | Limits on the size of a request, the number of barcodes and results, and on lookups and searches at the same time |
| Texts about products | Foreign code in a page | Templates escape every text, and the content security policy allows only our own scripts |
| Database files | Crafted files crash the reader or fill the memory | The reader of `products.db` checks lengths, limits unpacked sizes and is fuzzed on every change |
| Pages of shops | Endless pages, redirects to other servers | Limits on size, time and redirects. Only HTTPS and only the hosts in [shops.txt](../crates/crawler/shops.txt) |
| Datasets | Replaced or damaged files | HTTPS, and a test of the finished database before it is published |
| Downloads | Replaced files | HTTPS, SHA-256 and signed build provenance |
| Dependencies and actions | Known vulnerabilities, changed code | Dependabot, lock files, actions pinned to a commit |

All of our Rust code forbids `unsafe`. CodeQL and Semgrep check every change, OpenSSF Scorecard
rates the repository. Workflows can only read unless a job has to publish.

## Verify a release

```sh
sha256sum --check SHA256SUMS
gh attestation verify products.db.000 --repo tn3w/barcode
```

The second command proves that GitHub built the file from this repository. Releases up to
`data-2026-12-25` have only the checksums.

## Known limits

- The programs do not compare the files with `SHA256SUMS`. Do it yourself after a download.
- `companies.db` is unpacked without a limit. Take it only from our releases.
- `site` speaks plain HTTP and does not limit how often someone asks. Put a web server in
  front of it.
- The data comes from shops and open datasets and can be wrong. Never rely on it for allergens
  or other decisions about health.
