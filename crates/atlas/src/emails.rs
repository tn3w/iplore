// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    fs::{self, File},
    io::{self, BufWriter, Write},
    path::Path,
};

use flate2::{Compression, write::GzEncoder};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::json;
use store::{Writer, is_official_suffix, platform, registrable};

use crate::{
    domains::is_domain,
    resolve::{GONE, UNANSWERED},
    sources::Sources,
};

const LISTS: &str = include_str!("../../../data/emails.json");
const KNOWN: &str = "known-domains.csv.gz";
const KNOWN_SERVERS: &str = "known-servers.csv";
const WEBSITES: &str = "website-mail.tsv.zst";
const FIRST_LISTED: &str = "first-listed.tsv";
// taken off the careful list, but copies of it keep the name
const REMOVED: &str = "removed.txt";
// deleted from a list as unregistered, whoever holds the name now is someone else
const LAPSED: &str = "lapsed.txt";
// too few of their domains are on good lists to be learned
const SURE_SERVERS: [&str; 12] = [
    "akses.email",
    "bansosmail.com",
    "exolinker.com",
    "mailmedi.com",
    "mailwave.net",
    "temp-mail-free.com",
    "temp-mailo.org",
    "tempatmail.com",
    "tempmailmmo.com",
    "tempy.email",
    "tm-mails.com",
    "xrouter.biz.id",
];
// this service shares its address with the other customers of its web host
const SHARED_ADDRESS: &str = "24hour.email";
// anybody gets a name below these, one abused name says nothing about the others
const SHARED_ZONES: [&str; 25] = [
    "25u.com",
    "42web.io",
    "4pu.com",
    "biz.st",
    "bot.nu",
    "chickenkiller.com",
    "ezua.com",
    "fr.cr",
    "fr.nf",
    "ftp.sh",
    "infos.st",
    "mooo.com",
    "pe.hu",
    "qd.je",
    "rf.gd",
    "route64.de",
    "rr.nu",
    "soon.it",
    "uk.org",
    "uk.to",
    "undo.it",
    "us.to",
    "vpn64.de",
    "ydns.eu",
    "zyns.com",
];
// mail of aliases and mailboxes, a name there is one person and not throwaway
const PERSONAL_MAIL: [&str; 10] = [
    "addy.io",
    "anonaddy.me",
    "burnermail.io",
    "freeola.com",
    "junkemailfilter.com",
    "mail.com",
    "mail.dk",
    "simplelogin.co",
    "spamgourmet.com",
    "tlen.pl",
];
// many small firms have their mail there: a copied list alone is no proof
const BUSINESS_MAIL: [&str; 20] = [
    "aliyun.com",
    "emailsrvr.com",
    "feishu.cn",
    "google.com",
    "googlemail.com",
    "icloud.com",
    "ionos.com",
    "ionos.de",
    "ionos.fr",
    "messagingengine.com",
    "migadu.com",
    "netease.com",
    "one.com",
    "protonmail.ch",
    "qq.com",
    "titan.email",
    "yandex.net",
    "yandex.ru",
    "zoho.com",
    "zoho.eu",
];
const LIST_BEGAN: &str = "2026-12-24";
const FEWEST_DOMAINS: usize = 10;
const LISTED_PERCENT: usize = 95;
const SURE_PERCENT: usize = 30;
// companies pay for these, throwaway services do not
const COMPANY_MAIL: [&str; 9] = [
    "barracudanetworks.com",
    "cscdns.net",
    "iphmx.com",
    "messagelabs.com",
    "mimecast.com",
    "mx.microsoft",
    "outlook.com",
    "ppe-hosted.com",
    "pphosted.com",
];
// the list of mail services has short names of its own and counts Naver to its competitor
const NAMES: [(&str, &str); 26] = [
    ("gmail.com", "Gmail"),
    ("proton.me", "Proton Mail"),
    ("outlook.com", "Outlook.com"),
    ("fastmail.com", "Fastmail"),
    ("mail.ru", "Mail.ru"),
    ("yandex.ru", "Yandex Mail"),
    ("qq.com", "QQ Mail"),
    ("t-online.de", "Telekom Mail"),
    ("zohomail.com", "Zoho Mail"),
    ("tutanota.com", "Tuta"),
    ("hushmail.com", "Hushmail"),
    ("freenet.de", "freenet Mail"),
    ("yahoo.co.jp", "Yahoo Japan"),
    ("seznam.cz", "Seznam Email"),
    ("kolabnow.com", "Kolab Now"),
    ("runbox.com", "Runbox"),
    ("addy.io", "addy.io"),
    ("naver.com", "Naver"),
    ("web.de", "WEB.DE"),
    ("webgmx", "GMX"),
    ("me.com", "iCloud Mail"),
    ("apple", "iCloud Mail"),
    ("yahoo/aol", "Yahoo and AOL"),
    ("netease", "NetEase"),
    ("kpnmail", "KPN"),
    ("simplelogin", "SimpleLogin"),
];
const INSTITUTIONS: [&str; 5] = ["gov", "gob", "edu", "ac", "mil"];

#[derive(Deserialize)]
struct List {
    name: String,
    #[serde(rename = "use")]
    purpose: String,
}

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord, Debug)]
#[serde(rename_all = "snake_case")]
enum Evidence {
    CollectedList,
    CheckedList,
    CarefulList,
    MailServer,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
struct Disposable {
    domain: String,
    status: String,
    evidence: Evidence,
    service: String,
    mail_server: String,
    lists: usize,
    first_seen: String,
}

#[derive(Serialize, Clone, Debug)]
struct Provider {
    domain: String,
    kind: String,
    name: String,
    cost: String,
}

#[derive(Serialize, Deserialize)]
struct Server {
    server: String,
    service: String,
    domains: usize,
}

#[derive(Deserialize)]
struct Described {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    costs: String,
    #[serde(default)]
    hosts: Vec<String>,
    #[serde(default)]
    mx_hosts: Vec<String>,
}

#[derive(Default)]
struct Throwaway {
    names: HashMap<String, String>,
    learned: HashSet<String>,
    addresses: HashMap<String, String>,
}

#[derive(Default)]
struct Listed {
    lists: usize,
    is_vouched: bool,
    evidence: Option<Evidence>,
}

pub fn list(inputs: &str, output: &str) -> io::Result<()> {
    let sources = Sources { directory: inputs.into() };
    let mut domains: BTreeSet<String> = listed(&sources)?.into_keys().collect();
    domains.extend(known(&sources)?.into_keys());
    domains.extend(providers(&sources)?.0.into_keys());

    let servers: HashSet<String> = known_servers(&sources)?.into_iter().collect();
    let named =
        throwaway_servers(&fs::read_to_string(sources.path("throwaway_mail_servers"))?);
    let is_throwaway = |host: &str| {
        servers.contains(host) || named.iter().any(|(server, ..)| server == host)
    };
    let websites = websites(&sources)?;
    let found = websites.filter(|(_, hosts)| hosts.iter().any(|it| is_throwaway(it)));
    domains.extend(found.map(|(domain, _)| domain));
    let own = named.iter().filter_map(|(server, ..)| registrable(server));
    domains.extend(own.map(String::from));
    fs::write(output, domains.into_iter().map(|it| it + "\n").collect::<String>())
}

pub fn build(inputs: &str, output: &str) -> io::Result<()> {
    let sources = Sources { directory: inputs.into() };
    let (mut providers, own_operators) = providers(&sources)?;
    let listed = listed(&sources)?;
    let mail: HashMap<String, String> =
        sources.lines("mail.tsv")?.filter_map(|line| split(&line)).collect();
    name_by_server(&mut providers, &mail);
    let mut throwaway = throwaway(&sources)?;
    learn(&mut throwaway, &sources, &mail, &listed, &own_operators)?;
    let addresses = addresses(&sources)?;
    let popular: HashSet<String> = sources.ranking("tranco.zip")?.into_iter().collect();
    let known = known(&sources)?;
    let removed = names(&sources, REMOVED)?;
    let lapsed = names(&sources, LAPSED)?;
    let first_listed: HashMap<String, String> =
        sources.lines(FIRST_LISTED)?.filter_map(|line| split(&line)).collect();
    let today = Timestamp::now().strftime("%Y-%m-%d").to_string();

    let candidates: BTreeSet<&String> = listed.keys().chain(mail.keys()).collect();
    let nothing = Listed::default();
    let judged = candidates.into_iter().filter_map(|domain| {
        let answer = mail.get(domain).map_or("", String::as_str);
        let hosts = hosts(answer);
        let server = hosts
            .iter()
            .find_map(|host| Some((host, throwaway.service(host, addresses.get(host))?)));
        let known = known.get(domain);
        let listed = listed.get(domain).unwrap_or(&nothing);
        let by_list = listed.evidence.map(|it| {
            let is_lapsed = it == Evidence::CheckedList && lapsed.contains(domain);
            if is_lapsed { Evidence::CollectedList } else { it }
        });
        // only without an answer does the service of yesterday still count
        let carried = known.filter(|_| [UNANSWERED, ""].contains(&answer));
        let evidence = match server {
            Some(_) => Evidence::MailServer,
            None => by_list.max(carried.and_then(Disposable::seen_before))?,
        };
        let is_copy = evidence < Evidence::CarefulList
            && registrable(domain) == Some(domain)
            && removed.contains(domain);
        let is_personal = evidence < Evidence::MailServer
            && (is_personal_mail(&hosts) || is_below(domain, &providers));
        let is_zone =
            evidence < Evidence::MailServer && SHARED_ZONES.contains(&domain.as_str());
        let is_spared = if evidence < Evidence::CarefulList {
            popular.contains(domain) || is_company_mail(&hosts)
        } else {
            popular.contains(domain) && !listed.is_vouched
        };
        if is_copy
            || is_personal
            || is_zone
            || !is_disposable(domain, evidence, is_spared)
        {
            return None;
        }
        Some(Disposable {
            domain: domain.clone(),
            status: status(answer, server.is_some()).into(),
            evidence,
            service: match server {
                Some((_, service)) => service.into(),
                None => carried.map(|it| it.service.clone()).unwrap_or_default(),
            },
            mail_server: server
                .map(|(host, _)| host)
                .or(hosts.first())
                .cloned()
                .unwrap_or_default(),
            lists: listed.lists,
            first_seen: first_seen(first_listed.get(domain), known, &today),
        })
    });
    let disposable: Vec<Disposable> = judged
        .filter(|found| match providers.get(&found.domain) {
            // a throwaway mail server says more than a list of providers
            Some((_, is_sure)) => {
                found.evidence == Evidence::MailServer
                    || !is_sure && found.evidence > Evidence::CollectedList
            }
            None => true,
        })
        .collect();
    let names: HashSet<&String> = disposable.iter().map(|it| &it.domain).collect();
    let providers = providers.into_values().map(|(provider, _)| provider);
    let providers = providers.filter(|it| {
        let is_name = !is_official_suffix(&it.domain);
        is_name && it.kind != "reserved" && !names.contains(&it.domain)
    });
    let providers: Vec<Provider> = providers.collect();

    write(Path::new(output), &disposable, &providers, &throwaway)
}

impl Disposable {
    fn seen_before(&self) -> Option<Evidence> {
        (!self.service.is_empty()).then_some(Evidence::CheckedList)
    }

    fn is_certain(&self) -> bool {
        let is_business = || {
            let operator = registrable(&self.mail_server);
            operator.is_some_and(|it| BUSINESS_MAIL.contains(&it))
        };
        self.evidence > Evidence::CollectedList
            && self.status != GONE
            && !(self.evidence == Evidence::CheckedList && is_business())
    }
}

impl Throwaway {
    fn service(&self, host: &str, addresses: Option<&String>) -> Option<&str> {
        let mut addresses = addresses.into_iter().flat_map(|all| all.split(','));
        let by_address = || addresses.find_map(|it| self.addresses.get(it));
        let named = self.names.get(host).or_else(by_address);
        let is_learned = || self.learned.contains(registrable(host)?).then_some("");
        named.map(String::as_str).or_else(is_learned)
    }
}

fn is_disposable(domain: &str, evidence: Evidence, is_spared: bool) -> bool {
    let mut labels = domain.rsplit('.');
    let is_institution = labels.by_ref().take(2).any(|it| INSTITUTIONS.contains(&it));
    if is_official_suffix(domain) {
        return false;
    }
    match evidence {
        Evidence::MailServer => true,
        Evidence::CarefulList => !is_institution && !is_spared,
        _ => !is_institution && !is_spared && platform(domain) != Some(domain),
    }
}

fn is_company_mail(hosts: &[String]) -> bool {
    let mut operators = hosts.iter().filter_map(|host| registrable(host));
    operators.any(|operator| COMPANY_MAIL.contains(&operator))
}

fn is_personal_mail(hosts: &[String]) -> bool {
    let mut operators = hosts.iter().filter_map(|host| registrable(host));
    operators.any(|operator| PERSONAL_MAIL.contains(&operator))
}

fn is_below(domain: &str, providers: &Providers) -> bool {
    let mut parents = domain.match_indices('.').map(|(at, _)| &domain[at + 1..]);
    parents.any(|parent| {
        let is_sure = providers.get(parent).is_some_and(|(_, is_sure)| *is_sure);
        is_sure && !is_official_suffix(parent)
    })
}

fn first_seen(
    listed: Option<&String>,
    known: Option<&Disposable>,
    today: &str,
) -> String {
    let own = known.map_or(today, |it| &it.first_seen);
    let own = if own == LIST_BEGAN { "" } else { own };
    listed.map_or(own, String::as_str).into()
}

fn status(answer: &str, is_throwaway: bool) -> &'static str {
    match answer {
        _ if is_throwaway => "active",
        GONE => GONE,
        UNANSWERED => "unknown",
        _ if hosts(answer).is_empty() => "no_mail_server",
        _ => "other_mail_server",
    }
}

fn hosts(answer: &str) -> Vec<String> {
    let hosts = answer.split(',').filter_map(|entry| entry.split_once(' '));
    let hosts = hosts.map(|(_, host)| host.trim_end_matches('.').to_lowercase());
    hosts.filter(|host| !["", "localhost"].contains(&host.as_str())).collect()
}

fn split(line: &str) -> Option<(String, String)> {
    line.split_once('\t').map(|(name, value)| (name.into(), value.trim().into()))
}

fn files_for(purpose: &str) -> Vec<String> {
    let lists: Vec<List> = serde_json::from_str(LISTS).expect("valid JSON");
    lists.into_iter().filter(|it| it.purpose == purpose).map(|it| it.name).collect()
}

fn domains_in(text: &str) -> HashSet<String> {
    // mail servers beside a domain are no domains with mailboxes
    let is_read = |line: &&str| !line.starts_with('#') && !line.contains("\"hostname\"");
    let lines = text.lines().filter(is_read);
    let is_letter = |letter: char| letter.is_alphanumeric() || "-_.".contains(letter);
    let words = lines.flat_map(|line| line.split(|letter| !is_letter(letter)));
    words.map(str::to_lowercase).filter(|word| is_domain(word)).collect()
}

fn names(sources: &Sources, file: &str) -> io::Result<HashSet<String>> {
    if !sources.path(file).exists() {
        return Ok(HashSet::new());
    }
    Ok(sources.lines(file)?.collect())
}

fn listed(sources: &Sources) -> io::Result<HashMap<String, Listed>> {
    let mut found: HashMap<String, Listed> = HashMap::new();
    for (purpose, evidence) in [
        ("careful", Evidence::CarefulList),
        ("checked", Evidence::CheckedList),
        ("collected", Evidence::CollectedList),
    ] {
        for file in files_for(purpose) {
            for domain in domains_in(&fs::read_to_string(sources.path(&file))?) {
                let listed = found.entry(domain).or_default();
                listed.lists += 1;
                listed.is_vouched |= file == "throwlist";
                listed.evidence.get_or_insert(evidence);
            }
        }
    }
    Ok(found)
}

fn known(sources: &Sources) -> io::Result<HashMap<String, Disposable>> {
    if !sources.path(KNOWN).exists() {
        return Ok(HashMap::new());
    }
    let rows = csv::Reader::from_reader(sources.reader(KNOWN)?).into_deserialize();
    let rows = rows.map(|row| row.map(|it: Disposable| (it.domain.clone(), it)));
    rows.collect::<Result<_, _>>().map_err(io::Error::from)
}

fn known_servers(sources: &Sources) -> io::Result<Vec<String>> {
    if !sources.path(KNOWN_SERVERS).exists() {
        return Ok(Vec::new());
    }
    let rows = csv::Reader::from_reader(sources.reader(KNOWN_SERVERS)?);
    let rows = rows.into_deserialize().map(|row| row.map(|it: Server| it.server));
    rows.collect::<Result<_, _>>().map_err(io::Error::from)
}

fn websites(
    sources: &Sources,
) -> io::Result<impl Iterator<Item = (String, Vec<String>)>> {
    let lines = sources.lines(WEBSITES)?.filter_map(|line| split(&line));
    Ok(lines.map(|(domain, answer)| (domain, hosts(&answer))))
}

fn addresses(sources: &Sources) -> io::Result<HashMap<String, String>> {
    Ok(sources.lines("server-addresses.tsv")?.filter_map(|line| split(&line)).collect())
}

fn throwaway_servers(text: &str) -> Vec<(String, String, bool)> {
    let services = text.split("\n- service: ").skip(1).flat_map(|service| {
        let name = service.lines().next().unwrap_or_default().trim_matches('"');
        let has_own_address = !service.contains("by_address: false");
        let servers = service.lines().filter_map(|line| line.strip_prefix("    - "));
        servers
            .map(move |host| (host.trim().to_lowercase(), name.into(), has_own_address))
    });
    services.collect()
}

fn throwaway(sources: &Sources) -> io::Result<Throwaway> {
    let text = fs::read_to_string(sources.path("throwaway_mail_servers"))?;
    let addresses = addresses(sources)?;
    let mut throwaway = Throwaway::default();
    for (host, service, has_own_address) in throwaway_servers(&text) {
        let is_own = has_own_address && service != SHARED_ADDRESS;
        let addresses = addresses.get(&host).filter(|_| is_own);
        for address in addresses.into_iter().flat_map(|all| all.split(',')) {
            throwaway.addresses.insert(address.into(), service.clone());
        }
        throwaway.names.insert(host, service);
    }
    Ok(throwaway)
}

fn learn(
    throwaway: &mut Throwaway,
    sources: &Sources,
    mail: &HashMap<String, String>,
    listed: &HashMap<String, Listed>,
    own_operators: &HashSet<String>,
) -> io::Result<()> {
    let mut counts: HashMap<String, [usize; 3]> = HashMap::new();
    // one owner with a name in many endings says nothing about the server
    let mut brands: HashMap<String, HashSet<String>> = HashMap::new();
    let websites = websites(sources)?.filter(|(domain, _)| !mail.contains_key(domain));
    let asked = mail.iter().map(|(domain, answer)| (domain.clone(), hosts(answer)));
    for (domain, hosts) in websites.chain(asked) {
        let evidence = listed.get(&domain).and_then(|it| it.evidence);
        let is_checked = evidence > Some(Evidence::CollectedList);
        let is_generated = registrable(&domain) != Some(&domain);
        let operators = hosts.iter().filter_map(|host| registrable(host));
        for operator in operators.collect::<BTreeSet<_>>() {
            let brand = domain.split('.').next();
            let found = brands.entry(operator.into()).or_default();
            found.extend(brand.map(String::from));
            let [all, on_list, sure] = counts.entry(operator.into()).or_default();
            *all += 1;
            *on_list += usize::from(evidence.is_some());
            *sure += usize::from(is_checked || is_generated);
        }
    }

    let learned = counts.into_iter().filter(|(operator, [all, on_list, sure])| {
        *all >= FEWEST_DOMAINS
            && on_list * 100 >= all * LISTED_PERCENT
            && sure * 100 >= all * SURE_PERCENT
            && brands[operator].len() > 1
            && !own_operators.contains(operator)
    });
    throwaway.learned.extend(learned.map(|(operator, _)| operator));
    throwaway.learned.extend(SURE_SERVERS.map(String::from));
    Ok(())
}

type Providers = HashMap<String, (Provider, bool)>;

fn providers(sources: &Sources) -> io::Result<(Providers, HashSet<String>)> {
    let mut providers = HashMap::new();
    for (purpose, kind, is_sure) in [
        ("old_mailbox", "mailbox", false),
        ("mailbox", "mailbox", true),
        ("forwarding", "forwarding", true),
    ] {
        for file in files_for(purpose) {
            for domain in domains_in(&fs::read_to_string(sources.path(&file))?) {
                let provider = Provider {
                    domain: domain.clone(),
                    kind: kind.into(),
                    name: String::new(),
                    cost: String::new(),
                };
                providers.insert(domain, (provider, is_sure));
            }
        }
    }

    let described: BTreeMap<String, Described> =
        serde_json::from_reader(sources.reader("mail_services")?)?;
    let mut operators: HashSet<String> = providers.keys().cloned().collect();
    for (name, Described { kind, costs: cost, hosts, mx_hosts }) in described {
        let own = hosts.iter().chain(&mx_hosts).filter_map(|host| registrable(host));
        operators.extend(own.map(String::from));
        for domain in hosts {
            let named = NAMES.iter().find(|(key, _)| *key == domain || *key == name);
            let provider = Provider {
                domain: domain.clone(),
                kind: kind.clone(),
                name: named.map_or(&*name, |(_, clear)| clear).into(),
                cost: cost.clone(),
            };
            providers.insert(domain, (provider, true));
        }
    }
    Ok((providers, operators))
}

/// A provider that no list names has the name of whoever runs its mail server.
fn name_by_server(providers: &mut Providers, mail: &HashMap<String, String>) {
    let named = |domain: &str| {
        let (provider, _) = providers.get(domain)?;
        (!provider.name.is_empty()).then(|| provider.name.clone())
    };
    let nameless = providers.values().filter(|(provider, _)| provider.name.is_empty());
    let found = nameless.filter_map(|(Provider { domain, .. }, _)| {
        let hosts = hosts(mail.get(domain)?);
        let operator = registrable(hosts.first()?)?;
        let is_own = registrable(domain) == Some(operator);
        let name = if is_own { Some(operator.into()) } else { named(operator) };
        Some((domain.clone(), name?))
    });
    for (domain, name) in found.collect::<Vec<_>>() {
        providers.get_mut(&domain).expect("known domain").0.name = name;
    }
}

fn write(
    directory: &Path,
    disposable: &[Disposable],
    providers: &[Provider],
    throwaway: &Throwaway,
) -> io::Result<()> {
    fs::create_dir_all(directory)?;
    let create = |name: &str| File::create(directory.join(name)).map(BufWriter::new);

    let packed =
        GzEncoder::new(create("disposable-domains.csv.gz")?, Compression::best());
    write_rows(packed, disposable)?.finish()?.flush()?;

    let names = |is_wanted: fn(&Disposable) -> bool| -> String {
        let wanted = disposable.iter().filter(|it| is_wanted(it));
        wanted.map(|it| format!("{}\n", it.domain)).collect()
    };
    fs::write(directory.join("disposable-domains.txt"), names(|_| true))?;
    let certain = names(Disposable::is_certain);
    fs::write(directory.join("disposable-domains-strict.txt"), certain)?;

    let mut providers = providers.to_vec();
    providers.sort_by(|one, other| one.domain.cmp(&other.domain));
    write_rows(create("mail-providers.csv")?, &providers)?.flush()?;

    let mut servers: BTreeMap<&str, (&str, usize)> = BTreeMap::new();
    for found in disposable.iter().filter(|it| it.evidence == Evidence::MailServer) {
        let server = servers.entry(&found.mail_server).or_insert((&found.service, 0));
        server.1 += 1;
    }
    let servers = servers.iter().map(|(server, (service, domains))| Server {
        server: server.to_string(),
        service: service.to_string(),
        domains: *domains,
    });
    let servers: Vec<Server> = servers.collect();
    write_rows(create("disposable-mail-servers.csv")?, &servers)?.flush()?;

    let mut domains: BTreeMap<&String, serde_json::Value> = BTreeMap::new();
    domains.extend(providers.iter().map(|it| (&it.domain, json!(it))));
    for found in disposable {
        let mut facts = json!(found);
        facts["kind"] = "disposable".into();
        domains.insert(&found.domain, facts);
    }
    for facts in domains.values_mut().filter_map(|facts| facts.as_object_mut()) {
        facts.retain(|name, value| name != "domain" && value != "");
    }
    let mut store = Writer::create(directory.join("emails.db"))?;
    let domains = domains.into_iter().map(|(domain, facts)| (domain, facts.to_string()));
    store.table("domains", domains)?;
    let known = throwaway.names.iter().chain(&throwaway.addresses);
    let mut known: BTreeMap<&str, &str> =
        known.map(|(server, service)| (server.as_str(), service.as_str())).collect();
    for operator in &throwaway.learned {
        known.entry(operator).or_default();
    }
    store.table("servers", known)?;
    store.finish()
}

fn write_rows<Output: Write>(
    output: Output,
    rows: &[impl Serialize],
) -> io::Result<Output> {
    let mut writer = csv::Writer::from_writer(output);
    for row in rows {
        writer.serialize(row)?;
    }
    writer.into_inner().map_err(|error| error.into_error())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn domains_are_found_in_every_kind_of_list() {
        let text = "# https://github.com/a/b\nA.com\n\"b.org\",\n  - x@c.net\nword\n\
            1.2.3.4\n\"domain\": \"b.org\",\n\"hostname\": \"mx.d.net\"";
        let found = domains_in(text);
        assert_eq!(found, ["a.com", "b.org", "c.net"].map(String::from).into());
    }

    #[test]
    fn the_better_the_evidence_the_more_may_be_listed() {
        for (domain, evidence, is_spared, expected) in [
            ("a.com", Evidence::CollectedList, false, true),
            ("a.com", Evidence::CheckedList, true, false),
            ("a.com", Evidence::CarefulList, true, false),
            ("a.edu.co", Evidence::CarefulList, false, false),
            ("a.edu.co", Evidence::MailServer, true, true),
            ("github.io", Evidence::CheckedList, false, false),
            ("co.id", Evidence::CarefulList, false, false),
            ("go.id", Evidence::MailServer, false, false),
            ("a.go.id.example.com", Evidence::CollectedList, false, true),
        ] {
            assert_eq!(is_disposable(domain, evidence, is_spared), expected, "{domain}");
        }
    }

    #[test]
    fn a_name_below_a_provider_belongs_to_one_person() {
        let provider = Provider {
            domain: "aleeas.com".into(),
            kind: "forwarding".into(),
            name: String::new(),
            cost: String::new(),
        };
        let providers = [("aleeas.com".to_string(), (provider, true))].into();
        assert!(is_below("107.aleeas.com", &providers));
        assert!(!is_below("aleeas.com", &providers));
        assert!(is_personal_mail(&["mx1.simplelogin.co".into()]));
    }

    #[test]
    fn mail_of_companies_is_known_by_its_servers() {
        let is_company = |host: &str| is_company_mail(&[host.into()]);
        assert!(is_company("hdz-hr.mail.protection.outlook.com"));
        assert!(!is_company("mx.outlook.example.com"));
    }

    #[test]
    fn the_day_our_list_began_says_nothing_about_a_domain() {
        let known = |first_seen: &str| Disposable {
            domain: "a.com".into(),
            status: "active".into(),
            evidence: Evidence::CheckedList,
            service: String::new(),
            mail_server: String::new(),
            lists: 1,
            first_seen: first_seen.into(),
        };
        let listed = "2014-09-02".to_string();
        let today = "2027-01-02";
        assert_eq!(first_seen(Some(&listed), Some(&known(LIST_BEGAN)), today), listed);
        assert_eq!(first_seen(None, Some(&known(LIST_BEGAN)), today), "");
        assert_eq!(first_seen(None, Some(&known("")), today), "");
        assert_eq!(first_seen(None, Some(&known("2027-01-01")), today), "2027-01-01");
        assert_eq!(first_seen(None, None, today), today);
    }

    #[test]
    fn a_status_says_where_mail_goes() {
        for (answer, is_throwaway, expected) in [
            ("10 mx.a.com", true, "active"),
            ("10 mx.a.com", false, "other_mail_server"),
            ("0 .", false, "no_mail_server"),
            ("", false, "no_mail_server"),
            (GONE, false, "gone"),
            (UNANSWERED, false, "unknown"),
        ] {
            assert_eq!(status(answer, is_throwaway), expected, "{answer}");
        }
    }

    #[test]
    fn a_service_is_known_by_name_and_by_its_own_address() {
        let text = "# x\n\n- service: One\n  servers:\n    - MX.one.com\n\
            - service: Two\n  servers:\n    - two.com\n  by_address: false\n";
        assert_eq!(
            throwaway_servers(text),
            [
                ("mx.one.com".into(), "One".into(), true),
                ("two.com".into(), "Two".into(), false)
            ]
        );
        let throwaway = Throwaway {
            names: [("mx.one.com".into(), "One".into())].into(),
            learned: ["three.net".into()].into(),
            addresses: [("192.0.2.1".into(), "One".into())].into(),
        };
        let addresses = "192.0.2.9,192.0.2.1".to_string();
        assert_eq!(throwaway.service("mx.one.com", None), Some("One"));
        assert_eq!(throwaway.service("mail.a.com", Some(&addresses)), Some("One"));
        assert_eq!(throwaway.service("mx4.three.net", None), Some(""));
        assert_eq!(throwaway.service("mail.a.com", None), None);
    }

    #[test]
    fn a_nameless_provider_is_named_by_its_mail_server() {
        let provider = |domain: &str, name: &str| {
            let provider = Provider {
                domain: domain.into(),
                kind: "mailbox".into(),
                name: name.into(),
                cost: String::new(),
            };
            (domain.to_string(), (provider, true))
        };
        let mut providers = Providers::from([
            provider("gmx.net", "GMX"),
            provider("old.de", ""),
            provider("own.com", ""),
            provider("rented.com", ""),
            provider("silent.com", ""),
        ]);
        let mail = HashMap::from([
            ("old.de".into(), "10 mx00.gmx.net.".into()),
            ("own.com".into(), "10 mx.own.com.".into()),
            ("rented.com".into(), "10 mx.nobody.com.".into()),
        ]);
        name_by_server(&mut providers, &mail);
        for (domain, name) in [
            ("old.de", "GMX"),
            ("own.com", "own.com"),
            ("rented.com", ""),
            ("silent.com", ""),
        ] {
            assert_eq!(providers[domain].0.name, name, "{domain}");
        }
    }

    #[test]
    fn every_source_has_a_use() {
        let uses =
            ["careful", "checked", "collected", "mailbox", "old_mailbox", "forwarding"];
        assert!(uses.iter().all(|purpose| !files_for(purpose).is_empty()));
        assert_eq!(files_for("provider"), ["mail_services"]);
        assert_eq!(files_for("servers"), ["throwaway_mail_servers"]);
    }
}
