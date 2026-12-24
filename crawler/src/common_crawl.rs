use std::collections::HashMap;
use std::fs;
use std::io::{BufRead, BufReader, Cursor, Read};
use std::path::Path;
use std::sync::Mutex;
use std::thread;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use flate2::bufread::MultiGzDecoder;
use products::Source;
use serde_json::Value;
use ureq::{Agent, BodyReader};
use url::Url;

use crate::embedded::has_gtin;
use crate::extract::{Page, extract};
use crate::output::{Output, hash};
use crate::pace::Pace;
use crate::progress::Progress;
use crate::stop::Stop;
use crate::{USER_AGENT, text};

const SERVER: &str = "https://data.commoncrawl.org";
const FILE_TIMEOUT: Duration = Duration::from_secs(900);
const RANGE_TIMEOUT: Duration = Duration::from_secs(60);
const ANSWER_TIMEOUT: Duration = Duration::from_secs(20);
const FIRST_PAUSE: Duration = Duration::from_secs(5);
const REQUEST_INTERVAL: Duration = Duration::from_millis(170);
const ATTEMPTS: u32 = 6;
const BUFFER_SIZE: usize = 1 << 20;
const FILES_AT_ONCE: usize = 4;
const HOSTS_AT_ONCE: usize = 4;
const MAX_MISSES: usize = 25;
const MAX_BARREN_BLOCKS: usize = 3;

type Body = BufReader<BodyReader<'static>>;

pub struct CommonCrawl<'a> {
    agent: Agent,
    crawl: &'a str,
    output: &'a Output,
    progress: &'a Progress,
    stop: &'a Stop,
    pace: Pace,
}

struct Record {
    kind: String,
    url: String,
    date: String,
    content: Vec<u8>,
}

impl<'a> CommonCrawl<'a> {
    pub fn new(
        crawl: &'a str,
        output: &'a Output,
        progress: &'a Progress,
        stop: &'a Stop,
    ) -> Self {
        let agent = Agent::config_builder()
            .user_agent(USER_AGENT)
            .timeout_global(Some(FILE_TIMEOUT))
            .timeout_connect(Some(ANSWER_TIMEOUT))
            .timeout_recv_response(Some(ANSWER_TIMEOUT))
            .build()
            .into();
        Self {
            agent,
            crawl,
            output,
            progress,
            stop,
            pace: Pace::new(REQUEST_INTERVAL),
        }
    }

    pub fn read_files(&self, part: usize, parts: usize) -> Result<()> {
        let list = self.open(&format!("crawl-data/{}/warc.paths.gz", self.crawl))?;
        let mut paths = BufReader::new(MultiGzDecoder::new(list))
            .lines()
            .collect::<Result<Vec<_>, _>>()?;
        paths.sort_by_key(hash);

        let paths = paths.into_iter().skip(part - 1).step_by(parts);
        self.work_through(paths, FILES_AT_ONCE, |path| self.read_file(path))
    }

    pub fn read_hosts(&self, hosts: &Path, part: usize, parts: usize) -> Result<()> {
        let index = format!("cc-index/collections/{}/indexes", self.crawl);
        let mut clusters = String::new();
        self.open(&format!("{index}/cluster.idx"))?
            .read_to_string(&mut clusters)?;
        let clusters: Vec<&str> = clusters.lines().collect();

        let hosts = fs::read_to_string(hosts)?;
        let hosts = hosts
            .lines()
            .filter_map(|line| line.split_whitespace().last())
            .map(str::to_owned)
            .skip(part - 1)
            .step_by(parts);
        self.work_through(hosts, HOSTS_AT_ONCE, |host| {
            self.read_host(host, &index, &clusters)
        })
    }

    fn work_through(
        &self,
        tasks: impl Iterator<Item = String> + Send,
        workers: usize,
        work: impl Fn(&str) -> Result<usize> + Sync,
    ) -> Result<()> {
        let queue = Mutex::new(tasks.filter(|task| !self.is_finished(task)));
        let next_task = || queue.lock().expect("no worker panicked").next();

        thread::scope(|scope| {
            for _ in 0..workers {
                scope.spawn(|| {
                    while !self.stop.is_due()
                        && let Some(task) = next_task()
                    {
                        let result = work(&task);
                        match result.and_then(|gtins| self.finish(&task).map(|()| gtins))
                        {
                            Ok(gtins) => println!("{task}: {gtins} new GTINs"),
                            Err(error) => eprintln!("{task}: {error:#}"),
                        }
                    }
                });
            }
        });
        Ok(())
    }

    fn is_finished(&self, task: &str) -> bool {
        self.progress.is_finished(&format!("{} {task}", self.crawl))
    }

    fn finish(&self, task: &str) -> Result<()> {
        if self.stop.is_due() {
            return Ok(());
        }
        self.progress.finish(&format!("{} {task}", self.crawl))
    }

    fn read_file(&self, path: &str) -> Result<usize> {
        let mut reader = BufReader::new(MultiGzDecoder::new(self.open(path)?));
        let mut gtins = 0;

        while !self.stop.is_due()
            && let Some(record) = read_record(&mut reader)?
        {
            gtins += self.read_page(&record)?;
        }
        Ok(gtins)
    }

    fn read_host(&self, host: &str, index: &str, clusters: &[&str]) -> Result<usize> {
        let prefix = index_prefix(host);
        let mut blocks = find_blocks(clusters, &prefix).to_vec();
        blocks.sort_by_key(hash);

        let mut gtins = 0;
        let mut barren_blocks = 0;
        for block in blocks {
            let first_page = block.split('\t').next().unwrap_or_default();
            let task = format!("{host} from {first_page}");
            if self.is_finished(&task) {
                continue;
            }
            let new_gtins = self.read_block(block, index, &prefix)?;
            self.finish(&task)?;
            gtins += new_gtins;
            barren_blocks += usize::from(new_gtins == 0);
            if self.stop.is_due() || barren_blocks == MAX_BARREN_BLOCKS {
                break;
            }
        }
        Ok(gtins)
    }

    fn read_block(&self, block: &str, index: &str, prefix: &str) -> Result<usize> {
        let columns: Vec<&str> = block.split('\t').collect();
        let [_, file, offset, length, ..] = columns[..] else {
            bail!("unknown index format");
        };
        let path = format!("{index}/{file}");
        let lines = self.read_range(&path, offset.parse()?, length.parse()?)?;

        let mut records = Vec::new();
        for line in lines.lines() {
            let line = line?;
            if line.starts_with(prefix) {
                records.extend(page_location(&line));
            }
        }
        records.sort_by_key(hash);

        let mut gtins = 0;
        let mut misses = 0;
        for (path, offset, length) in records {
            if self.stop.is_due() || misses == MAX_MISSES {
                break;
            }
            let mut reader = self.read_range(&path, offset, length)?;
            let record = read_record(&mut reader)?.context("empty record")?;
            let new_gtins = self.read_page(&record)?;
            gtins += new_gtins;
            misses = if new_gtins == 0 { misses + 1 } else { 0 };
        }
        Ok(gtins)
    }

    fn read_page(&self, record: &Record) -> Result<usize> {
        if record.kind != "response" || !has_gtin(&record.content) {
            return Ok(0);
        }
        let Ok(url) = Url::parse(&record.url) else {
            return Ok(0);
        };
        self.output.write(&extract(&Page {
            url: &url,
            html: &text::decode(&record.content),
            source: Source::CommonCrawl,
            month: record.date.get(..7).context("record without date")?,
        }))
    }

    fn open(&self, path: &str) -> Result<Body> {
        self.retry(path, || {
            let request = self.agent.get(format!("{SERVER}/{path}"));
            let body = request.call()?.into_body().into_reader();
            Ok(BufReader::with_capacity(BUFFER_SIZE, body))
        })
    }

    fn read_range(&self, path: &str, offset: u64, length: u64) -> Result<impl BufRead> {
        let last = offset + length - 1;
        let bytes = self.retry(path, || {
            let request = self.agent.get(format!("{SERVER}/{path}"));
            let mut response = request
                .header("range", format!("bytes={offset}-{last}"))
                .config()
                .timeout_global(Some(RANGE_TIMEOUT))
                .build()
                .call()?;
            Ok(response.body_mut().read_to_vec()?)
        })?;
        Ok(BufReader::new(MultiGzDecoder::new(Cursor::new(bytes))))
    }

    fn retry<T>(&self, path: &str, request: impl Fn() -> Result<T>) -> Result<T> {
        let mut pause = FIRST_PAUSE;

        for _ in 0..ATTEMPTS {
            self.pace.wait_for_turn(self.stop);
            match request() {
                Ok(answer) => return Ok(answer),
                Err(error) => eprintln!("{path}: {error}, waiting {pause:?}"),
            }
            self.pace.pause(pause);
            if self.stop.is_due() {
                break;
            }
            pause *= 2;
        }
        bail!("no answer")
    }
}

fn index_prefix(host: &str) -> String {
    let labels: Vec<&str> = host.rsplit('.').collect();
    format!("{})", labels.join(","))
}

fn find_blocks<'a>(clusters: &'a [&'a str], prefix: &str) -> &'a [&'a str] {
    let first = clusters.partition_point(|line| *line < prefix);
    let end = clusters.partition_point(|line| *line < prefix || line.starts_with(prefix));
    &clusters[first.saturating_sub(1)..end]
}

fn page_location(line: &str) -> Option<(String, u64, u64)> {
    let entry: Value = serde_json::from_str(&line[line.find('{')?..]).ok()?;
    let text = |key: &str| entry.get(key)?.as_str();
    let path = text("filename")?;
    let is_page = text("status")? == "200"
        && text("mime-detected")?.contains("html")
        && path.contains("/warc/");
    let location = (
        path.into(),
        text("offset")?.parse().ok()?,
        text("length")?.parse().ok()?,
    );
    is_page.then_some(location)
}

fn read_record(reader: &mut impl BufRead) -> Result<Option<Record>> {
    let mut headers = HashMap::new();
    let mut bytes = Vec::new();

    loop {
        bytes.clear();
        if reader.read_until(b'\n', &mut bytes)? == 0 {
            return Ok(None);
        }
        let line = String::from_utf8_lossy(&bytes);
        if line.trim().is_empty() && !headers.is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(": ") {
            headers.insert(name.to_lowercase(), value.trim().to_string());
        }
    }

    let mut take = |name: &str| headers.remove(name).unwrap_or_default();
    let length = take("content-length").parse()?;
    let mut content = Vec::new();
    reader.take(length).read_to_end(&mut content)?;
    Ok(Some(Record {
        kind: take("warc-type"),
        url: take("warc-target-uri"),
        date: take("warc-date"),
        content,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_records_one_after_another() {
        let warc =
            "WARC/1.0\r\nWARC-Type: response\r\nContent-Length: 3\r\n\r\nabc\r\n\r\n";
        let warc = warc.repeat(2);
        let mut reader = warc.as_bytes();

        for _ in 0..2 {
            let record = read_record(&mut reader).unwrap().unwrap();
            assert_eq!(
                (record.kind.as_str(), record.content),
                ("response", b"abc".into())
            );
        }
        assert!(read_record(&mut reader).unwrap().is_none());
    }

    #[test]
    fn finds_the_index_blocks_of_a_host() {
        let clusters = [
            "com,a)/ 1",
            "com,shop)/b 2",
            "com,shop)/c 3",
            "com,shopping)/ 4",
        ];
        let prefix = index_prefix("shop.com");

        assert_eq!(prefix, "com,shop)");
        assert_eq!(find_blocks(&clusters, &prefix), &clusters[..3]);
    }
}
