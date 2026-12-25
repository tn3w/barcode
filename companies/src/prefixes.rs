use std::collections::{HashMap, HashSet};
use std::hash::Hash;

use anyhow::Result;
use products::Gtin;

const SHORTEST: u32 = 7;
const LONGEST: u32 = 11;
const DIGITS: u32 = 12;
const FEWEST_PRODUCTS: usize = 10;
const FEWEST_BRANCHES: usize = 3;
const SHARE: f64 = 0.95;
const NUMBER_IN_EXAMPLES: u64 = 6_901_234;
const NUMBER_OF_MANY_SHOPS: u64 = 8_600_000;

#[derive(Debug, PartialEq)]
pub struct Prefix<Owner> {
    pub first: u64,
    pub last: u64,
    pub owner: Owner,
}

pub fn payload(gtin: Gtin) -> Option<u64> {
    let number = gtin.number();
    let payload = number % 10_000_000_000_000 / 10;
    let has_company_prefix = number >= 100_000_000
        && !gtin.is_store_internal()
        && !gtin.is_book()
        && !is_invented(payload);
    has_company_prefix.then_some(payload)
}

fn is_invented(payload: u64) -> bool {
    let start = payload / 1_000_000;
    let is_one_digit = start > 0 && start.is_multiple_of(111_111);
    is_one_digit
        || matches!(start, 12_345 | 123_456 | 987_654)
        || [NUMBER_IN_EXAMPLES, NUMBER_OF_MANY_SHOPS].contains(&(payload / 100_000))
}

pub fn find_prefixes<Owner: Clone + Eq + Hash>(
    products: impl Iterator<Item = Result<(u64, Owner)>>,
) -> Result<Vec<Prefix<Owner>>> {
    let block = 10u64.pow(DIGITS - SHORTEST);
    let mut prefixes = Vec::new();
    let mut group: Vec<(u64, Owner)> = Vec::new();

    for product in products {
        let product = product?;
        if group
            .first()
            .is_some_and(|first| first.0 / block != product.0 / block)
        {
            divide(&group, SHORTEST, &mut prefixes);
            group.clear();
        }
        group.push(product);
    }
    divide(&group, SHORTEST, &mut prefixes);
    prefixes.sort_by_key(|prefix| (prefix.first, prefix.last));
    Ok(prefixes)
}

fn divide<Owner: Clone + Eq + Hash>(
    products: &[(u64, Owner)],
    length: u32,
    prefixes: &mut Vec<Prefix<Owner>>,
) {
    if products.len() < FEWEST_PRODUCTS {
        return;
    }

    let size = 10u64.pow(DIGITS - length);
    let next_digits: HashSet<u64> = products
        .iter()
        .map(|(payload, _)| payload / (size / 10))
        .collect();
    let owner = main_owner(products).filter(|_| next_digits.len() >= FEWEST_BRANCHES);
    if let Some(owner) = owner {
        let first = products[0].0 / size * size;
        prefixes.push(Prefix {
            first,
            last: first + size - 1,
            owner: owner.clone(),
        });
        return;
    }

    if length < LONGEST {
        for part in
            products.chunk_by(|left, right| left.0 / (size / 10) == right.0 / (size / 10))
        {
            divide(part, length + 1, prefixes);
        }
    }
}

fn main_owner<Owner: Eq + Hash>(products: &[(u64, Owner)]) -> Option<&Owner> {
    let mut counts: HashMap<&Owner, usize> = HashMap::new();
    for (_, owner) in products {
        *counts.entry(owner).or_default() += 1;
    }
    let (owner, count) = counts.into_iter().max_by_key(|(_, count)| *count)?;
    (count as f64 >= products.len() as f64 * SHARE).then_some(owner)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn prefixes(products: &[(u64, &'static str)]) -> Vec<Prefix<&'static str>> {
        find_prefixes(products.iter().map(|product| Ok(*product))).unwrap()
    }

    #[test]
    fn invented_prefixes_have_no_owner() {
        for code in ["1111111000076", "6901234005110", "8600000241964"] {
            assert_eq!(Gtin::parse(code).map(payload), Some(None), "{code}");
        }
        let pen = Gtin::parse("4006381333931").unwrap();
        assert_eq!(payload(pen), Some(400_638_133_393));
    }

    #[test]
    fn finds_the_shortest_prefix_of_one_owner() {
        let products: Vec<_> = (0..10)
            .map(|item| (400_638_100_000 + item * 10_000, "pen"))
            .collect();
        assert_eq!(
            prefixes(&products),
            [Prefix {
                first: 400_638_100_000,
                last: 400_638_199_999,
                owner: "pen"
            }]
        );
    }

    #[test]
    fn divides_shared_prefixes() {
        let mut products: Vec<_> = (0..10)
            .map(|item| (400_638_110_000 + item * 1000, "pen"))
            .collect();
        products.extend((0..10).map(|item| (400_638_120_000 + item * 1000, "tea")));
        let owners: Vec<_> = prefixes(&products)
            .iter()
            .map(|p| (p.first, p.owner))
            .collect();
        assert_eq!(owners, [(400_638_110_000, "pen"), (400_638_120_000, "tea")]);
    }

    #[test]
    fn sorts_prefixes_when_longer_barcodes_follow() {
        let pens = |start: u64| (0..10).map(move |item| (start + item * 10_000, "pen"));
        let products: Vec<_> =
            pens(400_638_100_000).chain(pens(100_638_100_000)).collect();
        let firsts: Vec<_> = prefixes(&products).iter().map(|p| p.first).collect();
        assert_eq!(firsts, [100_638_100_000, 400_638_100_000]);
    }

    #[test]
    fn needs_products_in_several_places() {
        let products =
            [0, 0, 0, 0, 0, 1, 1, 1, 1, 1].map(|item| (400_638_100_000 + item, "pen"));
        assert_eq!(prefixes(&products), []);
        assert_eq!(prefixes(&products[..3]), []);
    }
}
