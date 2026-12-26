# Contributing

Bug reports, new sources, wrong products and code are welcome.

| You want to | Go to |
|---|---|
| Report a bug, a wrong product or an idea | [Issues](https://github.com/tn3w/barcode/issues/new) |
| Report a security problem | [SECURITY.md](SECURITY.md) |
| Change the code | [Setup](#setup), then [Workflow](#workflow) |

New here? Small tasks that need little knowledge of the code:

- add a shop that states barcodes to [shops.txt](../crates/crawler/shops.txt)
- add a well-known label to [labels.tsv](../crates/products/src/labels.tsv)
- pick a [good first issue](https://github.com/tn3w/barcode/labels/good%20first%20issue)

## Who decides

[tn3w](https://github.com/tn3w) maintains this project alone: reviews and merges changes, makes
the releases and answers security reports. Decisions are made in the open, in issues and pull
requests, and anyone can argue for a different one there. Contributors need no special access.
Everyone follows the [Code of Conduct](CODE_OF_CONDUCT.md).

## Setup

You need [Rust](https://rustup.rs), the current stable version, and a C compiler for zstd.

```sh
cargo build
cargo test
```

To run the API and the page, download a [release](https://github.com/tn3w/barcode/releases/latest)
into a directory:

```sh
cargo run --release --package site <directory> 127.0.0.1:8000
```

The table in the [README](../README.md) says what each crate does. Data flows from `sources` and
`crawler` through `database`, `search` and `companies` to `site`. The file formats are described in
[database](../crates/database/README.md#format) and [companies](../crates/companies/README.md#format).

## Workflow

1. For a large change, open an issue first so we can agree on it.
2. Fork and branch off `main`. One topic per pull request.
3. Make the change. Every bug fix and every major new feature needs automated tests.
4. Run the checks:

   ```sh
   cargo fmt --check
   cargo clippy --all-targets -- -D warnings
   cargo test
   ```

5. Open the pull request. Say what changed and how you tested it.

Changed how database files are read? Fuzz the reader too, as CI does:

```sh
cargo install cargo-fuzz
cd crates/database
cargo fuzz run --sanitizer none database -- -max_total_time=60
```

### Review

Pull requests from contributors are read line by line before they are merged. A change is
accepted when:

- it covers one topic and is no larger than needed
- its tests fail without the change and pass with it
- it is safe: new dependencies, requests and workflow permissions need a reason
- the documentation still fits, and [CHANGELOG.md](../CHANGELOG.md) names what users notice
- all checks on GitHub pass

### Sources

A new source needs a license that allows passing the data on and commercial use. Add it with its
license to the [README](../README.md#licenses). Leave out personal data and prices.

## Style

- `cargo fmt` decides the format, and any warning of Clippy fails the build.
- Follow the surrounding code. Less code beats more code.
- Self-documenting names, early returns, shallow nesting, at most 90 characters per line.
- Comments only say why.
- Tests build their own data with invented products.

## Releases

The workflow `build` publishes a release named by its date, such as `data-2026-12-25`. A second
one on the same day also gets the time. The last three are kept.

## License

The code is under [Apache-2.0](../LICENSE), and so is what you contribute.
