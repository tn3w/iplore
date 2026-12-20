use std::{
    collections::{HashMap, HashSet},
    io,
};

use serde_json::{Value, json};

use crate::{
    output::Link,
    sources::{Object, Sources},
    space::{Prefix, address},
};

const ROUTE_OBJECTS: [&str; 8] = [
    "routes-ripe-v4.gz",
    "routes-ripe-v6.gz",
    "routes-apnic-v4.gz",
    "routes-apnic-v6.gz",
    "routes-arin.gz",
    "routes-lacnic.gz",
    "routes-radb.gz",
    "afrinic.db.gz",
];
const SEEN_BY_AT_LEAST: u32 = 10;

pub struct Routes {
    pub origins: HashMap<Prefix, Vec<(u32, u32)>>,
    permits: HashMap<Prefix, Vec<(u32, u8)>>,
    documented: HashMap<Prefix, HashSet<u32>>,
    observers: u32,
}

impl Routes {
    pub fn load(sources: &Sources) -> io::Result<Self> {
        let mut origins: HashMap<Prefix, Vec<(u32, u32)>> = HashMap::new();
        for file in ["ris-v4.gz", "ris-v6.gz"] {
            for line in sources.lines(file)? {
                let Some((prefix, origin)) = announcement(&line) else {
                    continue;
                };
                origins.entry(prefix).or_default().push(origin);
            }
        }
        for origins in origins.values_mut() {
            origins.sort_by_key(|&(asn, seen)| (std::cmp::Reverse(seen), asn));
        }

        let mut permits: HashMap<Prefix, Vec<(u32, u8)>> = HashMap::new();
        for line in sources.lines("vrps.csv")?.skip(1) {
            if let Some((prefix, permit)) = permit(&line) {
                permits.entry(prefix).or_default().push(permit);
            }
        }
        let mut documented: HashMap<Prefix, HashSet<u32>> = HashMap::new();
        for file in ROUTE_OBJECTS {
            sources.objects(file, |object| {
                let found = route_object(&object);
                let found = found.filter(|(prefix, _)| origins.contains_key(prefix));
                if let Some((prefix, asn)) = found {
                    documented.entry(prefix).or_default().insert(asn);
                }
            })?;
        }
        let observers = origins.values().flatten().map(|&(_, seen)| seen).max();
        Ok(Self { origins, permits, documented, observers: observers.unwrap_or(1) })
    }

    pub fn origin(&self, number: u128) -> Option<u32> {
        self.route(number).map(|(_, asn)| asn)
    }

    pub fn route(&self, number: u128) -> Option<(Prefix, u32)> {
        let most_specific = if crate::space::is_v4(number) { 120 } else { 48 };
        Prefix::around(number, most_specific).covering().find_map(|prefix| {
            self.origins.get(&prefix).map(|origins| (prefix, origins[0].0))
        })
    }

    pub fn rpki(&self, prefix: Prefix, asn: u32) -> &'static str {
        let permits =
            prefix.covering().filter_map(|covering| self.permits.get(&covering));
        let mut permits = permits.flatten().peekable();
        if permits.peek().is_none() {
            return "unknown";
        }
        let is_valid = permits
            .any(|&(permitted, longest)| permitted == asn && prefix.length <= longest);
        if is_valid { "valid" } else { "invalid" }
    }

    pub fn irr(&self, prefix: Prefix, asn: u32) -> &'static str {
        match self.documented.get(&prefix) {
            None => "unknown",
            Some(origins) if origins.contains(&asn) => "valid",
            Some(_) => "invalid",
        }
    }

    pub fn describe(&self, prefix: Prefix, link: impl Fn(u32) -> Link) -> Value {
        let origins = self.origins[&prefix].iter().map(|&(asn, seen)| {
            json!({
                "network": link(asn),
                "rpki": self.rpki(prefix, asn),
                "irr": self.irr(prefix, asn),
                "visibility": seen * 100 / self.observers,
            })
        });
        json!({
            "prefix": prefix.to_string(),
            "first": address(prefix.start).to_string(),
            "addresses": prefix.addresses(),
            "origins": origins.collect::<Vec<_>>(),
        })
    }
}

fn announcement(line: &str) -> Option<(Prefix, (u32, u32))> {
    let mut fields = line.split('\t');
    let asn = fields.next()?.parse().ok()?;
    let prefix = Prefix::parse(fields.next()?)?;
    let seen = fields.next()?.parse().ok()?;
    let lengths = if prefix.is_v4() { 104..=120 } else { 16..=48 };
    let is_kept = seen >= SEEN_BY_AT_LEAST && lengths.contains(&prefix.length);
    is_kept.then_some((prefix, (asn, seen)))
}

fn route_object(object: &Object) -> Option<(Prefix, u32)> {
    let ("route" | "route6", prefix) = object.first()? else {
        return None;
    };
    let origin = object.get("origin").get(2..)?.trim().parse().ok()?;
    Some((Prefix::parse(prefix)?, origin))
}

fn permit(line: &str) -> Option<(Prefix, (u32, u8))> {
    let mut fields = line.split(',');
    let asn = fields.next()?.strip_prefix("AS")?.parse().ok()?;
    let prefix = Prefix::parse(fields.next()?)?;
    let longest: u8 = fields.next()?.parse().ok()?;
    let longest = if prefix.is_v4() { longest.checked_add(96)? } else { longest };
    Some((prefix, (asn, longest)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn routes_are_checked_against_every_covering_permit() {
        let prefix = |text| Prefix::parse(text).unwrap();
        let (_, permitted) = permit("AS1,10.0.0.0/8,16,arin,0").unwrap();
        let routes = Routes {
            origins: HashMap::from([(prefix("10.1.0.0/16"), vec![(1, 300)])]),
            permits: HashMap::from([(prefix("10.0.0.0/8"), vec![permitted])]),
            documented: HashMap::from([(prefix("10.1.0.0/16"), HashSet::from([2]))]),
            observers: 300,
        };
        assert_eq!(routes.irr(prefix("10.1.0.0/16"), 1), "invalid");
        assert_eq!(routes.irr(prefix("10.1.0.0/16"), 2), "valid");
        assert_eq!(routes.irr(prefix("11.0.0.0/8"), 2), "unknown");
        assert_eq!(routes.rpki(prefix("10.1.0.0/16"), 1), "valid");
        assert_eq!(routes.rpki(prefix("10.1.1.0/24"), 1), "invalid");
        assert_eq!(routes.rpki(prefix("10.1.0.0/16"), 2), "invalid");
        assert_eq!(routes.rpki(prefix("11.0.0.0/8"), 1), "unknown");
        let inside = crate::space::number("10.1.200.9".parse().unwrap());
        assert_eq!(routes.origin(inside), Some(1));
    }
}
