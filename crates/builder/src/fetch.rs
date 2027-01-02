// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, BufWriter, Read, Write};
use std::net::ToSocketAddrs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, SystemTime};
use ureq::config::{ConfigBuilder, IpFamily};
use ureq::tls::{Certificate, TlsConfig};
use ureq::typestate::AgentScope;

use jiff::fmt::rfc2822;
use jiff::tz::TimeZone;
use jiff::{Timestamp, ToSpan};
use regex::Regex;
use serde::Deserialize;
use serde::de::IgnoredAny;

use crate::text::Text;
use crate::{Environment, load_json};

#[derive(Deserialize, Clone, Default)]
#[serde(default)]
pub struct Source {
    pub name: String,
    pub url: Option<String>,
    pub urls: Vec<String>,
    pub listing: Option<String>,
    pub member: Option<String>,
    pub keep: Option<String>,
    pub packed: bool,
    pub json: bool,
    pub parts: Vec<String>,
    pub max_age_hours: Option<u64>,
    pub core: bool,
    pub lane: Option<String>,
    pub delay_seconds: u64,
    pub hosts: Option<String>,
    pub reject: Option<String>,
    pub issuer: Option<String>,
}

#[derive(Deserialize)]
struct GeofeedSettings {
    concurrency: usize,
    timeout_seconds: u64,
    max_bytes: u64,
    retries: u32,
    max_age_hours: u64,
    sources: Vec<String>,
}

#[derive(Deserialize)]
struct Settings {
    user_agent: String,
    concurrency: usize,
    retries: u32,
    timeout_seconds: u64,
    feed_max_age_hours: u64,
    max_bytes: Option<u64>,
    host_headers: HostHeaders,
    geofeeds: GeofeedSettings,
    sources: Vec<Source>,
}

#[derive(Deserialize)]
struct FeedSource {
    name: String,
    url: Option<String>,
    // further addresses, tried if the first one fails
    #[serde(default)]
    urls: Vec<String>,
    listing: Option<String>,
    hosts: Option<String>,
    reject: Option<String>,
    #[serde(default)]
    geofeed: bool,
}

const DEFAULT_MAX_BYTES: u64 = 4 << 30;
const UNPACK_FACTOR: u64 = 4;
const PUBLISHED: &str = "published";
const PART: &str = "{part}";
const PARTIAL_CONTENT: u16 = 206;
const OLDEST_BELIEVED_YEAR: i16 = 2000;
const OLDER: &str = "inputs/older";
const OLDEST_USED: Duration = Duration::from_secs(7 * 86400);
const FAILED: &str = "inputs/failed.txt";

type HostHeaders = HashMap<String, HashMap<String, String>>;

struct Client {
    agent: ureq::Agent,
    plain_agent: ureq::Agent,
    host_headers: HostHeaders,
    retries: u32,
    max_bytes: u64,
    environment: Environment,
}

pub fn run(environment: &Environment) -> io::Result<()> {
    let settings: Settings = load_json("sources.json");
    let feeds: Vec<FeedSource> = load_json("feeds.json");
    let mut sources = settings.sources.clone();
    let fetched = feeds.into_iter().filter(|feed| feed.url.is_some());
    sources.extend(fetched.map(|feed| Source {
        name: format!("feeds/{}", feed.name),
        url: feed.url,
        urls: feed.urls,
        listing: feed.listing,
        hosts: feed.hosts,
        // a bot check answers with a page and status 200
        reject:
            feed.reject.or(feed.geofeed.then(|| r"(?i)^\s*<(!doctype|html)".to_string())),
        max_age_hours: Some(settings.feed_max_age_hours),
        ..Source::default()
    }));
    fs::create_dir_all("inputs/feeds")?;
    let client = Client::new(&settings, environment);
    let lanes = group_lanes(sources);
    let failed_core = AtomicUsize::new(0);
    let missing = Mutex::new(BTreeSet::new());
    parallel(&lanes, settings.concurrency, |lane| {
        for (index, source) in lane.iter().enumerate() {
            let path = input_path(&source.name);
            if index > 0 && !fresh(&path, source.max_age_hours) {
                std::thread::sleep(Duration::from_secs(source.delay_seconds));
            }
            let is_fetched =
                fetch_source(&client, source) || restore(&older_copy(&path), &path);
            let is_there = is_fetched || path.exists();
            if !is_there {
                missing.lock().expect("lock").insert(source.name.clone());
            }
            if source.core && !is_there {
                failed_core.fetch_add(1, Ordering::Relaxed);
            }
        }
    });
    fetch_geofeeds(&settings, environment)?;
    let missing: Vec<String> = missing.into_inner().expect("lock").into_iter().collect();
    fs::write(FAILED, missing.join("\n"))?;
    if failed_core.load(Ordering::Relaxed) > 0 {
        return Err(io::Error::other("core source missing"));
    }
    Ok(())
}

pub fn fetch_one(source: &Source, environment: &Environment) -> bool {
    let settings: Settings = load_json("sources.json");
    let mut client = Client::new(&settings, environment);
    if let Some(issuer) = &source.issuer {
        client.agent = agent_trusting(issuer, &settings);
    }
    fetch_source(&client, source)
}

pub fn input_path(name: &str) -> PathBuf {
    Path::new("inputs").join(name)
}

pub fn project_agent() -> ureq::Agent {
    let settings: Settings = load_json("sources.json");
    agent(&settings.user_agent, settings.timeout_seconds, true)
}

fn agent(user_agent: &str, timeout_seconds: u64, https_only: bool) -> ureq::Agent {
    configuration(user_agent, timeout_seconds, https_only).build().into()
}

fn configuration(
    user_agent: &str,
    timeout_seconds: u64,
    https_only: bool,
) -> ConfigBuilder<AgentScope> {
    ureq::Agent::config_builder()
        .https_only(https_only)
        // the build runners have no IPv6
        .ip_family(IpFamily::Ipv4Only)
        .user_agent(user_agent)
        .timeout_global(Some(Duration::from_secs(timeout_seconds)))
}

// for servers that leave out the certificate between theirs and the root
fn agent_trusting(issuer: &str, settings: &Settings) -> ureq::Agent {
    let issuer = Certificate::from_pem(issuer.as_bytes()).expect("issuer");
    let trust = TlsConfig::builder().root_certs([issuer].into()).build();
    configuration(&settings.user_agent, settings.timeout_seconds, true)
        .tls_config(trust)
        .build()
        .into()
}

fn group_lanes(sources: Vec<Source>) -> Vec<Vec<Source>> {
    let mut lanes: Vec<Vec<Source>> = Vec::new();
    let mut named: HashMap<String, usize> = HashMap::new();
    for source in sources {
        let Some(lane) = source.lane.clone() else {
            lanes.push(vec![source]);
            continue;
        };
        let index = *named.entry(lane).or_insert_with(|| {
            lanes.push(Vec::new());
            lanes.len() - 1
        });
        lanes[index].push(source);
    }
    lanes
}

pub fn parallel<T: Sync>(items: &[T], threads: usize, work: impl Fn(&T) + Sync) {
    let next = AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for _ in 0..threads.min(items.len()) {
            scope.spawn(|| {
                while let Some(item) = items.get(next.fetch_add(1, Ordering::Relaxed)) {
                    work(item);
                }
            });
        }
    });
}

fn fresh(path: &Path, max_age_hours: Option<u64>) -> bool {
    let Ok(modified) = fs::metadata(path).and_then(|metadata| metadata.modified()) else {
        return false;
    };
    let age = SystemTime::now().duration_since(modified).unwrap_or_default();
    age < Duration::from_secs(max_age_hours.unwrap_or(24) * 3600)
}

fn fetch_source(client: &Client, source: &Source) -> bool {
    let target = input_path(&source.name);
    if fresh(&target, source.max_age_hours) {
        log_size(&source.name, &target, "cached");
        return true;
    }
    let candidates: Vec<String> =
        source.url.iter().chain(&source.urls).cloned().collect();
    let mut last_error = String::from("no url");
    for template in candidates {
        let url = match expand(&template, &client.environment, 0) {
            Ok(url) => url,
            Err(missing) => {
                eprintln!("{:<40} skipped: {missing} not set", source.name);
                return false;
            }
        };
        match download_source(client, source, &url, &target) {
            Ok(()) => {
                log_size(&source.name, &target, "fetched");
                return true;
            }
            Err(error) => last_error = client.redact(&error.to_string()),
        }
    }
    eprintln!("{:<40} FAILED: {last_error}", source.name);
    false
}

/// Takes the copy an earlier build fetched, with its date, so that a source that fails
/// for a while does not vanish from the release.
fn restore(copy: &Path, target: &Path) -> bool {
    let age = fs::metadata(copy)
        .and_then(|metadata| metadata.modified())
        .map(|modified| modified.elapsed().unwrap_or_default());
    if !age.is_ok_and(|age| age <= OLDEST_USED) || fs::rename(copy, target).is_err() {
        return false;
    }
    for extension in [PUBLISHED, "resolved"] {
        let _ =
            fs::rename(copy.with_extension(extension), target.with_extension(extension));
    }
    eprintln!("{:<40} older copy used", target.display());
    true
}

/// Adds to what the job reports as missing.
pub fn report_missing(names: BTreeSet<String>) -> io::Result<()> {
    if names.is_empty() {
        return Ok(());
    }
    let mut lines: BTreeSet<String> = fs::read_to_string(FAILED)
        .unwrap_or_default()
        .lines()
        .map(String::from)
        .collect();
    lines.extend(names);
    fs::write(FAILED, lines.into_iter().collect::<Vec<_>>().join("\n"))
}

fn older_copy(target: &Path) -> PathBuf {
    Path::new(OLDER).join(target.strip_prefix("inputs").unwrap_or(target))
}

fn log_size(name: &str, path: &Path, status: &str) {
    let bytes = fs::metadata(path).map(|metadata| metadata.len()).unwrap_or(0);
    eprintln!("{name:<40} {bytes:>13} bytes  {status}");
}

fn download_source(
    client: &Client,
    source: &Source,
    url: &str,
    target: &Path,
) -> io::Result<()> {
    let download = target.with_extension("download");
    let mut file = BufWriter::new(File::create(&download)?);
    let mut published = None;
    let whole = [String::new()];
    let parts = if source.parts.is_empty() { &whole[..] } else { &source.parts };
    for part in parts {
        let url = url.replace(PART, part);
        let url = match &source.listing {
            Some(pattern) => resolve_listing(client, &url, &pattern.replace(PART, part))?,
            None => url,
        };
        published = client.get(&url, &mut file)?;
    }
    file.flush()?;
    drop(file);
    if fs::metadata(&download)?.len() == 0 {
        return Err(io::Error::other("empty answer"));
    }
    reject_body(&download, source.reject.as_deref())?;
    if source.json {
        serde_json::from_slice::<IgnoredAny>(&fs::read(&download)?)?;
    }
    unpack(&download, target, source, client.max_bytes.saturating_mul(UNPACK_FACTOR))?;
    if let Some(pattern) = &source.hosts {
        resolve_hosts(target, pattern)?;
    }
    fs::write(target.with_extension(PUBLISHED), published.unwrap_or_default())
}

pub fn dates(name: &str) -> [Option<String>; 2] {
    let path = input_path(name);
    let fetched = fs::metadata(&path).and_then(|file| file.modified()).ok();
    let fetched = fetched.and_then(|time| Timestamp::try_from(time).ok()).map(day);
    let published = fs::read_to_string(path.with_extension(PUBLISHED)).ok();
    let published = published.and_then(|date| rfc2822::parse(&date).ok());
    let published = published.filter(|date| date.year() >= OLDEST_BELIEVED_YEAR);
    [fetched, published.map(|date| day(date.timestamp()))]
}

fn day(time: Timestamp) -> String {
    time.strftime("%Y-%m-%d").to_string()
}

fn reject_body(path: &Path, pattern: Option<&str>) -> io::Result<()> {
    let Some(pattern) = pattern else {
        return Ok(());
    };
    let mut head = [0u8; 256];
    let length = File::open(path)?.read(&mut head)?;
    let pattern = regex::bytes::Regex::new(pattern).map_err(io::Error::other)?;
    if pattern.is_match(&head[..length]) {
        fs::remove_file(path)?;
        return Err(io::Error::other(
            String::from_utf8_lossy(&head[..length]).into_owned(),
        ));
    }
    Ok(())
}

fn resolve_listing(client: &Client, url: &str, pattern: &str) -> io::Result<String> {
    let mut page = Vec::new();
    client.get(url, &mut page)?;
    let pattern = Regex::new(pattern).map_err(io::Error::other)?;
    let page = String::from_utf8_lossy(&page);
    let newest = pattern.find_iter(&page).map(|found| found.as_str()).max();
    let newest = newest.ok_or_else(|| io::Error::other("listing has no match"))?;
    if newest.starts_with("https://") {
        return Ok(newest.to_string());
    }
    let (folder, _) = url.rsplit_once('/').unwrap_or((url, ""));
    Ok(format!("{folder}/{newest}"))
}

pub fn expand(
    template: &str,
    environment: &Environment,
    months_back: u32,
) -> Result<String, String> {
    let today = TimeZone::UTC.to_datetime(Timestamp::now()).date();
    let now = today - i64::from(months_back).months();
    let previous = now - 1.month();
    let dates = [
        ("month", now.strftime("%Y-%m").to_string()),
        ("previous_month", previous.strftime("%Y-%m").to_string()),
        ("year", now.year().to_string()),
        ("mm", format!("{:02}", now.month())),
        ("previous_year", previous.year().to_string()),
        ("previous_mm", format!("{:02}", previous.month())),
    ];
    let placeholder = Regex::new(r"\{([A-Za-z0-9_]+)\}").expect("valid regex");
    let mut missing = None;
    let expanded = placeholder.replace_all(template, |captures: &regex::Captures| {
        let key = &captures[1];
        let date = dates.iter().find(|(name, _)| *name == key).map(|(_, value)| value);
        if let Some(value) = date.or_else(|| environment.get(key)) {
            return value.clone();
        }
        if captures[0] != *PART {
            missing = Some(key.to_string());
        }
        captures[0].to_string()
    });
    match missing {
        Some(key) => Err(key),
        None => Ok(expanded.into_owned()),
    }
}

impl Client {
    fn new(settings: &Settings, environment: &Environment) -> Client {
        Client {
            agent: agent(&settings.user_agent, settings.timeout_seconds, true),
            plain_agent: agent(&settings.user_agent, settings.timeout_seconds, false),
            host_headers: settings.host_headers.clone(),
            retries: settings.retries,
            max_bytes: settings.max_bytes.unwrap_or(DEFAULT_MAX_BYTES),
            environment: environment.clone(),
        }
    }

    fn get(&self, url: &str, output: &mut impl Write) -> io::Result<Option<String>> {
        let mut attempt = 0;
        let mut buffer = Vec::new();
        loop {
            match self.try_get(url, &mut buffer) {
                Ok(published) => {
                    output.write_all(&buffer)?;
                    return Ok(published);
                }
                Err(error) if attempt + 1 >= self.retries => return Err(error),
                Err(_) => std::thread::sleep(Duration::from_secs(1 << attempt)),
            }
            attempt += 1;
        }
    }

    fn try_get(&self, url: &str, output: &mut Vec<u8>) -> io::Result<Option<String>> {
        let is_plain = url.starts_with("http://");
        let agent = if is_plain { &self.plain_agent } else { &self.agent };
        let mut request = agent.get(url);
        if !output.is_empty() {
            // the output is unpacked, so an offset only fits the unpacked file
            request = request
                .header("Accept-Encoding", "identity")
                .header("Range", format!("bytes={}-", output.len()));
        }
        let host = url.split("://").nth(1).and_then(|rest| rest.split('/').next());
        let headers =
            host.and_then(|host| self.host_headers.get(host)).into_iter().flatten();
        for (name, value) in headers {
            if let Ok(value) = expand(value, &self.environment, 0) {
                request = request.header(name, value);
            }
        }
        let mut response = request.call().map_err(|error| {
            output.clear();
            io::Error::other(error)
        })?;
        if response.status() != PARTIAL_CONTENT {
            output.clear();
        }
        let left = self.max_bytes.saturating_sub(output.len() as u64);
        copy_capped(response.body_mut().as_reader(), output, left)?;
        let published = response.headers().get("last-modified");
        Ok(published.and_then(|date| Some(date.to_str().ok()?.to_string())))
    }

    fn redact(&self, text: &str) -> String {
        let secrets = self.environment.values().filter(|value| value.len() >= 6);
        secrets.fold(text.to_string(), |text, secret| text.replace(secret, "***"))
    }
}

enum Packing {
    Gzip,
    Bzip2,
    Xz,
    Zip,
    Tar,
}

fn sniff(path: &Path) -> io::Result<Option<Packing>> {
    let mut head = [0u8; 512];
    let length = File::open(path)?.read(&mut head)?;
    let head = &head[..length];
    let packing = match head {
        [0x1f, 0x8b, ..] => Some(Packing::Gzip),
        [b'B', b'Z', b'h', ..] => Some(Packing::Bzip2),
        [0xfd, b'7', b'z', b'X', b'Z', 0, ..] => Some(Packing::Xz),
        [b'P', b'K', 3, 4, ..] => Some(Packing::Zip),
        _ if head.len() > 262 && &head[257..262] == b"ustar" => Some(Packing::Tar),
        _ => None,
    };
    Ok(packing)
}

fn copy_capped(
    reader: impl Read,
    output: &mut impl Write,
    limit: u64,
) -> io::Result<u64> {
    let copied = io::copy(&mut reader.take(limit.saturating_add(1)), output)?;
    if copied > limit {
        return Err(io::Error::other(format!("data exceeds {limit} bytes")));
    }
    Ok(copied)
}

fn unpack(download: &Path, target: &Path, source: &Source, limit: u64) -> io::Result<()> {
    if source.packed {
        return fs::rename(download, target);
    }
    let mut current = download.to_path_buf();
    let mut step = 0;
    while let Some(packing) = sniff(&current)? {
        step += 1;
        let next = target.with_extension(format!("unpack{step}"));
        let mut output = BufWriter::new(File::create(&next)?);
        let input = BufReader::new(File::open(&current)?);
        match packing {
            Packing::Gzip => copy_capped(
                flate2::bufread::MultiGzDecoder::new(input),
                &mut output,
                limit,
            ),
            Packing::Bzip2 => copy_capped(
                bzip2::bufread::MultiBzDecoder::new(input),
                &mut output,
                limit,
            ),
            Packing::Xz => copy_capped(
                liblzma::bufread::XzDecoder::new_multi_decoder(input),
                &mut output,
                limit,
            ),
            Packing::Zip => {
                extract_zip(&current, source.member.as_deref(), &mut output, limit)
            }
            Packing::Tar => {
                extract_tar(&current, source.member.as_deref(), &mut output, limit)
            }
        }?;
        output.flush()?;
        fs::remove_file(&current)?;
        current = next;
    }
    match &source.keep {
        Some(pattern) => {
            filter_lines(&current, target, pattern)?;
            fs::remove_file(&current)
        }
        None => fs::rename(&current, target),
    }
}

fn pick_member(entries: &[(String, u64)], member: Option<&str>) -> io::Result<usize> {
    let pattern = member.map(Regex::new).transpose().map_err(io::Error::other)?;
    let candidates = entries.iter().enumerate().filter(|(_, (name, _))| {
        pattern.as_ref().is_none_or(|pattern| pattern.is_match(name))
    });
    let largest = candidates.max_by_key(|(_, (_, size))| *size);
    largest.map(|(index, _)| index).ok_or_else(|| io::Error::other("no archive member"))
}

fn extract_zip(
    path: &Path,
    member: Option<&str>,
    output: &mut impl Write,
    limit: u64,
) -> io::Result<u64> {
    let mut archive =
        zip::ZipArchive::new(File::open(path)?).map_err(io::Error::other)?;
    let mut entries = Vec::new();
    for index in 0..archive.len() {
        let entry = archive.by_index(index).map_err(io::Error::other)?;
        entries.push((entry.name().map(String::from).unwrap_or_default(), entry.size()));
    }
    let index = pick_member(&entries, member)?;
    copy_capped(archive.by_index(index).map_err(io::Error::other)?, output, limit)
}

fn extract_tar(
    path: &Path,
    member: Option<&str>,
    output: &mut impl Write,
    limit: u64,
) -> io::Result<u64> {
    let mut archive = tar::Archive::new(File::open(path)?);
    let entries: Vec<(String, u64)> = archive
        .entries()?
        .filter_map(Result::ok)
        .map(|entry| {
            let name =
                entry.path().map(|path| path.display().to_string()).unwrap_or_default();
            (name, entry.size())
        })
        .collect();
    let index = pick_member(&entries, member)?;
    let mut archive = tar::Archive::new(File::open(path)?);
    let entry =
        archive.entries()?.nth(index).ok_or_else(|| io::Error::other("tar"))??;
    copy_capped(entry, output, limit)
}

fn filter_lines(input: &Path, output: &Path, pattern: &str) -> io::Result<()> {
    let pattern = regex::bytes::Regex::new(pattern).map_err(io::Error::other)?;
    let mut writer = BufWriter::new(File::create(output)?);
    for line in BufReader::new(File::open(input)?).split(b'\n') {
        let line = line?;
        let line = line.strip_suffix(b"\r").unwrap_or(&line);
        if pattern.is_match(line) {
            writer.write_all(line)?;
            writer.write_all(b"\n")?;
        }
    }
    writer.flush()
}

fn resolve_hosts(target: &Path, pattern: &str) -> io::Result<()> {
    let pattern = Regex::new(&format!("(?m){pattern}")).map_err(io::Error::other)?;
    let text = String::from_utf8_lossy(&fs::read(target)?).into_owned();
    let hosts: BTreeSet<&str> =
        pattern.find_iter(&text).map(|found| found.as_str()).collect();
    let hosts = Vec::from_iter(hosts);
    let now = Timestamp::now();
    let older = older_copy(target).with_extension("resolved");
    let older = fs::read_to_string(older).unwrap_or_default();
    let addresses = Mutex::new(remembered(&older, &day(now - OLDEST_USED)));
    parallel(&hosts, 64, |host| {
        let Ok(resolved) = (*host, 0).to_socket_addrs() else {
            return;
        };
        let mut addresses = addresses.lock().expect("lock");
        addresses.extend(resolved.map(|address| (address.ip().to_string(), day(now))));
    });
    let addresses = addresses.into_inner().expect("lock").into_iter();
    let lines: Vec<String> =
        addresses.map(|(address, day)| format!("{address} # {day}")).collect();
    eprintln!("{:<40} resolved {} hosts", target.display(), hosts.len());
    fs::write(target.with_extension("resolved"), lines.join("\n"))
}

/// Names of VPN servers stand for a few of many addresses, others at every question.
fn remembered(older: &str, oldest: &str) -> BTreeMap<String, String> {
    let seen = older.lines().filter_map(|line| line.split_once(" # "));
    let recent = seen.filter(|(_, day)| *day >= oldest);
    recent.map(|(address, day)| (address.into(), day.into())).collect()
}

fn geofeed_urls(whois_text: &str, pattern: &Regex) -> Vec<String> {
    let urls = pattern.captures_iter(whois_text).map(|captures| captures[1].to_string());
    urls.collect::<BTreeSet<_>>().into_iter().collect()
}

pub fn geofeed_file(url: &str) -> PathBuf {
    let hash = url.bytes().fold(0xcbf29ce484222325u64, |hash, byte| {
        (hash ^ byte as u64).wrapping_mul(0x100000001b3)
    });
    input_path(&format!("geofeeds/{hash:016x}.csv"))
}

fn fetch_geofeeds(settings: &Settings, environment: &Environment) -> io::Result<()> {
    let geofeed = &settings.geofeeds;
    let text = Text::load();
    let reference = Regex::new(&text.patterns().geofeed_reference).expect("valid regex");
    let mut urls = BTreeSet::new();
    for name in &geofeed.sources {
        let bytes = fs::read(input_path(name)).unwrap_or_default();
        urls.extend(geofeed_urls(&String::from_utf8_lossy(&bytes), &reference));
    }
    fs::create_dir_all("inputs/geofeeds")?;
    let urls: Vec<String> = urls.into_iter().collect();
    let client = Client {
        agent: agent(&settings.user_agent, geofeed.timeout_seconds, false),
        plain_agent: agent(&settings.user_agent, geofeed.timeout_seconds, false),
        host_headers: HostHeaders::new(),
        retries: geofeed.retries,
        max_bytes: geofeed.max_bytes,
        environment: environment.clone(),
    };
    let source =
        Source { keep: Some(text.patterns().geofeed_line.clone()), ..Source::default() };
    let fetched = AtomicUsize::new(0);
    parallel(&urls, geofeed.concurrency, |url| {
        let target = geofeed_file(url);
        if fresh(&target, Some(geofeed.max_age_hours)) {
            return;
        }
        if let Err(error) = download_source(&client, &source, url, &target) {
            eprintln!("geofeed {url} FAILED: {error}");
            if !restore(&older_copy(&target), &target) {
                let _ = fs::write(&target, "");
            }
            return;
        }
        fetched.fetch_add(1, Ordering::Relaxed);
    });
    let fetched = fetched.load(Ordering::Relaxed);
    eprintln!("{:<40} {fetched} of {} fetched", "geofeeds (whois)", urls.len());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_source_takes_the_copy_of_an_earlier_build() {
        let folder = std::env::temp_dir().join(format!("older-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let (copy, target) = (folder.join("copy"), folder.join("target"));
        assert!(!restore(&copy, &target));
        fs::write(&copy, "192.0.2.1").unwrap();
        let week_ago = SystemTime::now() - OLDEST_USED - Duration::from_secs(60);
        File::options().write(true).open(&copy).unwrap().set_modified(week_ago).unwrap();
        assert!(!restore(&copy, &target));
        fs::write(&copy, "192.0.2.1").unwrap();
        assert!(restore(&copy, &target));
        assert_eq!(fs::read_to_string(&target).unwrap(), "192.0.2.1");
        assert_eq!(older_copy(&input_path("feeds/a")), Path::new(OLDER).join("feeds/a"));
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn addresses_of_a_name_are_remembered_for_a_while() {
        let older = "192.0.2.1 # 2026-01-09\n192.0.2.2 # 2026-01-01\n192.0.2.3";
        let kept = BTreeMap::from([("192.0.2.1".into(), "2026-01-09".into())]);
        assert_eq!(remembered(older, "2026-01-02"), kept);
    }

    #[test]
    fn fills_in_keys_with_digits() {
        let environment = Environment::from([("KEY2_TOKEN".into(), "secret".into())]);
        assert_eq!(
            expand("?token={KEY2_TOKEN}", &environment, 0).unwrap(),
            "?token=secret"
        );
        assert_eq!(expand("{OTHER2}", &environment, 0).unwrap_err(), "OTHER2");
    }

    #[test]
    fn fills_in_a_month_and_the_one_before() {
        let environment = Environment::new();
        let filled =
            |template, months_back| expand(template, &environment, months_back).unwrap();
        assert_eq!(filled("{year}-{mm}", 0), filled("{month}", 0));
        assert_eq!(filled("{previous_month}", 0), filled("{month}", 1));
        assert_eq!(filled("{previous_year}-{previous_mm}", 11), filled("{month}", 12));
    }
}
