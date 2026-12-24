use std::io::{self, Read};
use std::thread;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use ureq::http::Response;
use ureq::{Agent, Body, BodyReader};

const USER_AGENT: &str = "barcode (+https://github.com/tn3w/barcode)";
const ATTEMPTS: u32 = 10;
const FEW_ATTEMPTS: u32 = 3;
const LONGEST_WAIT: u64 = 600;
const LARGEST_FILE: u64 = 1 << 28;

pub fn agent() -> Agent {
    Agent::config_builder()
        .user_agent(USER_AGENT)
        .http_status_as_error(false)
        .timeout_connect(Some(Duration::from_secs(30)))
        .timeout_recv_response(Some(Duration::from_secs(120)))
        .timeout_recv_body(Some(Duration::from_secs(2 * 60 * 60)))
        .build()
        .into()
}

pub fn fetch(agent: &Agent, address: &str) -> Result<Vec<u8>> {
    let mut response = request(agent, address, 0, "", FEW_ATTEMPTS)?;
    let body = response.body_mut().with_config().limit(LARGEST_FILE);
    Ok(body.read_to_vec()?)
}

pub fn find_link(agent: &Agent, page: &str, start: &str, end: &str) -> Result<String> {
    let text = String::from_utf8(fetch(agent, page)?)?;
    let links = text.split('"');
    let link = links
        .filter(|link| link.starts_with(start) && link.ends_with(end))
        .max();
    Ok(link
        .with_context(|| format!("no {start} on {page}"))?
        .to_owned())
}

pub fn read_text(agent: &Agent, address: &str) -> Result<String> {
    for _ in 0..ATTEMPTS {
        let text = request(agent, address, 0, "", ATTEMPTS)?
            .body_mut()
            .read_to_string();

        match text {
            Ok(text) => return Ok(text),
            Err(error) => eprintln!("{address} breaks off: {error}"),
        }
    }
    bail!("{address} breaks off too often")
}

pub struct Download {
    agent: Agent,
    address: String,
    version: String,
    body: BodyReader<'static>,
    position: u64,
    length: u64,
    resumes: u32,
}

impl Download {
    pub fn open(agent: &Agent, address: &str) -> Result<Self> {
        let response = request(agent, address, 0, "", ATTEMPTS)?;
        let length = header(&response, "content-length")
            .and_then(|length| length.parse().ok())
            .context("download without a length")?;

        Ok(Self {
            agent: agent.clone(),
            address: address.to_owned(),
            version: header(&response, "etag").unwrap_or_default().to_owned(),
            body: response.into_body().into_reader(),
            position: 0,
            length,
            resumes: 0,
        })
    }

    fn resume(&mut self) -> Result<()> {
        self.resumes += 1;

        if self.resumes > ATTEMPTS {
            bail!("{} breaks off too often", self.address);
        }
        eprintln!("{} continues at {}", self.address, self.position);

        let response = request(
            &self.agent,
            &self.address,
            self.position,
            &self.version,
            ATTEMPTS,
        )?;
        self.body = response.into_body().into_reader();
        Ok(())
    }
}

impl Read for Download {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        while self.position < self.length {
            let count = self.body.read(buffer).unwrap_or(0);

            if count > 0 {
                self.position += count as u64;
                return Ok(count);
            }
            self.resume().map_err(io::Error::other)?;
        }
        Ok(0)
    }
}

fn request(
    agent: &Agent,
    address: &str,
    position: u64,
    version: &str,
    attempts: u32,
) -> Result<Response<Body>> {
    for attempt in 0..attempts {
        let mut request = agent.get(address);

        if position > 0 {
            request = request
                .header("Range", format!("bytes={position}-"))
                .header("If-Range", version);
        }

        let response = request.call();
        let status = response
            .as_ref()
            .map_or(0, |response| response.status().as_u16());

        match status {
            200 if position == 0 => return Ok(response?),
            206 if position > 0 => return Ok(response?),
            0 | 429 | 500..=599 => {}
            _ => bail!("{address} answers {status} at byte {position}"),
        }

        let requested_wait = response
            .ok()
            .and_then(|response| header(&response, "retry-after")?.parse().ok());
        let seconds = requested_wait
            .unwrap_or(5 << attempt)
            .clamp(1, LONGEST_WAIT);
        eprintln!("{address} answers {status}, next try in {seconds} s");
        thread::sleep(Duration::from_secs(seconds));
    }
    bail!("{address} does not answer")
}

fn header<'a>(response: &'a Response<Body>, name: &str) -> Option<&'a str> {
    response.headers().get(name)?.to_str().ok()
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;

    use super::*;

    const BUSY: &str = "HTTP/1.1 429 Busy\r\nRetry-After: 1\r\nContent-Length: 0\r\n\r\n";
    const BROKEN_OFF: &str =
        "HTTP/1.1 200 OK\r\nETag: \"1\"\r\nContent-Length: 10\r\n\r\n01234";
    const REST: &str = "HTTP/1.1 206 Partial Content\r\nContent-Length: 5\r\n\r\n56789";

    fn serve(answers: &'static [&str]) -> (String, thread::JoinHandle<Vec<String>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());

        let server = thread::spawn(move || {
            let answer = |answer: &&str| {
                let (mut stream, _) = listener.accept().unwrap();
                let lines = BufReader::new(stream.try_clone().unwrap()).lines();
                let request = lines
                    .map_while(Result::ok)
                    .take_while(|line| !line.is_empty())
                    .collect::<Vec<_>>();
                stream.write_all(answer.as_bytes()).unwrap();
                request.join("\n").to_lowercase()
            };
            answers.iter().map(answer).collect()
        });
        (address, server)
    }

    #[test]
    fn waits_and_resumes() {
        let (address, server) = serve(&[BUSY, BROKEN_OFF, REST]);
        let mut text = String::new();
        let mut download = Download::open(&agent(), &address).unwrap();
        download.read_to_string(&mut text).unwrap();

        assert_eq!(text, "0123456789");
        assert!(server.join().unwrap()[2].contains("range: bytes=5-"));
    }

    #[test]
    fn reads_text_again_after_an_error() {
        const TEXT: &str = "HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\ntext";
        let (address, _server) = serve(&[BROKEN_OFF, TEXT]);
        assert_eq!(read_text(&agent(), &address).unwrap(), "text");
    }

    #[test]
    fn fails_when_a_server_cannot_resume() {
        let (address, _server) = serve(&[BROKEN_OFF, BROKEN_OFF]);
        let mut download = Download::open(&agent(), &address).unwrap();
        assert!(download.read_to_end(&mut Vec::new()).is_err());
    }
}
