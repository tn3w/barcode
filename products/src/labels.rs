use std::collections::BTreeMap;
use std::sync::LazyLock;

const TABLE: &str = include_str!("labels.tsv");

pub static LABELS: LazyLock<BTreeMap<&str, Label>> = LazyLock::new(|| {
    let rows = TABLE.lines().skip(1).filter_map(read_row);
    rows.collect()
});

pub struct Label {
    pub name: &'static str,
    pub region: Option<&'static str>,
    pub kind: &'static str,
    pub synonyms: Vec<&'static str>,
}

fn read_row(line: &'static str) -> Option<(&'static str, Label)> {
    let mut columns = line.split('\t');
    let identifier = columns.next()?;

    let label = Label {
        name: columns.next()?,
        region: columns.next().filter(|region| !region.is_empty()),
        kind: columns.next()?,
        synonyms: columns.next()?.split_whitespace().collect(),
    };
    Some((identifier, label))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_every_row() {
        assert_eq!(LABELS.len(), TABLE.lines().count() - 1);

        let haltungsform = &LABELS["de:haltungsform-3-frischluftklima"];
        assert_eq!(haltungsform.name, "Haltungsform 3");
        assert_eq!(haltungsform.region, Some("Germany"));
        assert_eq!(haltungsform.kind, "animal_welfare");
        assert_eq!(LABELS["en:halal"].region, None);
    }
}
