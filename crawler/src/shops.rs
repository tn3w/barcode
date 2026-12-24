use std::collections::{HashMap, VecDeque};
use std::io::{BufRead, BufReader, Read};
use std::net::{IpAddr, ToSocketAddrs};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::Duration;

use anyhow::{Context, Result, bail, ensure};
use flate2::bufread::GzDecoder;
use jiff::civil::Date;
use memchr::memmem;
use products::Source;
use texting_robots::Robot;
use ureq::http::Response;
use ureq::{Agent, Body};
use url::Url;

use crate::extract::{Page, extract};
use crate::output::{Output, hash};
use crate::pace::Pace;
use crate::stop::Stop;
use crate::visits::Visits;
use crate::{USER_AGENT, text};

const SHOPS: &str = include_str!("../shops.txt");
const FIRST_DAY: Date = Date::constant(2026, 1, 1);
const TIMEOUT: Duration = Duration::from_secs(30);
const SHORTEST_INTERVAL: Duration = Duration::from_secs(1);
const FIRST_PAUSE: Duration = Duration::from_secs(60);
const LONGEST_PAUSE: Duration = Duration::from_secs(900);
const ATTEMPTS: u32 = 3;
const MAX_REDIRECTS: usize = 3;
const MAX_ROBOTS_SIZE: u64 = 500_000;
const MAX_PAGE_SIZE: u64 = 5_000_000;
const MAX_SITEMAP_SIZE: u64 = 100_000_000;
const MAX_SITEMAP_PAGES: usize = 50_000;
const MAX_SITEMAPS: usize = 1000;
const MAX_MISSES: usize = 30;
const MAX_BARREN_SITEMAPS: usize = 5;
const PRODUCT_WORDS: [&str; 6] = [
    "product", "produkt", "produit", "producto", "prodotti", "artikel",
];

struct Shop<'a> {
    agent: Agent,
    host: &'a str,
    robots: Robot,
    pace: Pace,
    server: Arc<Pace>,
    visits: &'a Mutex<Visits>,
    output: &'a Output,
    stop: &'a Stop,
}

struct Entry {
    url: String,
    modified: Option<u64>,
}

struct Sitemap {
    is_index: bool,
    entries: Vec<Entry>,
}

pub fn today() -> u64 {
    day_number(jiff::ZonedDateTime::now().date()).unwrap_or_default()
}

pub fn crawl(visits: Visits, output: &Output, stop: &Stop) {
    let visits = Mutex::new(visits);
    let mut servers = HashMap::new();

    thread::scope(|scope| {
        for host in SHOPS.lines() {
            let visits = &visits;
            let server = servers
                .entry(address(host))
                .or_insert_with(|| Arc::new(Pace::new(SHORTEST_INTERVAL)))
                .clone();
            scope.spawn(move || {
                let result = Shop::open(host, server, visits, output, stop)
                    .and_then(|shop| shop.crawl());
                match result {
                    Ok(facts) => println!("{host}: {facts} facts"),
                    Err(error) => eprintln!("{host}: {error:#}"),
                }
            });
        }
    });
}

impl<'a> Shop<'a> {
    fn open(
        host: &'a str,
        server: Arc<Pace>,
        visits: &'a Mutex<Visits>,
        output: &'a Output,
        stop: &'a Stop,
    ) -> Result<Self> {
        let agent: Agent = Agent::config_builder()
            .user_agent(USER_AGENT)
            .timeout_global(Some(TIMEOUT))
            .http_status_as_error(false)
            .max_redirects(0)
            .build()
            .into();
        server.wait_for_turn(stop);
        ensure!(!stop.is_due(), "stopped");
        let robots = read_robots(&agent, host, &server)?;
        let delay = Duration::try_from_secs_f32(robots.delay.unwrap_or_default())
            .unwrap_or(LONGEST_PAUSE);
        let pace = Pace::new(delay.max(SHORTEST_INTERVAL));
        pace.wait_for_turn(stop);

        Ok(Self {
            agent,
            host,
            robots,
            pace,
            server,
            visits,
            output,
            stop,
        })
    }

    fn crawl(&self) -> Result<usize> {
        let mut sitemaps = VecDeque::from(self.robots.sitemaps.clone());
        if sitemaps.is_empty() {
            sitemaps.push_back(format!("https://{}/sitemap.xml", self.host));
        }
        let mut facts = 0;
        let mut barren_sitemaps = 0;

        for _ in 0..MAX_SITEMAPS {
            if self.stop.is_due() || barren_sitemaps == MAX_BARREN_SITEMAPS {
                break;
            }
            let Some(address) = sitemaps.pop_front() else {
                break;
            };
            let Some(mut response) = self.get(&address)? else {
                continue;
            };
            let sitemap = read_sitemap(response.body_mut().as_reader())?;
            if sitemap.is_index {
                sitemaps.extend(products_first(sitemap.entries));
                continue;
            }
            let (new_facts, is_barren) = self.read_pages(sitemap.entries)?;
            facts += new_facts;
            barren_sitemaps += usize::from(is_barren);
        }
        Ok(facts)
    }

    fn read_pages(&self, mut entries: Vec<Entry>) -> Result<(usize, bool)> {
        entries.sort_by_key(|entry| hash(&entry.url));
        let mut facts = 0;
        let mut misses = 0;

        for entry in entries {
            if self.stop.is_due() || misses == MAX_MISSES {
                break;
            }
            if !self.visits().is_due(&entry.url, entry.modified) {
                continue;
            }
            let new_facts = self.read_page(&entry.url)?;
            self.visits().add(&entry.url)?;
            facts += new_facts;
            misses = if new_facts == 0 { misses + 1 } else { 0 };
        }
        Ok((facts, facts == 0 && misses == MAX_MISSES))
    }

    fn read_page(&self, address: &str) -> Result<usize> {
        let Some(response) = self.get(address)? else {
            return Ok(0);
        };
        let mut content = Vec::new();
        let body = response.into_body().into_reader();
        let is_complete = body.take(MAX_PAGE_SIZE).read_to_end(&mut content).is_ok();
        if !is_complete || memmem::find(&content, b"schema.org").is_none() {
            return Ok(0);
        }

        self.output.write(&extract(&Page {
            url: &Url::parse(address)?,
            html: &text::decode(&content),
            source: Source::Crawler,
            month: &jiff::ZonedDateTime::now().strftime("%Y-%m").to_string(),
        }))
    }

    fn get(&self, address: &str) -> Result<Option<Response<Body>>> {
        let mut address = address.to_string();

        for _ in 0..=MAX_REDIRECTS {
            let Some(url) = self.allowed_url(&address) else {
                return Ok(None);
            };
            let response = self.request(&url)?;
            if response.status().is_success() {
                return Ok(Some(response));
            }
            let location = response.headers().get("location");
            let target = location.and_then(|value| url.join(value.to_str().ok()?).ok());
            match target {
                Some(target) if response.status().is_redirection() => {
                    address = target.into();
                }
                _ => return Ok(None),
            }
        }
        Ok(None)
    }

    fn allowed_url(&self, address: &str) -> Option<Url> {
        let url = Url::parse(address).ok()?;
        let is_ours = url.scheme() == "https" && url.host_str() == Some(self.host);
        (is_ours && self.robots.allowed(url.as_str())).then_some(url)
    }

    fn request(&self, url: &Url) -> Result<Response<Body>> {
        let mut pause = FIRST_PAUSE;

        for _ in 0..ATTEMPTS {
            self.pace.wait_for_turn(self.stop);
            self.server.wait_for_turn(self.stop);
            ensure!(!self.stop.is_due(), "stopped");

            if let Ok(response) = self.agent.get(url.as_str()).call() {
                match response.status().as_u16() {
                    401 | 403 | 451 => bail!("refused with {}", response.status()),
                    429 | 503 => pause = pause.max(retry_after(&response)),
                    _ => return Ok(response),
                }
            }
            ensure!(pause <= LONGEST_PAUSE, "asked to wait for {pause:?}");
            self.server.pause(pause);
            pause *= 2;
        }
        bail!("no answer after {ATTEMPTS} attempts")
    }

    fn visits(&self) -> MutexGuard<'a, Visits> {
        self.visits.lock().expect("no shop panicked")
    }
}

fn address(host: &str) -> Option<IpAddr> {
    let addresses = (host, 443).to_socket_addrs().ok()?;
    addresses.map(|address| address.ip()).min()
}

fn read_robots(agent: &Agent, host: &str, server: &Pace) -> Result<Robot> {
    let mut response = agent
        .get(format!("https://{host}/robots.txt"))
        .config()
        .max_redirects(5)
        .build()
        .call()?;
    let status = response.status().as_u16();
    if status == 429 {
        server.pause(FIRST_PAUSE);
    }
    ensure!(
        !matches!(status, 401 | 403 | 429 | 500..),
        "robots.txt refused with {status}"
    );

    let mut rules = Vec::new();
    if status == 200 {
        let body = response.body_mut().as_reader();
        body.take(MAX_ROBOTS_SIZE).read_to_end(&mut rules)?;
    }
    parse_robots(&rules)
}

fn parse_robots(rules: &[u8]) -> Result<Robot> {
    let name = USER_AGENT.split(' ').next().unwrap_or_default();
    Robot::new(name, rules)
        .ok()
        .context("unreadable robots.txt")
}

fn retry_after(response: &Response<Body>) -> Duration {
    let seconds = response
        .headers()
        .get("retry-after")
        .and_then(|value| value.to_str().ok()?.parse().ok());
    Duration::from_secs(seconds.unwrap_or_default())
}

fn read_sitemap(body: impl Read) -> Result<Sitemap> {
    let mut body = BufReader::new(body);
    let is_compressed = body.fill_buf()?.starts_with(&[0x1f, 0x8b]);
    if is_compressed {
        parse_sitemap(BufReader::new(GzDecoder::new(body)))
    } else {
        parse_sitemap(body)
    }
}

fn parse_sitemap(xml: impl BufRead) -> Result<Sitemap> {
    let mut is_index = false;
    let mut is_address = false;
    let mut entries: Vec<Entry> = Vec::new();

    for tag in xml.take(MAX_SITEMAP_SIZE).split(b'<') {
        let tag = String::from_utf8_lossy(&tag?).into_owned();
        is_index |= tag.starts_with("sitemapindex");

        let cdata = tag.strip_prefix("![CDATA[").filter(|_| is_address);
        let address = cdata
            .map(|text| text.trim_end_matches("]]>"))
            .or_else(|| tag.strip_prefix("loc>"))
            .map(str::trim);
        is_address = address == Some("");

        if let Some(address) = address.filter(|address| !address.is_empty()) {
            if entries.len() == MAX_SITEMAP_PAGES {
                break;
            }
            let url = address.replace("&amp;", "&");
            entries.push(Entry {
                url,
                modified: None,
            });
        }
        if let Some(date) = tag.strip_prefix("lastmod>")
            && let Some(entry) = entries.last_mut()
        {
            entry.modified = parse_day(date);
        }
    }
    Ok(Sitemap { is_index, entries })
}

fn parse_day(date: &str) -> Option<u64> {
    day_number(date.trim().get(..10)?.parse().ok()?)
}

fn day_number(date: Date) -> Option<u64> {
    let days = date.since(FIRST_DAY).ok()?.get_days();
    u64::try_from(days).ok()
}

fn products_first(entries: Vec<Entry>) -> impl Iterator<Item = String> {
    let mut addresses: Vec<String> = entries.into_iter().map(|entry| entry.url).collect();
    addresses.sort_by_cached_key(|address| {
        let address = address.to_lowercase();
        !PRODUCT_WORDS.iter().any(|word| address.contains(word))
    });
    addresses.into_iter()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follows_the_rules_for_us() {
        let rules = b"User-agent: *\nDisallow: /\n\nUser-agent: barcode\n\
            Crawl-delay: 5\nDisallow: /*?sort=\nAllow: /\n\nSitemap: https://a.de/s.xml";
        let robots = parse_robots(rules).unwrap();

        assert!(robots.allowed("https://a.de/product"));
        assert!(!robots.allowed("https://a.de/product?sort=price"));
        assert_eq!(robots.delay, Some(5.0));
        assert_eq!(robots.sitemaps, ["https://a.de/s.xml"]);
        assert!(parse_robots(b"").unwrap().allowed("https://a.de/product"));
    }

    #[test]
    fn reads_sitemaps() {
        let xml = "<?xml version=\"1.0\"?><urlset><url>\n\
            <loc> https://a.de/?a=1&amp;b=2 </loc>\
            <image:image><image:loc>https://a.de/1.jpg</image:loc></image:image>\
            <lastmod>2026-01-11T10:00:00Z</lastmod></url>\
            <url><loc><![CDATA[https://a.de/2]]></loc></url></urlset>";
        let sitemap = read_sitemap(xml.as_bytes()).unwrap();

        assert!(!sitemap.is_index);
        let entries = sitemap.entries.iter();
        let entries: Vec<_> = entries.map(|e| (e.url.as_str(), e.modified)).collect();
        assert_eq!(
            entries,
            [
                ("https://a.de/?a=1&b=2", Some(10)),
                ("https://a.de/2", None)
            ]
        );
    }

    #[test]
    fn reads_compressed_indexes_products_first() {
        let xml = "<sitemapindex><sitemap><loc>https://a.de/blog.xml</loc></sitemap>\
            <sitemap><loc>https://a.de/products.xml</loc></sitemap></sitemapindex>";
        let compressed =
            flate2::read::GzEncoder::new(xml.as_bytes(), flate2::Compression::fast());
        let sitemap = read_sitemap(compressed).unwrap();

        assert!(sitemap.is_index);
        let addresses: Vec<_> = products_first(sitemap.entries).collect();
        assert_eq!(
            addresses,
            ["https://a.de/products.xml", "https://a.de/blog.xml"]
        );
    }
}
