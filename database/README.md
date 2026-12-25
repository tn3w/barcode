# database

Merges facts into one small file of products, sorted by GTIN, and reads it.

```sh
database merge <facts-directory> <shard> merged/<shard>.ndjson.zst   # for each of the 64 shards
database build merged products.db
database check products.db 3017620422003                             # reads everything
database export products.db                                          # every product as a line of JSON
database metadata products.db
```

If there is no `products.db`, its parts `products.db.000`, `products.db.001`, … are read instead.

## Merging

For each field, the value that most independent origins (websites, or datasets without a website)
agree on wins, then the best source for this field (`quality` in `merge.rs`), then the newest month.
Names agree if they share two distinctive words. The language and website belong to the chosen name.
Lists such as labels, allergens and nutrients are joined, the best source first.
`field_sources` notes which source stated which field if there are several, `websites` the number of
websites if there are several, `first_month` the first month if it is earlier than the newest.
Image addresses are only kept in the short form of Open Facts, all others would need too much space.

| Confidence | Meaning |
|---|---|
| high | At least two independent origins agree on the name |
| low | A code that shops give out themselves, known only from marketplaces (Nudger), no name outside of official registers, or three or more origins of which at most a third agree on the name and none on the brand: a barcode stamped on unrelated products |
| medium | Everything else |

`build` writes brands that differ only in case, spaces and punctuation in their most common spelling.

Facts with another name and another brand than the chosen ones are about another product with the same
barcode. They are left out. Between music and other products, another name is enough.

## Format

| Part | Content |
|---|---|
| Magic | `BARCODE` and the version of the format, `1` |
| Blocks | 1024 products each, one zstd frame with the shared dictionary |
| Dictionary | Up to 16 MiB of texts of evenly sampled products, zstd |
| Index | For each block the distance to the first GTIN of the previous block and its length, zstd |
| Metadata | JSON: date, counts, names of the sources and fields, zstd |
| Footer | Compressed length of dictionary, index and metadata (`u64`, little endian), magic |

Numbers are LEB128 varints, GTINs are stored without their check digit. A block has the number of
products, then these columns:

1. GTINs as distance to the previous one
2. Months as one byte, counted from 2012-01 as 1, 0 is unknown
3. Confidence as one byte: high, medium, low
4. Sources as a bitmask, bit 0 is the first source in the metadata
5. Websites, then each field in the order of the metadata: length in bytes and the values separated by
   line breaks, or length 0 if no product of the block has one

The metadata names sources and fields, so new ones do not change the format. A reader older than a
new source or field refuses the file, so update the site before the database. Each zstd frame has a
checksum. A lookup reads and unpacks one block. The dictionary and the index stay in memory.
