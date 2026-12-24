mod common_crawl;
mod extract;
mod output;
mod pace;
mod shops;
mod stop;
mod text;
mod visits;

use std::path::PathBuf;

use anyhow::Result;
use clap::{Parser, Subcommand};

use crate::common_crawl::CommonCrawl;
use crate::output::Output;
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
        #[arg(long)]
        hosts_of: Option<PathBuf>,
    },
    Shops {
        state: PathBuf,
        output: PathBuf,
    },
}

fn main() -> Result<()> {
    let arguments = Arguments::parse();
    let stop = Stop::after(arguments.minutes)?;

    match arguments.command {
        Command::CommonCrawl {
            crawl,
            part: (part, parts),
            output,
            hosts_of,
        } => {
            let kind = hosts_of.as_ref().map_or("files", |_| "hosts");
            let output = Output::create(&output, &format!("{crawl}-{kind}-{part}"))?;
            let common_crawl = CommonCrawl::new(&crawl, &output, &stop);
            let result = match hosts_of {
                Some(facts) => common_crawl.read_hosts(&facts, part, parts),
                None => common_crawl.read_files(part, parts),
            };
            output.finish()?;
            result
        }
        Command::Shops { state, output } => {
            let started = jiff::Timestamp::now().as_second();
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
