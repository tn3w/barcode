mod common_crawl;
mod embedded;
mod extract;
mod output;
mod pace;
mod progress;
mod shops;
mod stop;
mod text;
mod visits;

use std::path::PathBuf;

use anyhow::Result;
use clap::{Parser, Subcommand};

use crate::common_crawl::CommonCrawl;
use crate::output::Output;
use crate::progress::Progress;
use crate::stop::Stop;
use crate::visits::Visits;

const USER_AGENT: &str = "barcode (+https://github.com/tn3w/barcode)";

#[derive(Parser)]
struct Arguments {
    #[command(subcommand)]
    command: Command,

    #[arg(long, global = true, default_value_t = 330)]
    minutes: u64,
}

#[derive(Subcommand)]
enum Command {
    CommonCrawl {
        crawl: String,
        #[arg(value_parser = parse_part)]
        part: (usize, usize),
        output: PathBuf,
        progress: PathBuf,
        #[arg(long)]
        hosts: Option<PathBuf>,
    },
    Shops {
        state: PathBuf,
        output: PathBuf,
    },
}

fn main() -> Result<()> {
    let arguments = Arguments::parse();
    let stop = Stop::after(arguments.minutes)?;
    let started = jiff::Timestamp::now().as_second();

    match arguments.command {
        Command::CommonCrawl {
            crawl,
            part: (part, parts),
            output,
            progress,
            hosts,
        } => {
            let kind = hosts.as_ref().map_or("files", |_| "hosts");
            let name = format!("{crawl}-{kind}-{part}-{started}");
            let output = Output::create(&output, &name)?;
            let progress = Progress::open(&progress, &name)?;
            let common_crawl = CommonCrawl::new(&crawl, &output, &progress, &stop);
            let result = match hosts {
                Some(hosts) => common_crawl.read_hosts(&hosts, part, parts),
                None => common_crawl.read_files(part, parts),
            };
            output.finish()?;
            result
        }
        Command::Shops { state, output } => {
            let output = Output::create(&output, &format!("shops-{started}"))?;
            shops::crawl(Visits::open(&state, shops::today())?, &output, &stop);
            output.finish()
        }
    }
}

fn parse_part(text: &str) -> Result<(usize, usize), String> {
    text.split_once('/')
        .and_then(|(part, parts)| Some((part.parse().ok()?, parts.parse().ok()?)))
        .filter(|(part, parts)| (1..=*parts).contains(part))
        .ok_or_else(|| "expected <part>/<parts>, such as 1/20".into())
}
