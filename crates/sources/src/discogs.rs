use std::collections::HashSet;
use std::io::{BufRead, BufReader};

use anyhow::{Context, Result, ensure};
use flate2::bufread::MultiGzDecoder;
use products::{Fact, Field, Gtin, Source};
use serde::Deserialize;

use crate::clean::{self, Skipped};
use crate::download::{Download, agent, read_text};
use crate::facts::Facts;

const DUMPS: &str = "https://data.discogs.com/";
const DOWNLOAD_FORMAT: &str = "File";
const RELEASES_PER_UNREADABLE: u64 = 1000;

#[derive(Default, Deserialize)]
#[serde(default)]
struct Release {
    title: String,
    artists: Artists,
    labels: Labels,
    formats: Formats,
    genres: Genres,
    identifiers: Identifiers,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Artists {
    artist: Vec<Artist>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Artist {
    name: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Labels {
    label: Vec<Label>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Label {
    #[serde(rename = "@name")]
    name: String,
    #[serde(rename = "@catno")]
    catalogue_number: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Formats {
    format: Vec<Format>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Format {
    #[serde(rename = "@name")]
    name: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Genres {
    genre: Vec<String>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Identifiers {
    identifier: Vec<Identifier>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Identifier {
    #[serde(rename = "@type")]
    kind: String,
    #[serde(rename = "@value")]
    value: String,
}

pub fn collect(facts: &mut Facts) -> Result<()> {
    let agent = agent();
    let years = read_text(&agent, &format!("{DUMPS}?prefix=data/"))?;
    let mut folders = links(&years, "?prefix=data%2F2").rev();

    let dump = folders
        .find_map(|folder| {
            let files = read_text(&agent, &format!("{DUMPS}{folder}"));
            files.map(|files| newest_dump(&files)).transpose()
        })
        .context("no dump of releases")??;
    println!("dump: {dump}");

    let address = format!("{DUMPS}{dump}");
    let download = BufReader::new(Download::open(&agent, &address)?);
    let releases = BufReader::with_capacity(1 << 20, MultiGzDecoder::new(download));
    let count = read_releases(releases, &month(&dump)?, facts)?;
    println!("releases: {count}");
    Ok(())
}

fn links<'a>(page: &'a str, start: &str) -> impl DoubleEndedIterator<Item = &'a str> {
    let addresses = page.split("href=\"").skip(1);
    let addresses = addresses.filter_map(|text| Some(text.split_once('"')?.0));
    let links: Vec<&str> = addresses.filter(|text| text.starts_with(start)).collect();
    links.into_iter()
}

fn newest_dump(files: &str) -> Option<String> {
    links(files, "?download=")
        .rfind(|link| link.ends_with("_releases.xml.gz"))
        .map(str::to_owned)
}

fn month(dump: &str) -> Result<String> {
    let date = dump.rsplit('_').nth(1).context("dump without a date")?;
    ensure!(date.len() == 8, "unknown date {date}");
    Ok(format!("{}-{}", &date[..4], &date[4..6]))
}

fn read_releases(
    mut releases: impl BufRead,
    month: &str,
    facts: &mut Facts,
) -> Result<u64> {
    let mut known = HashSet::new();
    let mut text = String::new();
    let mut count = 0;
    let mut unreadable = 0;

    while releases.read_line(&mut text)? > 0 {
        if !text.ends_with("</release>\n") {
            continue;
        }
        count += 1;

        if text.contains("type=\"Barcode\"") {
            let start = text.find("<release ").context("release without a start")?;
            match quick_xml::de::from_str(&text[start..]) {
                Ok(release) => save_release(&release, month, &mut known, facts)?,
                Err(error) => {
                    eprintln!("unreadable release: {error}");
                    unreadable += 1;
                }
            }
        }
        text.clear();
    }
    ensure!(text.contains("</releases>"), "the dump is incomplete");
    ensure!(
        unreadable <= count / RELEASES_PER_UNREADABLE,
        "{unreadable} of {count} releases are unreadable"
    );
    Ok(count)
}

fn save_release(
    release: &Release,
    month: &str,
    known: &mut HashSet<Gtin>,
    facts: &mut Facts,
) -> Result<()> {
    let is_download = |format: &Format| format.name == DOWNLOAD_FORMAT;

    if release.formats.format.iter().all(is_download) {
        return Ok(());
    }

    let identifiers = release.identifiers.identifier.iter();
    for barcode in identifiers.filter(|identifier| identifier.kind == "Barcode") {
        let fact = clean::product(&barcode.value.replace([' ', '-'], ""))
            .and_then(|gtin| read_release(release, gtin, month));

        match fact {
            Ok(fact) if !known.insert(fact.gtin) => facts.skip(Skipped::Duplicate),
            fact => facts.save(fact)?,
        }
    }
    Ok(())
}

fn read_release(release: &Release, gtin: Gtin, month: &str) -> Result<Fact, Skipped> {
    let artists = release.artists.artist.iter();
    let artists: Vec<&str> = artists.map(|artist| remove_number(&artist.name)).collect();
    let mut values = vec![(
        Field::Name,
        format!("{} - {}", artists.join(", "), release.title),
    )];

    let format = release.formats.format.first();
    let format = format.map(|format| format.name.as_str());
    let genre = release.genres.genre.first().map(String::as_str);
    let category: Vec<&str> = ["Music"].into_iter().chain(format).chain(genre).collect();
    values.push((Field::Category, category.join(" > ")));

    if let Some(label) = release.labels.label.first() {
        values.push((Field::Model, label.catalogue_number.clone()));
        values.push((Field::Brand, label_name(&label.name).to_owned()));
    }
    clean::fact(gtin, Source::Discogs, month, values)
}

fn label_name(name: &str) -> &str {
    if name.starts_with("Not On Label") {
        return "";
    }
    remove_number(name)
}

fn remove_number(name: &str) -> &str {
    let number = |text: &str| text.bytes().all(|byte| byte.is_ascii_digit());

    match name
        .strip_suffix(')')
        .and_then(|name| name.rsplit_once(" ("))
    {
        Some((name, digits)) if number(digits) => name,
        _ => name,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DUMP: &str = r#"<releases>
<release id="1"><title>Stockholm</title><identifiers></identifiers></release>
<release id="2950"><artists><artist><id>3586</id>
<name>Mr. Scruff</name></artist></artists><title>Chipmunk / Fish</title><labels>
<label name="Ninja Tune" catno="ZEN CDS 62" id="109"/></labels><formats>
<format name="CD" qty="1" text=""><descriptions><description>Single</description>
</descriptions></format></formats><genres><genre>Electronic</genre></genres><identifiers>
<identifier type="Barcode" description="" value="5 021392 155128"/>
<identifier type="Matrix / Runout" description="" value="85320 ZENCDS 62MS"/>
</identifiers></release>
</releases>
"#;

    fn read(dump: &str) -> Result<u64> {
        let directory = tempfile::tempdir()?;
        let mut facts = Facts::create(directory.path(), "discogs")?;
        read_releases(dump.as_bytes(), "2026-12", &mut facts)
    }

    #[test]
    fn reads_all_releases() {
        assert_eq!(read(DUMP).unwrap(), 2);
        assert!(read(&DUMP[..DUMP.len() - 20]).is_err());
    }

    #[test]
    fn reads_a_release() {
        let start = DUMP.find("<release id=\"2950\"").unwrap();
        let end = DUMP.find("</releases>").unwrap();
        let release = quick_xml::de::from_str(&DUMP[start..end]).unwrap();
        let gtin = Gtin::parse("5021392155128").unwrap();
        let fact = read_release(&release, gtin, "2026-12").unwrap();

        let expected = [
            (Field::Name, "Mr. Scruff - Chipmunk / Fish"),
            (Field::Brand, "Ninja Tune"),
            (Field::Model, "ZEN CDS 62"),
            (Field::Category, "Music > CD > Electronic"),
        ];
        assert_eq!(
            fact.fields,
            expected.map(|(field, text)| (field, text.into())).into()
        );
    }

    #[test]
    fn survives_missing_values() {
        assert_eq!(read(&DUMP.replace(" catno=\"ZEN CDS 62\"", "")).unwrap(), 2);
        assert!(read(&DUMP.replace("</labels>", "</label>")).is_err());
    }

    #[test]
    fn finds_the_newest_dump() {
        let files = r#"<a href="?download=data%2F2026%2Fdiscogs_20261101_releases.xml.gz">
            <a href="?download=data%2F2026%2Fdiscogs_20261201_releases.xml.gz">
            <a href="?download=data%2F2026%2Fdiscogs_20261201_CHECKSUM.txt">"#;
        let dump = newest_dump(files).unwrap();
        assert!(dump.ends_with("discogs_20261201_releases.xml.gz"));
        assert_eq!(month(&dump).unwrap(), "2026-12");
    }

    #[test]
    fn removes_only_numbers() {
        assert_eq!(remove_number("Vital (2)"), "Vital");
        assert_eq!(remove_number("Pink (UK)"), "Pink (UK)");
        assert_eq!(label_name("Not On Label (Pink Self-released)"), "");
    }
}
