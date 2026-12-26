# Products by barcode

The whole database behind [barcode.tn3w.dev](https://barcode.tn3w.dev), made by
[tn3w/barcode](https://github.com/tn3w/barcode). The
[changelog](https://github.com/tn3w/barcode/blob/main/CHANGELOG.md) names what is new.

| File | Content |
|---|---|
| `products.db.000`, `.001`, … | Products by GTIN, in parts of 256 MiB |
| `companies.db` | Companies and which brands, manufacturers and barcode prefixes are theirs |
| `search.db` | Which blocks of `products.db` have a word, fits only the `products.db` next to it |
| `metadata.json` | Date, number of products, names of the sources and fields |
| `SHA256SUMS` | Checksums |

## Reading them

With [Rust](https://rustup.rs) and a clone of the repository:

```sh
sha256sum --check SHA256SUMS
cargo run --release --package database export products.db          # every product, a line of JSON each
cargo run --release --package database check products.db 3017620422003
cargo run --release --package site . 127.0.0.1:8000               # the API, offline
zstd --decompress --stdout companies.db                           # is JSON
```

`gh attestation verify products.db.000 --repo tn3w/barcode` proves that GitHub built a file from
the repository. The programs read the parts as they are. `cat products.db.* > products.db` joins them.
For a reader in another language, the
[format](https://github.com/tn3w/barcode/blob/main/crates/database/README.md#format) is described byte by byte.
That of `companies.db` is
[here](https://github.com/tn3w/barcode/blob/main/crates/companies/README.md#format).

## Names of the fields

The files store every value as text. The API turns them into numbers and lists, and names these
fields differently:

| Files | API |
|---|---|
| `weight` | `weight_grams` |
| `width`, `height`, `depth` | `width_millimeters`, `height_millimeters`, `depth_millimeters` |
| `image` | `image_url`, the files have only its end |
| `energy_kcal` | `energy_kilocalories_per_100_grams` |
| `fat`, `saturated_fat`, `carbohydrates`, `sugars`, `fiber`, `proteins`, `salt` | the same with `_grams_per_100_grams` |
| `nutrients` | `nutrients_per_100_grams` |
| `websites` | `website_count` |

All others have the same name. `company`, `derived`, `barcode_type`, `issuing_country`, `unit_gtin`
and `completeness` are not in `products.db`, the API calculates them.

## License

[Open Database License 1.0](https://opendatacommons.org/licenses/odbl/1-0/). The sources and their
licenses are in the [README](https://github.com/tn3w/barcode#licenses) of the repository.
