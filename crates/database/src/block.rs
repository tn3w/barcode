use std::cell::OnceCell;

use anyhow::{Context, Result, ensure};
use products::{Field, Gtin, Source};

use crate::{Confidence, Metadata, Product};

pub const MAGIC: &[u8; 8] = b"BARCODE\x01";
pub const PRODUCTS_PER_BLOCK: usize = 1024;
pub const LARGEST_BLOCK: usize = 16 << 20;
pub const LARGEST_SECTION: usize = 64 << 20;
pub const FOOTER_LENGTH: usize = 3 * 8 + MAGIC.len();

const FIRST_YEAR: u32 = 2012;
const CONFIDENCES: [Confidence; 3] =
    [Confidence::High, Confidence::Medium, Confidence::Low];

pub fn encode(products: &[Product], metadata: &Metadata) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    let mut previous = products.first().map_or(0, |product| payload(product.gtin));
    write_varint(&mut bytes, products.len() as u64);

    for product in products {
        write_varint(&mut bytes, payload(product.gtin) - previous);
        previous = payload(product.gtin);
    }
    bytes.extend(products.iter().map(|product| month_code(&product.month)));
    bytes.extend(products.iter().map(|product| product.confidence as u8));
    for product in products {
        write_varint(&mut bytes, source_bits(product, &metadata.sources));
    }

    write_column(&mut bytes, products, |product| product.website.as_deref())?;
    for field in &metadata.fields {
        write_column(&mut bytes, products, |product| {
            product.fields.get(field).map(String::as_str)
        })?;
    }
    ensure!(bytes.len() <= LARGEST_BLOCK, "block is too large");
    Ok(bytes)
}

fn write_column(
    bytes: &mut Vec<u8>,
    products: &[Product],
    text: impl Fn(&Product) -> Option<&str>,
) -> Result<()> {
    let texts: Vec<&str> = products.iter().map(|p| text(p).unwrap_or("")).collect();
    if texts.iter().all(|text| text.is_empty()) {
        write_varint(bytes, 0);
        return Ok(());
    }

    ensure!(!texts.iter().any(|text| text.contains('\n')), "line break");
    let column = texts.join("\n");
    write_varint(bytes, column.len() as u64);
    bytes.extend(column.as_bytes());
    Ok(())
}

pub struct Block<'a> {
    pub gtins: Vec<Gtin>,
    metadata: &'a Metadata,
    months: &'a [u8],
    confidences: &'a [u8],
    source_bits: Vec<u64>,
    websites: Column<'a>,
    fields: Vec<Column<'a>>,
}

struct Column<'a> {
    text: &'a str,
    lines: OnceCell<Vec<&'a str>>,
}

impl<'a> Block<'a> {
    pub fn decode(
        mut bytes: &'a [u8],
        first: u64,
        metadata: &'a Metadata,
    ) -> Result<Self> {
        let rest = &mut bytes;
        let count = read_varint(rest)? as usize;
        ensure!(
            (1..=PRODUCTS_PER_BLOCK).contains(&count),
            "wrong block size"
        );

        let mut previous = first;
        let gtins = (0..count)
            .map(|_| {
                let next = previous.checked_add(read_varint(rest)?);
                previous = next.context("wrong barcode")?;
                gtin(previous)
            })
            .collect::<Result<_>>()?;

        Ok(Self {
            gtins,
            metadata,
            months: take(rest, count)?,
            confidences: take(rest, count)?,
            source_bits: (0..count)
                .map(|_| read_varint(rest))
                .collect::<Result<_>>()?,
            websites: read_column(rest, count)?,
            fields: metadata
                .fields
                .iter()
                .map(|_| read_column(rest, count))
                .collect::<Result<_>>()?,
        })
    }

    pub fn texts(&self, position: usize) -> Texts<'_, 'a> {
        Texts {
            gtin: self.gtins[position],
            sources: self.source_bits[position].count_ones() as usize,
            block: self,
            position,
        }
    }

    pub fn product(&self, position: usize) -> Result<Product> {
        let text = |column: &Column| {
            let text = column.get(position);
            (!text.is_empty()).then(|| text.to_owned())
        };
        let confidence = CONFIDENCES.get(self.confidences[position] as usize);

        Ok(Product {
            gtin: self.gtins[position],
            month: month(self.months[position]),
            website: text(&self.websites),
            confidence: *confidence.context("wrong confidence")?,
            sources: self
                .metadata
                .sources
                .iter()
                .enumerate()
                .filter(|(bit, _)| self.source_bits[position] >> bit & 1 == 1)
                .map(|(_, source)| *source)
                .collect(),
            fields: self
                .metadata
                .fields
                .iter()
                .zip(&self.fields)
                .filter_map(|(field, column)| Some((*field, text(column)?)))
                .collect(),
        })
    }
}

pub struct Texts<'a, 'b> {
    pub gtin: Gtin,
    pub sources: usize,
    block: &'a Block<'b>,
    position: usize,
}

impl Texts<'_, '_> {
    pub fn get(&self, field: Field) -> &str {
        let fields = &self.block.metadata.fields;
        let column = fields.iter().position(|other| *other == field);
        column.map_or("", |column| self.block.fields[column].get(self.position))
    }
}

impl<'a> Column<'a> {
    fn get(&self, position: usize) -> &'a str {
        let lines = self.lines.get_or_init(|| self.text.split('\n').collect());
        lines.get(position).copied().unwrap_or_default()
    }
}

fn read_column<'a>(bytes: &mut &'a [u8], count: usize) -> Result<Column<'a>> {
    let length = read_varint(bytes)? as usize;
    let text = str::from_utf8(take(bytes, length)?)?;
    let breaks = text.bytes().filter(|byte| *byte == b'\n').count();
    ensure!(length == 0 || breaks + 1 == count, "wrong column size");
    Ok(Column {
        text,
        lines: OnceCell::new(),
    })
}

pub fn payload(gtin: Gtin) -> u64 {
    gtin.number() / 10
}

fn gtin(payload: u64) -> Result<Gtin> {
    let base = payload.checked_mul(10).context("wrong barcode")?;
    (0..10)
        .find_map(|check_digit| Gtin::from_number(base.checked_add(check_digit)?))
        .context("wrong barcode")
}

fn month_code(month: &Option<String>) -> u8 {
    let code = month.as_ref().and_then(|month| {
        let (year, month) = month.split_once('-')?;
        let years = year.parse::<u32>().ok()?.checked_sub(FIRST_YEAR)?;
        let month = month
            .parse()
            .ok()
            .filter(|month| (1..=12).contains(month))?;
        years.checked_mul(12)?.checked_add(month)?.try_into().ok()
    });
    code.unwrap_or(0)
}

fn month(code: u8) -> Option<String> {
    let months = u32::from(code).checked_sub(1)?;
    Some(format!(
        "{}-{:02}",
        FIRST_YEAR + months / 12,
        months % 12 + 1
    ))
}

fn source_bits(product: &Product, sources: &[Source]) -> u64 {
    sources
        .iter()
        .enumerate()
        .filter(|(_, source)| product.sources.contains(source))
        .map(|(bit, _)| 1 << bit)
        .sum()
}

pub fn write_varint(bytes: &mut Vec<u8>, mut number: u64) {
    while number >= 0x80 {
        bytes.push(number as u8 | 0x80);
        number >>= 7;
    }
    bytes.push(number as u8);
}

pub fn read_varint(bytes: &mut &[u8]) -> Result<u64> {
    let mut number = 0;

    for shift in (0..63).step_by(7) {
        let byte = take(bytes, 1)?[0];
        number |= u64::from(byte & 0x7f) << shift;
        if byte < 0x80 {
            return Ok(number);
        }
    }
    anyhow::bail!("wrong number")
}

fn take<'a>(bytes: &mut &'a [u8], length: usize) -> Result<&'a [u8]> {
    bytes.split_off(..length).context("block ends too early")
}
