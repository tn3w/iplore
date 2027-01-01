// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

use std::{collections::HashMap, io};

use serde_json::{Value, json};

use crate::{
    output::Link,
    sources::Sources,
    space::{Prefix, address},
};

pub struct Routes {
    pub origins: HashMap<Prefix, Vec<(u32, u32)>>,
    permits: HashMap<Prefix, Vec<(u32, u8)>>,
    observers: [u32; 2],
}

impl Routes {
    pub fn load(sources: &Sources) -> io::Result<Self> {
        let mut origins: HashMap<Prefix, Vec<(u32, u32)>> = HashMap::new();
        let mut observers = [1; 2];
        for (file, observers) in ["routes_v4", "routes_v6"].iter().zip(&mut observers) {
            for (prefix, found) in sources.lines(file)?.filter_map(|it| announcement(&it))
            {
                let seen: u32 = found.iter().map(|(_, seen)| seen).sum();
                *observers = seen.max(*observers);
                origins.insert(prefix, found);
            }
        }

        let mut permits: HashMap<Prefix, Vec<(u32, u8)>> = HashMap::new();
        for line in sources.lines("vrps.csv")?.skip(1) {
            if let Some((prefix, permit)) = permit(&line) {
                permits.entry(prefix).or_default().push(permit);
            }
        }
        Ok(Self { origins, permits, observers })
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

    pub fn describe(&self, prefix: Prefix, link: impl Fn(u32) -> Link) -> Value {
        let observers = self.observers[usize::from(!prefix.is_v4())];
        let origins = self.origins[&prefix].iter().map(|&(asn, seen)| {
            json!({
                "network": link(asn),
                "rpki": self.rpki(prefix, asn),
                "visibility": seen * 100 / observers,
            })
        });
        json!({
            "prefix": prefix.to_string(),
            "first": address(prefix.start).to_string(),
            "addresses": prefix.is_v4().then(|| prefix.addresses()),
            "origins": origins.collect::<Vec<_>>(),
        })
    }
}

fn announcement(line: &str) -> Option<(Prefix, Vec<(u32, u32)>)> {
    let fields: Vec<&str> = line.split('\t').collect();
    let [address, length, origins @ ..] = &fields[..] else {
        return None;
    };
    let prefix = Prefix::parse(&format!("{address}/{length}"))?;
    let lengths = if prefix.is_v4() { 104..=120 } else { 16..=48 };
    let origins = origins.as_chunks().0.iter();
    let origins =
        origins.map(|[asn, seen]| Some((asn.parse().ok()?, seen.parse().ok()?)));
    lengths.contains(&prefix.length).then_some((prefix, origins.collect::<Option<_>>()?))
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
            observers: [300; 2],
        };
        let origins = vec![(1, 300), (2, 5)];
        let read = announcement("10.1.0.0\t16\t1\t300\t2\t5");
        assert_eq!(read, Some((prefix("10.1.0.0/16"), origins)));
        assert_eq!(announcement("10.1.0.128\t25\t1\t300"), None);
        assert_eq!(routes.rpki(prefix("10.1.0.0/16"), 1), "valid");
        assert_eq!(routes.rpki(prefix("10.1.1.0/24"), 1), "invalid");
        assert_eq!(routes.rpki(prefix("10.1.0.0/16"), 2), "invalid");
        assert_eq!(routes.rpki(prefix("11.0.0.0/8"), 1), "unknown");
        let inside = crate::space::number("10.1.200.9".parse().unwrap());
        assert_eq!(routes.origin(inside), Some(1));
    }
}
