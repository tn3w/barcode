use std::fmt;

use serde::{Deserialize, Serialize};

const LENGTHS: [usize; 4] = [8, 12, 13, 14];
const LARGEST: u64 = 99_999_999_999_999;

#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct Gtin(u64);

impl Gtin {
    pub fn parse(text: &str) -> Option<Self> {
        let digits = text.trim();
        let is_number = digits.bytes().all(|byte| byte.is_ascii_digit());

        if !is_number || !LENGTHS.contains(&digits.len()) {
            return None;
        }
        Self::from_number(digits.parse().ok()?)
    }

    pub fn from_number(number: u64) -> Option<Self> {
        let is_valid =
            (1..=LARGEST).contains(&number) && check_sum(number).is_multiple_of(10);
        is_valid.then_some(Self(number))
    }

    pub fn from_upc_e(text: &str) -> Option<Self> {
        let is_upc_e = text.len() == 8 && text.starts_with(['0', '1']);
        if !is_upc_e || !text.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        let (system, check) = (&text[..1], &text[7..]);
        let middle = match &text[6..7] {
            last @ ("0" | "1" | "2") => {
                format!("{}{last}0000{}", &text[1..3], &text[3..6])
            }
            "3" => format!("{}00000{}", &text[1..4], &text[4..6]),
            "4" => format!("{}00000{}", &text[1..5], &text[5..6]),
            last => format!("{}0000{last}", &text[1..6]),
        };
        Self::parse(&format!("{system}{middle}{check}"))
    }

    pub fn number(self) -> u64 {
        self.0
    }

    pub fn unit_in_case(self) -> Option<Self> {
        if self.barcode_type() != BarcodeType::Case {
            return None;
        }
        let start = self.0 % 10_000_000_000_000 / 10 * 10;
        (0..10).find_map(|digit| Self::from_number(start + digit))
    }

    pub fn is_book(self) -> bool {
        matches!(self.0 / 10_000_000_000, 978 | 979)
    }

    pub fn barcode_type(self) -> BarcodeType {
        let prefix = self.0 / 10_000_000_000;

        match prefix {
            _ if self.is_store_internal() => BarcodeType::StoreInternal,
            _ if self.0 <= 99_999_999 => BarcodeType::Ean8,
            977 => BarcodeType::Periodical,
            978 | 979 => BarcodeType::Book,
            50..=59 | 980..=984 | 990..=999 => BarcodeType::Coupon,
            0..=99 => BarcodeType::UpcA,
            100..=999 => BarcodeType::Ean13,
            9000.. => BarcodeType::VariableMeasure,
            _ => BarcodeType::Case,
        }
    }

    pub fn is_store_internal(self) -> bool {
        let prefix = self.0 / 10_000_000_000;
        matches!(prefix, 20..=29 | 40..=49 | 200..=299)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BarcodeType {
    Ean8,
    UpcA,
    Ean13,
    Case,
    VariableMeasure,
    StoreInternal,
    Book,
    Periodical,
    Coupon,
}

impl fmt::Display for Gtin {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        let width = match self.0 {
            0..=99_999_999 => 8,
            100_000_000..=9_999_999_999_999 => 13,
            _ => 14,
        };
        write!(formatter, "{:0width$}", self.0)
    }
}

fn check_sum(number: u64) -> u64 {
    (0..14)
        .map(|position| {
            let digit = number / 10u64.pow(position) % 10;
            if position % 2 == 0 { digit } else { digit * 3 }
        })
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_every_length() {
        for code in [
            "96385074",
            "036000291452",
            "4006381333931",
            "10614141000415",
        ] {
            assert!(Gtin::parse(code).is_some(), "{code}");
        }
    }

    #[test]
    fn rejects_wrong_codes() {
        for code in ["4006381333932", "123", "00000000", "400638133393a", ""] {
            assert!(Gtin::parse(code).is_none(), "{code}");
        }
    }

    #[test]
    fn same_product_has_one_number() {
        assert_eq!(Gtin::parse("036000291452"), Gtin::parse("0036000291452"));
        assert_eq!(Gtin::parse("36000291452").map(Gtin::number), None);
    }

    #[test]
    fn expands_short_american_codes() {
        for (short, long) in [
            ("04252614", "042100005264"),
            ("01234133", "012300000413"),
            ("01234543", "012340000053"),
            ("01234565", "012345000065"),
        ] {
            assert_eq!(Gtin::from_upc_e(short), Gtin::parse(long), "{short}");
            assert!(Gtin::parse(long).is_some(), "{long}");
        }
        assert_eq!(Gtin::from_upc_e("01234566"), None);
        assert_eq!(Gtin::from_upc_e("96385074"), None);
    }

    #[test]
    fn finds_the_unit_in_a_case() {
        let unit = |code| Gtin::parse(code).unwrap().unit_in_case();
        assert_eq!(unit("10614141000415"), Gtin::parse("0614141000418"));
        assert_eq!(unit("0614141000418"), None);
    }

    #[test]
    fn displays_as_printed() {
        assert_eq!(Gtin::parse("96385074").unwrap().to_string(), "96385074");
        assert_eq!(
            Gtin::parse("036000291452").unwrap().to_string(),
            "0036000291452"
        );
    }

    #[test]
    fn recognizes_special_prefixes() {
        assert!(Gtin::parse("9780306406157").unwrap().is_book());
        assert!(Gtin::parse("2000000000008").unwrap().is_store_internal());
        assert!(!Gtin::parse("4006381333931").unwrap().is_store_internal());
    }

    #[test]
    fn knows_types_of_barcodes() {
        for (code, expected) in [
            ("96385074", BarcodeType::Ean8),
            ("036000291452", BarcodeType::UpcA),
            ("4006381333931", BarcodeType::Ean13),
            ("10614141000415", BarcodeType::Case),
            ("90614141000411", BarcodeType::VariableMeasure),
            ("2000000000008", BarcodeType::StoreInternal),
            ("9780306406157", BarcodeType::Book),
            ("9771234567898", BarcodeType::Periodical),
        ] {
            let gtin = Gtin::parse(code).unwrap_or_else(|| panic!("{code}"));
            assert_eq!(gtin.barcode_type(), expected, "{code}");
        }
    }
}
