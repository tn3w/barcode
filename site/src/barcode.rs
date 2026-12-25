use products::Gtin;

use crate::failure::Failure;

const LENGTHS: [usize; 4] = [8, 12, 13, 14];

pub fn parse(text: &str) -> Result<Gtin, Failure> {
    let digits = text.replace([' ', '-'], "");
    let digits = digits.as_str();
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(Failure::invalid(
            "invalid_characters",
            "A barcode has only digits, spaces and hyphens.",
        ));
    }
    if !LENGTHS.contains(&digits.len()) {
        let length = digits.len();
        let message = format!("A barcode has 8, 12, 13 or 14 digits, not {length}.");
        return Err(Failure::invalid("invalid_length", message));
    }

    let gtin = Gtin::parse(digits)
        .or_else(|| Gtin::from_upc_e(digits))
        .ok_or_else(|| wrong_check_digit(digits))?;
    if gtin.is_book() {
        let message = format!("{gtin} is a book: look it up at https://shlf.bid");
        return Err(Failure::missing("book", message));
    }
    Ok(gtin)
}

fn wrong_check_digit(digits: &str) -> Failure {
    let start = &digits[..digits.len() - 1];
    let expected =
        (0..10).find(|digit| Gtin::parse(&format!("{start}{digit}")).is_some());
    let message = match expected {
        Some(digit) => format!("The check digit is wrong: after {start} comes {digit}."),
        None => "This is not a barcode.".into(),
    };
    Failure::invalid("invalid_check_digit", message)
}

pub fn unknown(gtin: Gtin) -> Failure {
    Failure::missing(
        "unknown_product",
        format!("No product is known for {gtin}."),
    )
}
