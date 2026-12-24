use std::collections::{HashMap, HashSet};
use std::io::{BufReader, Read};

use anyhow::{Context, Result, bail};
use bzip2::bufread::MultiBzDecoder;
use csv::{Reader, ReaderBuilder, StringRecord};
use products::{Fact, Field, Gtin, Source};
use tar::Archive;

use crate::clean::{self, Skipped};
use crate::download::{Download, agent, read_text};
use crate::facts::Facts;

const DUMPS: &str = "https://ftp.musicbrainz.org/pub/musicbrainz/data/fullexport";
const EMPTY: &str = "\\N";
const DOWNLOAD_FORMAT: &str = "Digital Media";

type Names = HashMap<u32, String>;

#[derive(Default)]
struct Tables {
    artists: Names,
    labels: Names,
    formats: Names,
    media: HashMap<u32, u32>,
    releases: HashMap<u32, Release>,
}

struct Release {
    gtin: Gtin,
    month: String,
    values: Vec<(Field, String)>,
}

pub fn collect(facts: &mut Facts) -> Result<()> {
    let agent = agent();
    let version = read_text(&agent, &format!("{DUMPS}/LATEST"))?;
    let version = version.trim();
    println!("dump: {version}");

    let open = |file: &str| {
        let download = Download::open(&agent, &format!("{DUMPS}/{version}/{file}"))?;
        anyhow::Ok(MultiBzDecoder::new(BufReader::new(download)))
    };
    let known = read_dump(open("mbdump.tar.bz2")?, facts)?;
    read_stubs(open("mbdump-cdstubs.tar.bz2")?, known, facts)
}

fn read_dump(dump: impl Read, facts: &mut Facts) -> Result<HashSet<Gtin>> {
    let mut archive = Archive::new(dump);
    let mut tables = Tables::default();

    for file in archive.entries()? {
        let file = file?;
        let path = file.path()?.into_owned();
        let rows = read_rows(file);

        match path.to_str() {
            Some("mbdump/artist_credit") => tables.artists = read_names(rows, 1)?,
            Some("mbdump/label") => tables.labels = read_names(rows, 2)?,
            Some("mbdump/medium_format") => tables.formats = read_names(rows, 1)?,
            Some("mbdump/medium") => tables.media = read_media(rows)?,
            Some("mbdump/release") => tables.read_releases(rows, facts)?,
            Some("mbdump/release_label") => {
                tables.read_release_labels(rows)?;
                return tables.save(facts);
            }
            _ => {}
        }
    }
    bail!("the dump has no labels of releases")
}

fn read_stubs(
    dump: impl Read,
    mut known: HashSet<Gtin>,
    facts: &mut Facts,
) -> Result<()> {
    for file in Archive::new(dump).entries()? {
        let file = file?;

        if file.path()?.to_str() != Some("mbdump/release_raw") {
            continue;
        }
        for row in read_rows(file).records() {
            let row = row?;

            match read_stub(&row) {
                Ok(fact) if !known.insert(fact.gtin) => facts.skip(Skipped::Duplicate),
                fact => facts.save(fact)?,
            }
        }
        return Ok(());
    }
    bail!("the dump has no stubs")
}

fn read_stub(row: &StringRecord) -> Result<Fact, Skipped> {
    let gtin = clean::product(&row[8])?;
    let name = [text(row, 2), text(row, 1)].join(" - ");
    let name = name.trim_start_matches(" - ").to_owned();
    let values = [(Field::Name, name), (Field::Category, "Music > CD".into())];
    let month = row[4].get(..7).unwrap_or_default();
    clean::fact(gtin, Source::Musicbrainz, month, values)
}

fn read_rows(table: impl Read) -> Reader<impl Read> {
    ReaderBuilder::new()
        .delimiter(b'\t')
        .quoting(false)
        .has_headers(false)
        .buffer_capacity(1 << 20)
        .from_reader(table)
}

fn read_names(mut rows: Reader<impl Read>, column: usize) -> Result<Names> {
    let names = rows.records().map(|row| {
        let row = row?;
        Ok((row[0].parse()?, text(&row, column)))
    });
    names.collect()
}

fn read_media(mut rows: Reader<impl Read>) -> Result<HashMap<u32, u32>> {
    let mut media = HashMap::new();

    for row in rows.records() {
        let row = row?;

        if let Ok(format) = row[3].parse() {
            media.entry(row[1].parse()?).or_insert(format);
        }
    }
    Ok(media)
}

fn text(row: &StringRecord, column: usize) -> String {
    match &row[column] {
        EMPTY => String::new(),
        "[none]" | "[no label]" => String::new(),
        text => text.replace("\\\\", "\\"),
    }
}

impl Tables {
    fn read_releases(
        &mut self,
        mut rows: Reader<impl Read>,
        facts: &mut Facts,
    ) -> Result<()> {
        let mut known = HashSet::new();

        for row in rows.records() {
            let row = row?;
            let (id, barcode) = (row[0].parse()?, &row[9]);
            let format = self.media.get(&id).and_then(|id| self.formats.get(id));
            let format = format.map(String::as_str);

            if ["", EMPTY].contains(&barcode) || format == Some(DOWNLOAD_FORMAT) {
                continue;
            }
            let gtin = match clean::product(barcode) {
                Ok(gtin) if known.insert(gtin) => gtin,
                result => {
                    facts.skip(result.err().unwrap_or(Skipped::Duplicate));
                    continue;
                }
            };

            let artist = self.artists.get(&row[3].parse()?);
            let artist = artist.context("release without an artist")?;
            let name = format!("{artist} - {}", text(&row, 2));
            let category: Vec<&str> = ["Music"].into_iter().chain(format).collect();
            let release = Release {
                gtin,
                month: row[13].get(..7).unwrap_or_default().to_owned(),
                values: vec![
                    (Field::Name, name),
                    (Field::Category, category.join(" > ")),
                ],
            };
            self.releases.insert(id, release);
        }
        Ok(())
    }

    fn read_release_labels(&mut self, mut rows: Reader<impl Read>) -> Result<()> {
        for row in rows.records() {
            let row = row?;
            let Some(release) = self.releases.get_mut(&row[1].parse()?) else {
                continue;
            };

            let label = row[2].parse().ok().and_then(|id| self.labels.get(&id));
            let label = label.map(|label| (Field::Brand, label.clone()));
            release.values.extend(label);
            release.values.push((Field::Model, text(&row, 3)));
        }
        Ok(())
    }

    fn save(self, facts: &mut Facts) -> Result<HashSet<Gtin>> {
        let known = self.releases.values().map(|release| release.gtin).collect();
        self.releases.into_values().try_for_each(
            |Release {
                 gtin,
                 month,
                 values,
             }| {
                facts.save(clean::fact(gtin, Source::Musicbrainz, &month, values))
            },
        )?;
        Ok(known)
    }
}

#[cfg(test)]
mod tests {
    use bzip2::Compression;
    use bzip2::write::BzEncoder;
    use products::read_shard;
    use tar::{Builder, Header};

    use super::*;
    use crate::facts::collected;

    const FILES: [(&str, &str); 6] = [
        ("mbdump/artist_credit", "7\tColosseum II\t1\n"),
        ("mbdump/label", "5\ta\tCastle Communications\n"),
        (
            "mbdump/medium",
            "1\t21\t1\t1\n2\t22\t1\t12\n3\t23\t1\t\\N\n",
        ),
        ("mbdump/medium_format", "1\tCD\n12\tDigital Media\n"),
        (
            "mbdump/release",
            "21\ta\tStrange New Flesh\t7\t1\t1\t1\t1\t2\t\
             5013428801048\t\t0\t-1\t2018-03-04
22\ta\tA download\t7\t1\t1\t7\t1\t2\t9351384140655\t\t0\t-1\t2026-01-09
23\ta\tNo barcode\t7\t1\t1\t1\t1\t2\t\\N\t\t0\t-1\t\\N\n",
        ),
        ("mbdump/release_label", "1\t21\t5\tCLALP 104\t2018-03-04\n"),
    ];

    fn dump(files: &[(&str, &str)]) -> Vec<u8> {
        let encoder = BzEncoder::new(Vec::new(), Compression::fast());
        let mut archive = Builder::new(encoder);

        for (path, rows) in files {
            let mut header = Header::new_gnu();
            header.set_size(rows.len() as u64);
            let rows = rows.as_bytes();
            archive.append_data(&mut header, path, rows).unwrap();
        }
        archive.into_inner().unwrap().finish().unwrap()
    }

    #[test]
    fn joins_tables_without_downloads() {
        let directory = tempfile::tempdir().unwrap();
        let mut facts = Facts::create(directory.path(), "test").unwrap();
        let dump = dump(&FILES);
        read_dump(MultiBzDecoder::new(&dump[..]), &mut facts).unwrap();
        facts.finish().unwrap();

        let facts: Vec<_> = std::fs::read_dir(directory.path())
            .unwrap()
            .map(|shard| shard.unwrap().path().join("test.ndjson.zst"))
            .flat_map(|path| read_shard(&path).unwrap())
            .map(Result::unwrap)
            .collect();
        let expected = [
            (Field::Name, "Colosseum II - Strange New Flesh"),
            (Field::Brand, "Castle Communications"),
            (Field::Model, "CLALP 104"),
            (Field::Category, "Music > CD"),
        ];

        assert_eq!(facts.len(), 1);
        assert_eq!(facts[0].month, "2018-03");
        assert_eq!(
            facts[0].fields,
            expected.map(|(field, text)| (field, text.into())).into()
        );
    }

    #[test]
    fn reads_unknown_stubs() {
        let stubs = "1\tWater Sines\tZ\t2009-06-18\t2009-06-18\t0\t0\t\t634479639357\t
2\tstrip\tkyo\t2011-05-01\t2011-05-01\t0\t0\t\t4988017063354\t
3\tWithout\t\\N\t2011-05-01\t2011-05-01\t0\t0\t\t\\N\t\n";
        let dump = dump(&[("mbdump/release_raw", stubs)]);
        let known = HashSet::from([Gtin::parse("4988017063354").unwrap()]);
        let facts = collected(|facts| {
            read_stubs(MultiBzDecoder::new(&dump[..]), known, facts).map(|()| 1)
        });

        let facts = facts.unwrap();
        assert_eq!(facts.len(), 1);
        assert_eq!(
            facts["0634479639357"].fields[&Field::Name],
            "Z - Water Sines"
        );
    }

    #[test]
    fn refuses_incomplete_dumps() {
        let directory = tempfile::tempdir().unwrap();
        let mut facts = Facts::create(directory.path(), "test").unwrap();
        let without_labels = dump(&FILES[..5]);
        assert!(read_dump(MultiBzDecoder::new(&without_labels[..]), &mut facts).is_err());

        let cut_off = dump(&FILES);
        let cut_off = &cut_off[..cut_off.len() / 2];
        assert!(read_dump(MultiBzDecoder::new(cut_off), &mut facts).is_err());
    }
}
