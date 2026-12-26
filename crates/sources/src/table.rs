use std::io::Read;

use anyhow::{Context, Result};
use csv::{ByteRecord, Reader, ReaderBuilder, StringRecord};
use jiff::Timestamp;
use products::{Field, Source};

use crate::clean;
use crate::facts::Facts;

pub struct Table {
    pub source: Source,
    pub codes: &'static [&'static str],
    pub month: Option<&'static str>,
    pub fields: &'static [(Field, &'static str)],
}

impl Table {
    pub fn read(&self, mut reader: Reader<impl Read>, facts: &mut Facts) -> Result<u64> {
        let headers = reader.headers()?.clone();
        let column = |name: &str| {
            let position = headers.iter().position(|header| header == name);
            position.with_context(|| format!("no column {name}"))
        };

        let codes = self
            .codes
            .iter()
            .map(|name| column(name))
            .collect::<Result<Vec<_>>>()?;
        let fields = self
            .fields
            .iter()
            .map(|(field, name)| Ok((*field, column(name)?)))
            .collect::<Result<Vec<_>>>()?;
        let date = self.month.map(column).transpose()?;
        let this_month = this_month();
        let mut row = ByteRecord::new();
        let mut rows = 0;

        while reader.read_byte_record(&mut row)? {
            rows += 1;
            let text = StringRecord::from_byte_record_lossy(row);
            let value = |position| text.get(position).unwrap_or_default();
            let month =
                date.map_or(Some(this_month.as_str()), |date| value(date).get(..7));

            for code in &codes {
                let values = fields
                    .iter()
                    .map(|(field, position)| (*field, value(*position)))
                    .chain(label(self.source).map(|label| (Field::Labels, label)));
                let code = value(*code).replace(' ', "");
                facts.save(clean::product(&code).and_then(|gtin| {
                    clean::fact(gtin, self.source, month.unwrap_or_default(), values)
                }))?;
            }
            row = text.into_byte_record();
        }
        Ok(rows)
    }
}

fn label(source: Source) -> Option<&'static str> {
    match source {
        Source::EnergyStar => Some("en:energy-star"),
        Source::EuEcolabel => Some("en:eu-ecolabel"),
        _ => None,
    }
}

pub fn separated_by(delimiter: u8, table: impl Read) -> Reader<impl Read> {
    ReaderBuilder::new()
        .delimiter(delimiter)
        .flexible(true)
        .buffer_capacity(1 << 20)
        .from_reader(table)
}

pub fn this_month() -> String {
    Timestamp::now().strftime("%Y-%m").to_string()
}
