// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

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
    rr::{
        Name, RData, RecordType,
        rdata::opt::{ClientSubnet, EdnsOption},
    },
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpStream, UdpSocket},
    sync::{Semaphore, mpsc, oneshot},
    time::{Instant, sleep_until, timeout},
};

const QUESTIONS_PER_SECOND: u32 = 4000;
const QUESTIONS_PER_RESOLVER: u32 = 500;
/// Networks in Germany, the United States, Brazil, Japan and Australia. Nobody there is
/// asked, name servers answer as if a visitor from there wanted to know.
const REGIONS: [[u8; 4]; 5] =
    [[91, 0, 0, 0], [12, 0, 0, 0], [200, 160, 0, 0], [203, 178, 128, 0], [1, 128, 0, 0]];
const REGION_LENGTH: u8 = 24;
const CONCURRENT_DOMAINS: usize = 4000;
const REPLY_TIMEOUT: Duration = Duration::from_secs(3);
const ATTEMPTS: usize = 4;
const FAILURES_IN_A_ROW: usize = 30;
const SECOND_CHANCE: Duration = Duration::from_secs(30);
const RECORDS_PER_TYPE: usize = 250;
const LONGEST_POLICY: usize = 600;
const LARGEST_PACKET: u16 = 1232;
pub const UNANSWERED: &str = "?";
pub const GONE: &str = "gone";
const DETAILS: [RecordType; 3] = [RecordType::AAAA, RecordType::NS, RecordType::MX];

#[derive(Clone, Copy)]
enum Mode {
    Websites,
    Regions,
    Policies,
    Servers,
    Mail,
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
        "regions" => Mode::Regions,
        "policies" => Mode::Policies,
        "servers" => Mode::Servers,
        "mail" => Mode::Mail,
        _ => return Err(io::Error::other("no such mode, see the usage")),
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
            Mode::Regions => self.regions(&name).await,
            Mode::Policies => self.policies(&name).await,
            Mode::Servers => self.server(&name).await,
            Mode::Mail => self.mail(&name).await,
        };
        let is_empty = columns.iter().all(String::is_empty);
        (!is_empty || matches!(mode, Mode::Websites))
            .then(|| format!("{domain}\t{}\n", columns.join("\t")))
    }

    async fn website(&self, name: &Name) -> Option<Vec<String>> {
        let reply = self.resolve(name, RecordType::A).await?;
        if reply.metadata.response_code == ResponseCode::NXDomain {
            return None;
        }
        let mut columns = vec![column(Some(&reply), RecordType::A)];
        for kind in DETAILS {
            columns.push(column(self.resolve(name, kind).await.as_ref(), kind));
        }
        Some(columns)
    }

    async fn regions(&self, name: &Name) -> Vec<String> {
        let mut addresses = Vec::new();
        for region in REGIONS.map(Ipv4Addr::from) {
            let reply = self.resolve_from(Some(region), name, RecordType::A).await;
            addresses.extend(reply.iter().flat_map(|it| values(it, RecordType::A)));
        }
        vec![unique(addresses.into_iter()).join(",")]
    }

    async fn policies(&self, name: &Name) -> Vec<String> {
        let texts = self.resolve(name, RecordType::TXT).await;
        let permits = self.resolve(name, RecordType::CAA).await;
        let signed = self.resolve(name, RecordType::DS).await;
        let reports = match name.prepend_label("_dmarc") {
            Ok(name) => self.resolve(&name, RecordType::TXT).await,
            Err(_) => None,
        };
        vec![
            policy(texts.as_ref(), "v=spf1"),
            services(texts.as_ref()),
            policy(reports.as_ref(), "v=dmarc1"),
            issuers(permits.as_ref()),
            column(signed.as_ref(), RecordType::DS),
        ]
    }

    async fn mail(&self, name: &Name) -> Vec<String> {
        let reply = self.resolve(name, RecordType::MX).await;
        let code = reply.as_ref().map(|reply| reply.metadata.response_code);
        match code {
            Some(ResponseCode::NXDomain) => vec![GONE.into()],
            _ => vec![column(reply.as_ref(), RecordType::MX)],
        }
    }

    async fn server(&self, name: &Name) -> Vec<String> {
        let mut addresses = Vec::new();
        for kind in [RecordType::A, RecordType::AAAA] {
            let reply = self.resolve(name, kind).await;
            addresses.extend(reply.iter().flat_map(|reply| values(reply, kind)));
        }
        vec![addresses.join(",")]
    }

    async fn resolve(&self, name: &Name, kind: RecordType) -> Option<Message> {
        self.resolve_from(None, name, kind).await
    }

    async fn resolve_from(
        &self,
        region: Option<Ipv4Addr>,
        name: &Name,
        kind: RecordType,
    ) -> Option<Message> {
        let mut unproven: Option<ResponseCode> = None;
        for _ in 0..ATTEMPTS {
            let resolver = self.next_resolver();
            self.wait_for_turn().await;
            let id = self.counter.fetch_add(1, Relaxed) as u16;
            let Some(reply) = resolver.ask(id, region, name, kind).await else {
                continue;
            };
            let code = reply.metadata.response_code;
            if !matches!(code, ResponseCode::NoError | ResponseCode::NXDomain) {
                continue;
            }
            if is_proven(&reply, kind) || unproven == Some(code) {
                return Some(reply);
            }
            unproven = Some(code);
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
            let most = self.resolvers.len() as u32 * QUESTIONS_PER_RESOLVER;
            *next_turn = turn + Duration::from_secs(1) / most.min(QUESTIONS_PER_SECOND);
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

    async fn ask(
        &self,
        id: u16,
        region: Option<Ipv4Addr>,
        name: &Name,
        kind: RecordType,
    ) -> Option<Message> {
        let mut question = Message::new(id, MessageType::Query, OpCode::Query);
        question.metadata.recursion_desired = true;
        question.add_query(Query::query(name.clone(), kind));
        let mut edns = Edns::new();
        edns.set_max_payload(LARGEST_PACKET);
        if let Some(region) = region {
            let subnet = ClientSubnet::new(region.into(), REGION_LENGTH, 0);
            edns.options_mut().insert(EdnsOption::Subnet(subnet));
        }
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

    async fn ask_over_tcp(&self, packet: &[u8]) -> Option<Message> {
        let mut stream = TcpStream::connect(self.socket.peer_addr().ok()?).await.ok()?;
        let length = (packet.len() as u16).to_be_bytes();
        stream.write_all(&[&length, packet].concat()).await.ok()?;

        let mut answer = vec![0; stream.read_u16().await.ok()?.into()];
        stream.read_exact(&mut answer).await.ok()?;
        Message::from_vec(&answer).ok()
    }
}

fn is_proven(reply: &Message, kind: RecordType) -> bool {
    let has_records = reply.answers.iter().any(|record| record.record_type() == kind);
    let is_alias = |data: &RData| matches!(data, RData::CNAME(_));
    let is_soa = |data: &RData| matches!(data, RData::SOA(_));
    let may_be_empty = kind != RecordType::NS
        && !reply.answers.iter().any(|record| is_alias(&record.data));
    has_records
        || may_be_empty && reply.authorities.iter().any(|record| is_soa(&record.data))
}

fn column(reply: Option<&Message>, kind: RecordType) -> String {
    reply.map_or(UNANSWERED.into(), |reply| values(reply, kind).join(","))
}

fn policy(reply: Option<&Message>, start: &str) -> String {
    let Some(reply) = reply else {
        return UNANSWERED.into();
    };
    let is_policy = |text: &String| text.to_lowercase().starts_with(start);
    values(reply, RecordType::TXT).into_iter().find(is_policy).unwrap_or_default()
}

fn services(reply: Option<&Message>) -> String {
    let Some(reply) = reply else {
        return UNANSWERED.into();
    };
    let texts = values(reply, RecordType::TXT);
    unique(texts.iter().filter_map(|text| service(text))).join(",")
}

fn issuers(reply: Option<&Message>) -> String {
    let Some(reply) = reply else {
        return UNANSWERED.into();
    };
    let permits = reply.answers.iter().filter_map(|record| match &record.data {
        RData::CAA(permit) if permit.tag.to_lowercase().starts_with("issue") => {
            Some(issuer(&permit.value))
        }
        _ => None,
    });
    unique(permits).join(",")
}

fn values(reply: &Message, kind: RecordType) -> Vec<String> {
    let records = reply.answers.iter().filter(|record| record.record_type() == kind);
    if kind == RecordType::MX {
        return exchanges(records.map(|record| &record.data));
    }
    unique(records.filter_map(|record| match &record.data {
        RData::A(address) => Some(address.to_string()),
        RData::AAAA(address) => Some(address.to_string()),
        RData::NS(server) => Some(host(&server.0)),
        RData::TXT(text) => Some(plain_text(&text.txt_data)),
        _ if kind == RecordType::DS => Some("signed".into()),
        _ => None,
    }))
}

fn exchanges<'a>(records: impl Iterator<Item = &'a RData>) -> Vec<String> {
    let mut exchanges: Vec<(u16, String)> = records
        .filter_map(|data| match data {
            RData::MX(mail) if mail.exchange.is_root() => Some((0, ".".into())),
            RData::MX(mail) => Some((mail.preference, host(&mail.exchange))),
            _ => None,
        })
        .filter(|(_, host)| !host.is_empty())
        .collect();
    exchanges.sort();
    exchanges.dedup();
    exchanges.truncate(RECORDS_PER_TYPE);
    exchanges.iter().map(|(preference, host)| format!("{preference} {host}")).collect()
}

fn unique(values: impl Iterator<Item = String>) -> Vec<String> {
    let mut values: Vec<String> = values.filter(|value| !value.is_empty()).collect();
    values.sort();
    values.dedup();
    values.truncate(RECORDS_PER_TYPE);
    values
}

fn host(name: &Name) -> String {
    let name = name.to_ascii().to_lowercase();
    let name = name.trim_end_matches('.');
    if is_plain(name, b"-_.") { name.to_string() } else { String::new() }
}

fn is_plain(text: &str, marks: &[u8]) -> bool {
    text.bytes().all(|byte| byte.is_ascii_alphanumeric() || marks.contains(&byte))
}

fn plain_text(parts: &[Box<[u8]>]) -> String {
    let text = String::from_utf8_lossy(&parts.concat()).into_owned();
    let text = text.chars().filter(|letter| !letter.is_control());
    text.take(LONGEST_POLICY).collect::<String>().trim().to_string()
}

fn issuer(value: &[u8]) -> String {
    let value = String::from_utf8_lossy(value).to_lowercase();
    let issuer = value.split(';').next().unwrap_or_default().trim();
    let is_host = issuer.contains('.') && is_plain(issuer, b"-.");
    if is_host { issuer.to_string() } else { String::new() }
}

fn service(text: &str) -> Option<String> {
    let (name, _) = text.split_once(['=', ':'])?;
    let name = name.trim().to_lowercase();
    let is_name = (2..=50).contains(&name.len())
        && is_plain(&name, b"-_.")
        && name.bytes().any(|byte| byte.is_ascii_lowercase());
    (is_name && name != "v").then_some(name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use hickory_proto::rr::{
        Record,
        rdata::{CAA, CNAME, MX, SOA},
    };

    fn name(text: &str) -> Name {
        Name::from_ascii(text).unwrap()
    }

    fn reply(answers: Vec<RData>, authorities: Vec<RData>) -> Message {
        let mut reply = Message::new(1, MessageType::Response, OpCode::Query);
        let record = |data| Record::from_rdata(name("a.com."), 60, data);
        reply.answers = answers.into_iter().map(record).collect();
        reply.authorities = authorities.into_iter().map(record).collect();
        reply
    }

    fn start_of_authority() -> RData {
        let contact = Name::from_labels(["host.master", "a", "com"]).unwrap();
        RData::SOA(SOA::new(name("ns1.a.com."), contact, 7, 1, 1, 1, 1))
    }

    #[test]
    fn an_empty_answer_needs_a_proof_and_a_failed_one_stays_unknown() {
        assert!(!is_proven(&reply(vec![], vec![]), RecordType::MX));
        let proven = reply(vec![], vec![start_of_authority()]);
        assert!(is_proven(&proven, RecordType::MX));
        assert_eq!(column(Some(&proven), RecordType::MX), "");
        assert_eq!(column(None, RecordType::MX), UNANSWERED);
        assert_eq!(policy(None, "v=spf1"), UNANSWERED);
    }

    #[test]
    fn a_filter_that_redirects_a_website_proves_nothing() {
        assert!(!is_proven(&reply(vec![], vec![start_of_authority()]), RecordType::NS));
        let safe_search = RData::CNAME(CNAME(name("forcesafesearch.a.com.")));
        let redirected = reply(vec![safe_search], vec![start_of_authority()]);
        assert!(!is_proven(&redirected, RecordType::MX));
    }

    #[test]
    fn mail_servers_are_sorted_by_preference() {
        let mail = |preference, host| RData::MX(MX::new(preference, name(host)));
        let found = reply(vec![mail(20, "a.b.com."), mail(5, "z.b.com.")], vec![]);
        assert_eq!(values(&found, RecordType::MX), ["5 z.b.com", "20 a.b.com"]);
        let refused = reply(vec![mail(0, ".")], vec![]);
        assert_eq!(values(&refused, RecordType::MX), ["0 ."]);
    }

    #[test]
    fn permits_name_issuers() {
        let permit = |tag: &str, value: &str| {
            let mut permit = CAA::new_issue(false, None, vec![]);
            permit.tag = tag.into();
            permit.value = value.into();
            RData::CAA(permit)
        };
        let permits = [permit("issue", "pki.goog"), permit("iodef", "mailto:pki@a.com")];
        let found = reply(permits.into(), vec![]);
        assert_eq!(issuers(Some(&found)), "pki.goog");
        assert_eq!(issuers(None), UNANSWERED);
    }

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
