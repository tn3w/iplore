use std::{
    collections::HashMap,
    fs::{self, File},
    io::{self, BufRead, BufReader, BufWriter, Write},
    net::Ipv4Addr,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering::Relaxed},
    },
    time::Duration,
};

use hickory_proto::{
    op::{Edns, Message, MessageType, OpCode, Query, ResponseCode},
    rr::{Name, RData, RecordType},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpStream, UdpSocket},
    sync::{Semaphore, mpsc, oneshot},
    time::{Instant, sleep_until, timeout},
};

const QUESTIONS_PER_SECOND: u32 = 4000;
const CONCURRENT_DOMAINS: usize = 4000;
const REPLY_TIMEOUT: Duration = Duration::from_secs(3);
const ATTEMPTS: usize = 4;
const FAILURES_IN_A_ROW: usize = 30;
const SECOND_CHANCE: Duration = Duration::from_secs(30);
const RECORDS_PER_TYPE: usize = 250;
const LONGEST_POLICY: usize = 600;
const DETAILS: [RecordType; 3] = [RecordType::AAAA, RecordType::NS, RecordType::MX];

#[derive(Clone, Copy)]
enum Mode {
    Websites,
    Policies,
    Servers,
}

struct Resolver {
    socket: UdpSocket,
    waiting: Mutex<HashMap<u16, oneshot::Sender<Message>>>,
    failures: AtomicUsize,
}

struct Pool {
    resolvers: Vec<Arc<Resolver>>,
    counter: AtomicUsize,
    next_turn: Mutex<Instant>,
}

#[tokio::main]
pub async fn run(
    mode: &str,
    resolvers: &str,
    domains: &str,
    output: &str,
) -> io::Result<()> {
    let mode = match mode {
        "websites" => Mode::Websites,
        "policies" => Mode::Policies,
        "servers" => Mode::Servers,
        _ => return Err(io::Error::other("ask for websites, policies or servers")),
    };
    let pool = Arc::new(Pool::start(&fs::read_to_string(resolvers)?).await?);
    let places = Arc::new(Semaphore::new(CONCURRENT_DOMAINS));
    let (sender, mut receiver) = mpsc::unbounded_channel::<String>();

    let mut output = BufWriter::new(File::create(output)?);
    let writer = tokio::spawn(async move {
        while let Some(line) = receiver.recv().await {
            output.write_all(line.as_bytes())?;
        }
        output.flush()
    });

    for (index, domain) in BufReader::new(File::open(domains)?).lines().enumerate() {
        let domain = domain?;
        if index % 100_000 == 0 {
            eprintln!("{index} domains, {} usable resolvers", pool.usable());
        }
        let place = places.clone().acquire_owned().await.expect("open semaphore");
        let (pool, sender) = (pool.clone(), sender.clone());
        tokio::spawn(async move {
            if let Some(line) = pool.describe(&domain, mode).await {
                let _ = sender.send(line);
            }
            drop(place);
        });
    }
    drop(sender);
    writer.await?
}

impl Pool {
    async fn start(list: &str) -> io::Result<Self> {
        let mut resolvers = Vec::new();
        for address in list.lines().filter_map(|line| line.trim().parse().ok()) {
            resolvers.push(Resolver::start(address).await?);
        }
        Ok(Self {
            resolvers,
            counter: AtomicUsize::new(0),
            next_turn: Mutex::new(Instant::now()),
        })
    }

    fn usable(&self) -> usize {
        self.resolvers.iter().filter(|resolver| resolver.is_usable()).count()
    }

    async fn describe(&self, domain: &str, mode: Mode) -> Option<String> {
        let name = Name::from_ascii(format!("{domain}.")).ok()?;
        let columns = match mode {
            Mode::Websites => self.website(&name).await?,
            Mode::Policies => self.policies(&name).await,
            Mode::Servers => self.server(&name).await,
        };
        let is_empty = columns.iter().all(String::is_empty);
        (!is_empty || matches!(mode, Mode::Websites))
            .then(|| format!("{domain}\t{}\n", columns.join("\t")))
    }

    async fn website(&self, name: &Name) -> Option<Vec<String>> {
        let mut columns = vec![self.resolve(name, RecordType::A).await?.join(",")];
        for kind in DETAILS {
            columns.push(self.list(name, kind).await.join(","));
        }
        Some(columns)
    }

    async fn policies(&self, name: &Name) -> Vec<String> {
        let texts = self.list(name, RecordType::TXT).await;
        let is_sender_policy = |text: &&String| text.to_lowercase().starts_with("v=spf1");
        let senders = texts.iter().find(is_sender_policy).cloned().unwrap_or_default();
        let mut services: Vec<String> =
            texts.iter().filter_map(|text| service(text)).collect();
        services.sort();
        services.dedup();

        let reports = match name.prepend_label("_dmarc") {
            Ok(name) => self.list(&name, RecordType::TXT).await,
            Err(_) => Vec::new(),
        };
        let is_report_policy =
            |text: &String| text.to_lowercase().starts_with("v=dmarc1");
        let reports = reports.into_iter().find(is_report_policy).unwrap_or_default();
        let issuers = self.list(name, RecordType::CAA).await;
        let signed = self.list(name, RecordType::DS).await;
        vec![senders, services.join(","), reports, issuers.join(","), signed.concat()]
    }

    async fn server(&self, name: &Name) -> Vec<String> {
        let mut addresses = self.list(name, RecordType::A).await;
        addresses.extend(self.list(name, RecordType::AAAA).await);
        vec![addresses.join(",")]
    }

    async fn list(&self, name: &Name, kind: RecordType) -> Vec<String> {
        self.resolve(name, kind).await.unwrap_or_default()
    }

    async fn resolve(&self, name: &Name, kind: RecordType) -> Option<Vec<String>> {
        for _ in 0..ATTEMPTS {
            let resolver = self.next_resolver();
            self.wait_for_turn().await;
            let id = self.counter.fetch_add(1, Relaxed) as u16;
            let Some(reply) = resolver.ask(id, name, kind).await else {
                continue;
            };
            match reply.metadata.response_code {
                ResponseCode::NoError => return Some(values(&reply, kind)),
                ResponseCode::NXDomain => return None,
                _ => continue,
            }
        }
        None
    }

    fn next_resolver(&self) -> &Resolver {
        let start = self.counter.fetch_add(1, Relaxed);
        let count = self.resolvers.len();
        let mut candidates =
            (0..count).map(|step| &self.resolvers[(start + step) % count]);
        candidates
            .find(|resolver| resolver.is_usable())
            .unwrap_or(&self.resolvers[start % count])
    }

    async fn wait_for_turn(&self) {
        let turn = {
            let mut next_turn = self.next_turn.lock().unwrap();
            let turn = (*next_turn).max(Instant::now());
            *next_turn = turn + Duration::from_secs(1) / QUESTIONS_PER_SECOND;
            turn
        };
        sleep_until(turn).await;
    }
}

impl Resolver {
    async fn start(address: Ipv4Addr) -> io::Result<Arc<Self>> {
        let socket = UdpSocket::bind("0.0.0.0:0").await?;
        socket.connect((address, 53)).await?;
        let resolver = Arc::new(Self {
            socket,
            waiting: Mutex::default(),
            failures: AtomicUsize::new(0),
        });
        tokio::spawn(resolver.clone().receive());
        tokio::spawn(resolver.clone().retry_regularly());
        Ok(resolver)
    }

    fn is_usable(&self) -> bool {
        self.failures.load(Relaxed) < FAILURES_IN_A_ROW
    }

    async fn retry_regularly(self: Arc<Self>) {
        let mut interval = tokio::time::interval(SECOND_CHANCE);
        loop {
            interval.tick().await;
            self.failures.fetch_min(FAILURES_IN_A_ROW - 3, Relaxed);
        }
    }

    async fn receive(self: Arc<Self>) {
        let mut buffer = [0; 8192];
        loop {
            let Ok(length) = self.socket.recv(&mut buffer).await else {
                tokio::time::sleep(Duration::from_millis(50)).await;
                continue;
            };
            let Ok(reply) = Message::from_vec(&buffer[..length]) else {
                continue;
            };
            let waiting = self.waiting.lock().unwrap().remove(&reply.metadata.id);
            if let Some(waiting) = waiting {
                let _ = waiting.send(reply);
            }
        }
    }

    async fn ask(&self, id: u16, name: &Name, kind: RecordType) -> Option<Message> {
        let mut question = Message::new(id, MessageType::Query, OpCode::Query);
        question.metadata.recursion_desired = true;
        question.add_query(Query::query(name.clone(), kind));
        let mut edns = Edns::new();
        edns.set_max_payload(4096);
        question.set_edns(edns);

        let (sender, receiver) = oneshot::channel();
        self.waiting.lock().unwrap().insert(id, sender);
        let packet = question.to_vec().ok()?;
        let exchange = async {
            self.socket.send(&packet).await.ok()?;
            receiver.await.ok()
        };
        let mut reply = timeout(REPLY_TIMEOUT, exchange).await.ok().flatten();
        if reply.as_ref().is_some_and(|reply| reply.metadata.truncation) {
            let exchange = self.ask_over_tcp(&packet);
            reply = timeout(REPLY_TIMEOUT, exchange).await.ok().flatten();
        }
        let reply = reply.filter(|reply| {
            let asked = reply.queries.first();
            asked.is_some_and(|asked| asked.name() == name && asked.query_type() == kind)
        });

        if reply.is_some() {
            self.failures.store(0, Relaxed);
        } else {
            self.waiting.lock().unwrap().remove(&id);
            self.failures.fetch_add(1, Relaxed);
        }
        reply
    }
}

impl Resolver {
    async fn ask_over_tcp(&self, packet: &[u8]) -> Option<Message> {
        let mut stream = TcpStream::connect(self.socket.peer_addr().ok()?).await.ok()?;
        let length = (packet.len() as u16).to_be_bytes();
        stream.write_all(&[&length, packet].concat()).await.ok()?;

        let mut answer = vec![0; stream.read_u16().await.ok()?.into()];
        stream.read_exact(&mut answer).await.ok()?;
        Message::from_vec(&answer).ok()
    }
}

fn values(reply: &Message, kind: RecordType) -> Vec<String> {
    let records = reply.answers.iter().filter(|record| record.record_type() == kind);
    let values = records.filter_map(|record| match &record.data {
        RData::A(address) => Some(address.to_string()),
        RData::AAAA(address) => Some(address.to_string()),
        RData::NS(server) => Some(host(&server.0)),
        RData::MX(mail) => Some(host(&mail.exchange)),
        RData::TXT(text) => Some(plain_text(&text.txt_data)),
        RData::CAA(permit) if permit.tag.starts_with("issue") => {
            Some(issuer(&permit.value))
        }
        _ if kind == RecordType::DS => Some("signed".into()),
        _ => None,
    });
    let mut values: Vec<String> = values.filter(|value| !value.is_empty()).collect();
    values.sort();
    values.dedup();
    values.truncate(RECORDS_PER_TYPE);
    values
}

fn host(name: &Name) -> String {
    let name = name.to_ascii().to_lowercase();
    let name = name.trim_end_matches('.');
    let is_plain =
        name.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"-_.".contains(&byte));
    if is_plain { name.to_string() } else { String::new() }
}

fn plain_text(parts: &[Box<[u8]>]) -> String {
    let text = String::from_utf8_lossy(&parts.concat()).into_owned();
    let text = text.chars().filter(|letter| !letter.is_control());
    text.take(LONGEST_POLICY).collect::<String>().trim().to_string()
}

fn issuer(value: &[u8]) -> String {
    let value = String::from_utf8_lossy(value).to_lowercase();
    let issuer = value.split(';').next().unwrap_or_default().trim();
    let is_host = issuer.contains('.')
        && issuer
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-.".contains(&byte));
    if is_host { issuer.to_string() } else { String::new() }
}

fn service(text: &str) -> Option<String> {
    let (name, _) = text.split_once(['=', ':'])?;
    let name = name.trim().to_lowercase();
    let is_name = (2..=50).contains(&name.len())
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-_.".contains(&byte))
        && name.bytes().any(|byte| byte.is_ascii_lowercase());
    (is_name && name != "v").then_some(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_name_of_a_verification_is_kept() {
        let name = |text| service(text);
        assert_eq!(
            name("google-site-verification=secret").unwrap(),
            "google-site-verification"
        );
        assert_eq!(name("MS=ms123").unwrap(), "ms");
        for text in ["v=spf1 -all", "just a sentence", "two words=1", "123=4"] {
            assert_eq!(name(text), None, "{text}");
        }
    }

    #[test]
    fn issuers_are_host_names() {
        assert_eq!(
            issuer(b"letsencrypt.org; validationmethods=dns-01"),
            "letsencrypt.org"
        );
        assert_eq!(issuer(b";"), "");
    }
}
