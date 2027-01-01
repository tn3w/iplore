// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

use std::collections::BTreeMap;

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value};

pub use crate::Special;
use crate::{Abuse, Network, Place};

macro_rules! answers {
    ($($name:ident { $($(#[$rename:meta])? $field:ident: $kind:ty),* $(,)? })*) => {
        $(
            #[derive(Serialize, Deserialize, Default, Debug, Clone, PartialEq)]
            #[serde(default)]
            #[non_exhaustive]
            pub struct $name {
                $(
                    $(#[$rename])?
                    #[serde(deserialize_with = "known")]
                    pub $field: $kind
                ),*
            }
        )*
    };
}

/// Any field can be null, which is then empty or zero if it is no [`Option`].
fn known<'de, D: Deserializer<'de>, T: Deserialize<'de> + Default>(
    input: D,
) -> Result<T, D::Error> {
    Ok(Option::deserialize(input)?.unwrap_or_default())
}

answers! {
    Lookup {
        ip: String,
        place: Option<Place>,
        network: Option<Network>,
        abuse: Option<Abuse>,
        ptr: Option<Vec<String>>,
        special: Option<Special>,
        address_risk: Option<f64>,
        network_risk: Option<f64>,
    }

    Link {
        kind: String,
        id: String,
        name: Option<String>,
        country: Option<String>,
        count: Option<u64>,
        rank: Option<u64>,
        cone: Option<u64>,
        rpki: Option<String>,
        purpose: Option<String>,
        handle: Option<String>,
        region: Option<String>,
        distance_km: Option<u64>,
        date: Option<String>,
        from: Option<String>,
        to: Option<String>,
        country_share_percent: Option<f64>,
        is_exit: Option<bool>,
        bytes_per_second: Option<u64>,
        address: Option<String>,
        network: Option<Box<Link>>,
        position: Vec<f64>,
    }

    LinkList {
        total: u64,
        listed: Option<u64>,
        items: Vec<Link>,
    }

    ListPage {
        total: u64,
        unknown: Vec<String>,
        listed: Option<u64>,
        page: u64,
        pages: u64,
        next: Option<String>,
        items: Vec<Link>,
    }

    Page {
        kind: String,
        id: String,
        summary: Option<String>,
        facts: Map<String, Value>,
        lists: BTreeMap<String, LinkList>,
    }

    BatchEntry {
        query: String,
        kind: Option<String>,
        id: Option<String>,
        error: Option<String>,
        message: Option<String>,
        facts: Option<Map<String, Value>>,
    }

    SharedThing {
        kind: String,
        id: String,
        name: Option<String>,
        country: Option<String>,
        shared_by: Vec<SharedBy>,
        used_by: Option<u64>,
        strength: String,
    }

    SharedBy {
        thing: u64,
        found_in: Vec<String>,
    }

    Shared {
        things: Vec<Link>,
        unknown: Vec<String>,
        total: u64,
        items: Vec<SharedThing>,
    }

    Hop {
        network: Link,
        relation: Option<String>,
    }

    NetworkPath {
        from: Link,
        to: Link,
        hops: Vec<Hop>,
    }

    Group {
        kind: Option<String>,
        id: String,
        name: Option<String>,
        addresses: u64,
        mentions: Option<u64>,
    }

    KnownAddress {
        kind: String,
        id: String,
        mentions: Option<u64>,
        risk: Option<f64>,
        asn: Option<u64>,
        company: Option<String>,
        country: Option<String>,
        anonymizer: Option<String>,
        threat: Option<String>,
    }

    Summary {
        addresses: u64,
        mentions: u64,
        left_out: u64,
        special: u64,
        anycast: u64,
        risky: u64,
        countries: Vec<Group>,
        networks: Vec<Group>,
        user_types: Vec<Group>,
        services: Vec<Group>,
        threats: Vec<Group>,
        providers: Vec<Group>,
        riskiest: Vec<KnownAddress>,
        most_mentioned: Vec<KnownAddress>,
    }

    NetworkContents {
        addresses: u64,
        special: u64,
        risky: u64,
        user_types: Vec<Group>,
        services: Vec<Group>,
        threats: Vec<Group>,
        providers: Vec<Group>,
        riskiest: Vec<KnownAddress>,
    }

    Contact {
        name: String,
        url: Option<String>,
        email: Option<String>,
        note: Option<String>,
        roles: Vec<String>,
        country: Option<String>,
        is_filled: Option<bool>,
        is_standard_address: Option<bool>,
        is_related: Option<bool>,
        is_important: Option<bool>,
        is_unknown: Option<bool>,
    }

    Report {
        address: String,
        host: String,
        domain: Option<String>,
        addresses: Vec<Link>,
        providers: Vec<Contact>,
        blocklists: Vec<Contact>,
        authorities: Vec<Contact>,
        detection: Option<Detection>,
    }

    Filter {
        name: String,
        is_blocked: bool,
    }

    Detection {
        host: String,
        blocked: u64,
        checked: u64,
        filters: Vec<Filter>,
    }

    Blocklist {
        name: String,
        is_listed: bool,
    }

    Listings {
        address: String,
        listed: u64,
        checked: u64,
        blocklists: Vec<Blocklist>,
    }

    SimilarDomain {
        kind: String,
        id: String,
        change: String,
        rank: Option<u64>,
        network: Option<Link>,
        has_mail: bool,
        is_same_operator: bool,
    }

    SimilarDomains {
        kind: String,
        id: String,
        checked: u64,
        total: u64,
        items: Vec<SimilarDomain>,
    }

    Check {
        id: String,
        result: String,
        found: Option<String>,
        advice: Option<String>,
    }

    DomainCheck {
        kind: String,
        id: String,
        passed: u64,
        checked: u64,
        checks: Vec<Check>,
    }

    EmailDomain {
        id: String,
        r#type: String,
        is_disposable: bool,
        evidence: Option<String>,
        status: Option<String>,
        service: Option<String>,
        mail_server: Option<String>,
        lists: Option<u64>,
        first_seen: Option<String>,
        listed_as: Option<String>,
        name: Option<String>,
        cost: Option<String>,
        query: Option<String>,
        error: Option<String>,
        message: Option<String>,
    }

    EmailCheck {
        #[serde(flatten)]
        domain: EmailDomain,
        kind: String,
        can_receive_mail: Option<bool>,
        exists: Option<bool>,
        mail_servers: Vec<MailServer>,
        spf: Option<MailPolicy>,
        dmarc: Option<MailPolicy>,
        unanswered: Vec<String>,
        summary: String,
    }

    MailServer {
        host: String,
        operator: Option<Link>,
    }

    MailPolicy {
        result: String,
        found: Option<String>,
    }

    DnsRecord {
        #[serde(rename = "type")]
        kind: String,
        value: String,
        ttl: u64,
    }

    DnsRecords {
        host: String,
        is_signed: bool,
        records: Vec<DnsRecord>,
    }

    Registration {
        registrar: Option<String>,
        registrar_id: Option<String>,
        registrar_url: Option<String>,
        holder: Option<String>,
        abuse_email: Option<String>,
        abuse_phone: Option<String>,
        registered: Option<String>,
        changed: Option<String>,
        expires: Option<String>,
        age_days: Option<u64>,
        expires_in_days: Option<i64>,
        is_new: Option<bool>,
        status: Option<Vec<String>>,
        name_servers: Option<Vec<String>>,
        is_signed: Option<bool>,
    }

    Origin {
        network: Link,
        rpki: String,
        visibility: u64,
    }

    RouteSummary {
        anycast_addresses: u64,
        risky_addresses: u64,
        user_types: BTreeMap<String, u64>,
        services: BTreeMap<String, u64>,
        threats: BTreeMap<String, u64>,
    }

    Route {
        prefix: String,
        first: String,
        addresses: u64,
        named_addresses: u64,
        origins: Vec<Origin>,
        summary: Option<RouteSummary>,
        cities: Vec<Link>,
        reverse_domains: Vec<Link>,
        websites: Option<LinkList>,
    }

    Routes {
        total: u64,
        items: Vec<Route>,
    }

    RegisteredRange {
        range: String,
        company: Option<Link>,
        country: Option<String>,
        registry: Option<String>,
        status: Option<String>,
        created: Option<String>,
    }

    RegisteredRanges {
        total: u64,
        items: Vec<RegisteredRange>,
    }

    Transfer {
        date: Option<String>,
        from: Option<String>,
        to: Option<String>,
        from_registry: Option<String>,
        to_registry: Option<String>,
        is_merger: Option<bool>,
    }

    TransferredRange {
        range: String,
        facts: Vec<Transfer>,
    }

    TransferredRanges {
        total: u64,
        items: Vec<TransferredRange>,
    }

    Cloud {
        provider: Option<String>,
        region: Option<String>,
        services: Vec<String>,
    }

    CloudRange {
        range: String,
        facts: Vec<Cloud>,
    }

    CloudRanges {
        total: u64,
        items: Vec<CloudRange>,
    }

    Relay {
        fingerprint: Option<String>,
        nickname: Option<String>,
        platform: Option<String>,
        flags: Vec<String>,
        first_seen: Option<String>,
        bytes_per_second: Option<u64>,
        is_exit: Option<bool>,
        is_guard: Option<bool>,
    }

    RelayRange {
        range: String,
        facts: Vec<Relay>,
    }

    RelayRanges {
        total: u64,
        items: Vec<RelayRange>,
    }

    Observation {
        role: Option<String>,
        categories: Vec<String>,
        first_seen: Option<u64>,
        last_seen: Option<u64>,
        requests: Option<u64>,
        robots_txt: Option<bool>,
        score: Option<i64>,
        user_agents: Vec<String>,
    }

    ObservedRange {
        range: String,
        facts: Vec<Observation>,
    }

    ObservedRanges {
        total: u64,
        items: Vec<ObservedRange>,
    }

    ServerHost {
        host: String,
        name_server_for: Option<u64>,
        mail_server_for: Option<u64>,
    }

    Server {
        host_count: Option<u64>,
        name_server_for: Option<u64>,
        mail_server_for: Option<u64>,
        hosts: Vec<ServerHost>,
    }

    AddressPage {
        kind: String,
        id: String,
        ip: String,
        summary: Option<String>,
        place: Option<Place>,
        network: Option<Network>,
        abuse: Option<Abuse>,
        ptr: Option<Vec<String>>,
        special: Option<Special>,
        address_risk: Option<f64>,
        network_risk: Option<f64>,
        categories: Vec<String>,
        routes: Vec<Route>,
        registered: Vec<RegisteredRange>,
        transfers: Vec<TransferredRange>,
        clouds: Vec<CloudRange>,
        relays: Vec<RelayRange>,
        observed: Vec<ObservedRange>,
        server: Option<Server>,
        websites: Option<LinkList>,
        nearby_websites: Option<LinkList>,
    }

    NetworkPage {
        kind: String,
        id: String,
        summary: Option<String>,
        prefix: String,
        last: String,
        addresses: Option<u64>,
        routes: Vec<Route>,
        more_specific: Routes,
        registered: Vec<RegisteredRange>,
        registered_inside: RegisteredRanges,
        transfers: Vec<TransferredRange>,
        transfers_inside: TransferredRanges,
        clouds: Vec<CloudRange>,
        clouds_inside: CloudRanges,
        relays: RelayRanges,
        observed: ObservedRanges,
        websites: LinkList,
        first_address: Lookup,
        names: Vec<(String, String)>,
        contents: Option<NetworkContents>,
    }

    Accuracy {
        tested_ranges: u64,
        right_country_percent: Option<f64>,
        right_city_percent: Option<f64>,
        within_50_km_percent: Option<f64>,
        with_coordinates_percent: Option<f64>,
        within_accuracy_percent: Option<f64>,
        median_error_km: Option<f64>,
        error_km_of_90_percent: Option<f64>,
    }

    Download {
        name: String,
        description: String,
        url: String,
        bytes: u64,
        modified: u64,
        sha256: Option<String>,
    }

    Source {
        name: String,
        license: String,
        license_url: String,
        commercial_use: String,
        terms: Option<String>,
        published: Option<String>,
        fetched: Option<String>,
    }

    Sources {
        built: String,
        accuracy: Option<Map<String, Value>>,
        sources: Vec<Source>,
    }
}
