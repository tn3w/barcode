use std::thread;

use anyhow::{Result, ensure};
use products::{Field, Source};
use serde::Deserialize;
use ureq::Agent;

use crate::clean;
use crate::download::{agent, read_text};
use crate::facts::Facts;

const FILMS_AND_GAMES: &str = "https://catalogue.bnf.fr/api/SRU?version=1.2\
                               &operation=searchRetrieve\
                               &query=bib.ean+any+%220*+1*+2*+3*+4*+5*+6*+7*+8*+9*%22\
                               +and+(bib.doctype+any+%22h%22\
                               +or+bib.anywhere+all+%22jeu+vid%C3%A9o%22)";
const RECORDS_PER_PAGE: usize = 100;
const PARALLEL_REQUESTS: usize = 2;
const VAGUE_GENRES: [&str; 5] =
    ["édition", "document", "oeuvre", "fiction", "non fiction"];

#[derive(Deserialize)]
struct Page {
    #[serde(rename = "numberOfRecords")]
    total: usize,
    #[serde(default)]
    records: Records,
}

#[derive(Default, Deserialize)]
struct Records {
    #[serde(default)]
    record: Vec<Record>,
}

#[derive(Deserialize)]
struct Record {
    #[serde(rename = "recordData")]
    data: RecordData,
    #[serde(rename = "extraRecordData")]
    extra: Extra,
}

#[derive(Deserialize)]
struct RecordData {
    record: Unimarc,
}

#[derive(Deserialize)]
struct Unimarc {
    #[serde(default)]
    datafield: Vec<DataField>,
}

#[derive(Deserialize)]
struct DataField {
    #[serde(rename = "@tag")]
    tag: String,
    #[serde(default)]
    subfield: Vec<SubField>,
}

#[derive(Deserialize)]
struct SubField {
    #[serde(rename = "@code")]
    code: String,
    #[serde(rename = "$text", default)]
    text: String,
}

#[derive(Deserialize)]
struct Extra {
    #[serde(default)]
    attr: Vec<Attribute>,
}

#[derive(Deserialize)]
struct Attribute {
    #[serde(rename = "@name")]
    name: String,
    #[serde(rename = "$text", default)]
    text: String,
}

pub fn collect(facts: &mut Facts) -> Result<()> {
    let agent = agent();
    let total = read_page(&agent, 1)?.total;
    let starts: Vec<usize> = (1..=total).step_by(RECORDS_PER_PAGE).collect();
    let mut read = 0;

    for starts in starts.chunks(PARALLEL_REQUESTS) {
        for page in read_pages(&agent, starts)? {
            read += page.records.record.len();
            page.records
                .record
                .iter()
                .try_for_each(|record| save_record(record, facts))?;
        }
    }
    println!("records: {read} of {total}");
    ensure!(read >= total / 100 * 99, "the catalogue is incomplete");
    Ok(())
}

fn read_pages(agent: &Agent, starts: &[usize]) -> Result<Vec<Page>> {
    thread::scope(|scope| {
        let requests: Vec<_> = starts
            .iter()
            .map(|start| scope.spawn(|| read_page(agent, *start)))
            .collect();
        requests
            .into_iter()
            .map(|request| request.join().expect("request panicked"))
            .collect()
    })
}

fn read_page(agent: &Agent, start: usize) -> Result<Page> {
    let address = format!(
        "{FILMS_AND_GAMES}&maximumRecords={RECORDS_PER_PAGE}&startRecord={start}"
    );
    Ok(quick_xml::de::from_str(&read_text(agent, &address)?)?)
}

fn save_record(record: &Record, facts: &mut Facts) -> Result<()> {
    let month = month(&record.extra);
    let record = &record.data.record;
    let values = values(record);

    for barcode in record.texts("073", "a") {
        let fact = clean::product(&barcode.replace([' ', '-'], ""))
            .and_then(|gtin| clean::fact(gtin, Source::Bnf, &month, values.clone()));
        facts.save(fact)?;
    }
    Ok(())
}

fn month(extra: &Extra) -> String {
    let changed = extra
        .attr
        .iter()
        .find(|attribute| attribute.name == "LastModificationDate");
    let date = changed.map(|attribute| attribute.text.as_str());

    match date.and_then(|date| Some((date.get(..4)?, date.get(4..6)?))) {
        Some((year, month)) => format!("{year}-{month}"),
        None => String::new(),
    }
}

fn values(record: &Unimarc) -> Vec<(Field, String)> {
    let mut genres = record.texts("608", "a");
    let genre = genres.find(|genre| {
        let genre = genre.to_lowercase();
        !VAGUE_GENRES.iter().any(|start| genre.starts_with(start))
    });
    let medium = record.texts("200", "b").next();
    let is_game = genre.is_some_and(|genre| genre.starts_with("jeu"));
    let platform = record.texts("716", "a").next().filter(|_| is_game);
    let category: Vec<&str> = [medium, genre, platform].into_iter().flatten().collect();

    let publishers = record.texts("210", "c").chain(record.texts("214", "c"));
    let publisher = publishers.map(before_bracket).next();
    let quantity = record.texts("215", "a").map(before_bracket).next();
    let model = record.texts("071", "a").next();

    let mut values = vec![
        (Field::Name, record.title()),
        (Field::Category, category.join(" > ")),
    ];
    let others = [
        (Field::Brand, publisher),
        (Field::Quantity, quantity),
        (Field::Model, model),
    ];
    let others = others.into_iter();
    values.extend(others.filter_map(|(field, text)| Some((field, text?.to_owned()))));
    values
}

fn before_bracket(text: &str) -> &str {
    let text = text.trim_start_matches('[');
    text.split(['(', '[', ']']).next().unwrap_or_default()
}

impl Unimarc {
    fn texts(&self, tag: &str, code: &str) -> impl Iterator<Item = &str> {
        self.datafield
            .iter()
            .filter(move |field| field.tag == tag)
            .flat_map(|field| &field.subfield)
            .filter(move |subfield| subfield.code == code)
            .map(|subfield| subfield.text.as_str())
    }

    fn title(&self) -> String {
        let field = self.datafield.iter().find(|field| field.tag == "200");
        let subfields = field.into_iter().flat_map(|field| &field.subfield);
        let parts: Vec<&str> = subfields
            .take_while(|subfield| subfield.code != "c")
            .filter(|subfield| ["a", "h", "i", "e"].contains(&subfield.code.as_str()))
            .map(|subfield| subfield.text.as_str())
            .collect();
        parts.join(" - ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: &str = r#"<srw:searchRetrieveResponse><srw:numberOfRecords>1
</srw:numberOfRecords><srw:records><srw:record><srw:recordData><mxc:record>
<mxc:leader>     clm  22     3  450 </mxc:leader>
<mxc:datafield tag="071" ind1=" " ind2=" "><mxc:subfield code="b">Nintendo Switch
</mxc:subfield><mxc:subfield code="a">HAC-P-AGGXB</mxc:subfield></mxc:datafield>
<mxc:datafield tag="073"><mxc:subfield code="a">3391892000269</mxc:subfield>
</mxc:datafield>
<mxc:datafield tag="200"><mxc:subfield code="a">Taiko no Tatsujin</mxc:subfield>
<mxc:subfield code="i">Drum'n'fun !</mxc:subfield>
<mxc:subfield code="b">Ressource électronique</mxc:subfield></mxc:datafield>
<mxc:datafield tag="214"><mxc:subfield code="c">[Bandai Namco [éd.]]</mxc:subfield>
</mxc:datafield><mxc:datafield tag="215">
<mxc:subfield code="a">1 cartouche (Nintendo Switch)</mxc:subfield></mxc:datafield>
<mxc:datafield tag="608"><mxc:subfield code="a">édition commerciale</mxc:subfield>
</mxc:datafield><mxc:datafield tag="608"><mxc:subfield code="a">jeu vidéo</mxc:subfield>
</mxc:datafield><mxc:datafield tag="716"><mxc:subfield code="a">Switch</mxc:subfield>
</mxc:datafield></mxc:record></srw:recordData><srw:extraRecordData>
<ixm:attr name="CreationDate">20190115</ixm:attr>
<ixm:attr name="LastModificationDate">20240719</ixm:attr><mn:score>3.5</mn:score>
</srw:extraRecordData></srw:record></srw:records></srw:searchRetrieveResponse>"#;

    #[test]
    fn reads_a_record() {
        let page: Page = quick_xml::de::from_str(PAGE).unwrap();
        let record = &page.records.record[0];
        assert_eq!(page.total, 1);
        assert_eq!(month(&record.extra), "2024-07");

        let gtin = clean::product("3391892000269").unwrap();
        let values = values(&record.data.record);
        let fact = clean::fact(gtin, Source::Bnf, "2024-07", values).unwrap();
        let expected = [
            (Field::Name, "Taiko no Tatsujin - Drum'n'fun !"),
            (Field::Brand, "Bandai Namco"),
            (Field::Model, "HAC-P-AGGXB"),
            (
                Field::Category,
                "Ressource électronique > jeu vidéo > Switch",
            ),
            (Field::Quantity, "1 cartouche"),
        ];
        assert_eq!(
            fact.fields,
            expected.map(|(field, text)| (field, text.into())).into()
        );
    }
}
