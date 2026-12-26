# details

Reads a category, measures and labels out of the name of a product, its content out of the printed
quantity and allergens out of the ingredients. Everything in `Details` is
derived, no source states it: never store it, and show it apart from the facts of sources.

`model/categories.tsv` is a part of the
[Shopify Product Taxonomy](https://github.com/Shopify/product-taxonomy) v2026-11 with its ids, under
the MIT license in `model/LICENSE`. The model was trained on the taxonomy and on facts of `sources`
and `crawler`.

| File | Content |
|---|---|
| `model/categories.tsv` | Ids and names of the categories |
| `model/terms.tsv` | Words of shops and names for each category, written by hand |
| `model/judged.tsv` | Names of Nudger with their right categories, judged by hand, never trained on |
| `model/model.bin` | The classifier |
| `src/labels.tsv` | Label, wording as a regular expression, wordings that rule it out |
| `src/allergens.tsv` | The same for allergens in English ingredients |

A wording is only added if at least 97 of 100 hits, judged by hand, are right. Labels are only read
for food, except FSC and PEFC. Allergens are only right for ingredients without notes about traces,
as in FoodData Central.

`crates/details/train.sh` makes `model.bin` again and prints its quality on websites and brands it has not
seen and on `judged.tsv`. It downloads what is missing in `data/facts`, about 10 GB, most of it
Nudger. Artifacts `facts-*` of the workflows can be unpacked there instead.

`cargo run --release --package details --example derive` shows what is read from lines of
`<brand><tab><name>`.
