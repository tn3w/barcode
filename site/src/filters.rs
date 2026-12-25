use askama::{Result, Values};

#[askama::filter_fn]
pub fn thousands(number: &u64, _: &dyn Values) -> Result<String> {
    let digits = number.to_string();
    let groups = digits.as_bytes().rchunks(3).rev();
    let groups: Vec<_> = groups.map(String::from_utf8_lossy).collect();
    Ok(groups.join(","))
}
