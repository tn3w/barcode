#!/bin/sh
set -eu
cd "$(dirname "$0")/../.."

taxonomy=https://raw.githubusercontent.com/Shopify/product-taxonomy/v2026-11/dist
languages="bg-BG cs da de el en es fi fr hr-HR hu it nb nl pl pt-BR pt-PT ro-RO ru sk-SK
sl-SI sv tr"
kinds="open-facts nudger musicbrainz medicines supplement-labels open-product-data
price-lists energy-star eu-ecolabel"

mkdir -p data/taxonomy
for language in $languages; do
    curl --fail --silent --show-error --output "data/taxonomy/$language.txt" \
        "$taxonomy/$language/categories.txt"
done

for kind in $kinds; do
    [ -d "data/facts/$kind" ] && continue
    cargo run --release --package sources -- "$kind" "data/facts/$kind"
done
rm -rf data/facts/nudger/[1-9]*

[ -d data/facts/crawl ] || cargo run --release --package crawler -- \
    common-crawl CC-MAIN-2026-51 1/12 data/facts/crawl --minutes 300

cargo run --release --package details --example train -- \
    data/facts data/taxonomy crates/details/model/model.bin
