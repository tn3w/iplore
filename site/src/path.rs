use std::collections::{BTreeMap, VecDeque};

use serde_json::{Value, json};
use store::Store;

use crate::{Data, Failure, UNKNOWN, atlas, current, explore::Thing, items, link};

const MOST_CLIMBED: usize = 300;
const LONGEST_CLIMB: usize = 5;
const ONLY_TWO: Failure = Failure::invalid("not_two_things", "name exactly two things");

type Climb = BTreeMap<String, (usize, Option<String>)>;

pub fn find(data: &Data, things: &[String]) -> Result<Value, Failure> {
    let store = current(&data.atlas)?;
    let [from, to] = things else {
        return Err(ONLY_TWO);
    };
    let [from, to] = [network_of(data, &store, from)?, network_of(data, &store, to)?];
    let (up, down) = (climb(&store, &from), climb(&store, &to));
    let hops = shortest(&up, &down, |asn| neighbours(&store, asn, "peers"));
    let hops = hops.ok_or(UNKNOWN)?;
    let hops = hops.into_iter().map(|(asn, relation)| {
        json!({ "network": described(&store, &asn), "relation": relation })
    });
    Ok(json!({
        "from": described(&store, &from),
        "to": described(&store, &to),
        "hops": hops.collect::<Vec<_>>(),
    }))
}

fn network_of(data: &Data, store: &Store, text: &str) -> Result<String, Failure> {
    let thing = Thing::find(store, text).ok_or(UNKNOWN)?;
    if thing.kind == "asn" {
        return Ok(thing.id);
    }
    let kind = thing.kind.clone();
    let found = thing.describe(data)?;
    let network = match &kind[..] {
        "ip" | "network" => found.pointer("/routes/0/origins/0/network"),
        "domain" => found.pointer("/lists/addresses/items/0/network"),
        _ => found.pointer("/lists/asns/items/0"),
    };
    network.and_then(|network| Some(network["id"].as_str()?.into())).ok_or(UNKNOWN)
}

fn neighbours(store: &Store, asn: &str, list: &str) -> Vec<String> {
    let pages = (0..).map_while(|page| atlas::list(store, "asn", asn, list, page));
    let pages = pages.filter_map(|page| serde_json::from_str::<Value>(&page).ok());
    let ids = pages.flat_map(|page| {
        let ids = items(&page["items"]).filter_map(|it| it["id"].as_str());
        ids.map(String::from).collect::<Vec<_>>()
    });
    ids.collect()
}

fn climb(store: &Store, start: &str) -> Climb {
    let mut found = Climb::from([(start.to_string(), (0, None))]);
    let mut waiting = VecDeque::from([(start.to_string(), 0)]);
    while let Some((asn, steps)) = waiting.pop_front() {
        if steps == LONGEST_CLIMB || found.len() >= MOST_CLIMBED {
            break;
        }
        for provider in neighbours(store, &asn, "upstreams") {
            if !found.contains_key(&provider) {
                found.insert(provider.clone(), (steps + 1, Some(asn.clone())));
                waiting.push_back((provider, steps + 1));
            }
        }
    }
    found
}

fn shortest(
    up: &Climb,
    down: &Climb,
    peers: impl Fn(&str) -> Vec<String>,
) -> Option<Vec<(String, Option<&'static str>)>> {
    let common = up.iter().filter_map(|(asn, (steps, _))| {
        Some((steps + down.get(asn)?.0, asn.clone(), asn.clone()))
    });
    let mut best = common.min();
    let mut climbed: Vec<(&String, usize)> =
        up.iter().map(|(asn, (steps, _))| (asn, *steps)).collect();
    climbed.sort_by_key(|(_, steps)| *steps);
    for (asn, steps) in climbed {
        if best.as_ref().is_some_and(|(length, _, _)| steps + 1 >= *length) {
            break;
        }
        let met = peers(asn)
            .into_iter()
            .filter_map(|peer| Some((steps + 1 + down.get(&peer)?.0, asn.clone(), peer)));
        best = best.into_iter().chain(met).min_by_key(|(length, _, _)| *length);
    }

    let (_, last_up, first_down) = best?;
    let mut hops: Vec<(String, Option<&str>)> =
        way_down(up, &last_up).into_iter().map(|asn| (asn, Some("provider"))).collect();
    hops.reverse();
    hops[0].1 = None;
    let is_peering = last_up != first_down;
    let way_down = way_down(down, &first_down).into_iter().enumerate();
    hops.extend(way_down.skip(usize::from(!is_peering)).map(|(position, asn)| {
        (asn, Some(if position == 0 { "peer" } else { "customer" }))
    }));
    Some(hops)
}

fn way_down(climb: &Climb, from: &str) -> Vec<String> {
    let next = |asn: &String| climb.get(asn)?.1.clone();
    std::iter::successors(Some(from.to_string()), next).collect()
}

fn described(store: &Store, asn: &str) -> Value {
    let found = atlas::entity(store, "asn", asn).unwrap_or_default();
    let found: Value = serde_json::from_str(&found).unwrap_or_default();
    let mut described = link("asn", asn);
    for field in ["name", "country"] {
        if found["facts"][field].is_string() {
            described[field] = found["facts"][field].clone();
        }
    }
    described
}

#[cfg(test)]
mod tests {
    use super::*;

    fn climbed(steps: &[(&str, usize, Option<&str>)]) -> Climb {
        let steps = steps.iter().map(|(asn, steps, previous)| {
            (asn.to_string(), (*steps, previous.map(String::from)))
        });
        steps.collect()
    }

    fn hops(
        up: &Climb,
        down: &Climb,
        peers: &[&str],
    ) -> Vec<(String, Option<&'static str>)> {
        let peers = |asn: &str| match asn {
            "2" => peers.iter().map(|peer| peer.to_string()).collect(),
            _ => Vec::new(),
        };
        shortest(up, down, peers).unwrap_or_default()
    }

    #[test]
    fn ways_go_up_across_and_down() {
        let up = climbed(&[("1", 0, None), ("2", 1, Some("1")), ("3", 2, Some("2"))]);
        let down = climbed(&[("9", 0, None), ("8", 1, Some("9")), ("3", 2, Some("8"))]);
        let expected = |hops: &[(&str, Option<&'static str>)]| -> Vec<_> {
            hops.iter().map(|(asn, relation)| (asn.to_string(), *relation)).collect()
        };
        let (provider, peer, customer) =
            (Some("provider"), Some("peer"), Some("customer"));
        assert_eq!(
            hops(&up, &down, &[]),
            expected(&[
                ("1", None),
                ("2", provider),
                ("3", provider),
                ("8", customer),
                ("9", customer)
            ])
        );
        assert_eq!(
            hops(&up, &down, &["8"]),
            expected(&[("1", None), ("2", provider), ("8", peer), ("9", customer)])
        );
        assert_eq!(hops(&up, &up, &[]), expected(&[("1", None)]));
        assert!(hops(&up, &climbed(&[("9", 0, None)]), &[]).is_empty());
    }
}
