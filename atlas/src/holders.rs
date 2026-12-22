use std::{collections::HashMap, fs, io};

use serde::Serialize;

use crate::sources::Sources;

const FOLDER: &str = "holders";

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Holder {
    pub name: String,
    pub first_seen: String,
    pub last_seen: String,
}

#[derive(Default)]
struct History {
    periods: Vec<Period>,
}

struct Period {
    company: String,
    holder: Holder,
    snapshots: u32,
}

impl Sources {
    pub fn holders(&self) -> io::Result<HashMap<u32, Vec<Holder>>> {
        let files = fs::read_dir(self.path(FOLDER))?;
        let files =
            files.map(|file| Ok(file?.file_name().to_string_lossy().into_owned()));
        let mut files: Vec<String> = files.collect::<io::Result<_>>()?;
        files.sort();

        let mut histories: HashMap<u32, History> = HashMap::new();
        for file in files.iter().filter(|file| file.ends_with(".gz")) {
            let date = [&file[..4], &file[4..6], &file[6..8]].join("-");
            let snapshot = self.registrants(&format!("{FOLDER}/{file}"))?;
            for (asn, company) in snapshot.networks {
                if let Some(name) = snapshot.names.get(&company) {
                    histories.entry(asn).or_default().add(company, name, &date);
                }
            }
        }
        let holders =
            histories.into_iter().map(|(asn, history)| (asn, history.holders()));
        Ok(holders.filter(|(_, holders)| holders.len() > 1).collect())
    }

    fn registrants(&self, file: &str) -> io::Result<Registrants> {
        let mut found = Registrants::default();
        let mut is_network = false;
        for line in self.lines(file)? {
            if let Some(format) = line.strip_prefix("# format:") {
                is_network = format.starts_with("aut|");
                continue;
            }
            let fields: Vec<&str> = line.split('|').collect();
            match fields[..] {
                [asn, _, _, company, ..] if is_network && !company.starts_with('@') => {
                    found
                        .networks
                        .extend(asn.parse().ok().map(|asn| (asn, company.into())));
                }
                [company, _, name, ..] if !is_network => {
                    found.names.insert(company.into(), name.into());
                }
                _ => {}
            }
        }
        Ok(found)
    }
}

#[derive(Default)]
struct Registrants {
    names: HashMap<String, String>,
    networks: Vec<(u32, String)>,
}

fn key(name: &str) -> String {
    name.to_lowercase().chars().filter(|letter| letter.is_alphanumeric()).collect()
}

impl History {
    fn add(&mut self, company: String, name: &str, date: &str) {
        if let Some(last) = self.periods.last_mut()
            && (last.company == company || key(&last.holder.name) == key(name))
        {
            last.company = company;
            last.holder.name = name.into();
            last.holder.last_seen = date.into();
            last.snapshots += 1;
            return;
        }
        let holder =
            Holder { name: name.into(), first_seen: date.into(), last_seen: date.into() };
        self.periods.push(Period { company, holder, snapshots: 1 });
    }

    fn holders(self) -> Vec<Holder> {
        const CONFIRMED: u32 = 2;
        let mut holders: Vec<Holder> = Vec::new();
        for period in self.periods {
            if period.snapshots < CONFIRMED {
                continue;
            }
            match holders.last_mut() {
                Some(last) if key(&last.name) == key(&period.holder.name) => {
                    last.name = period.holder.name;
                    last.last_seen = period.holder.last_seen;
                }
                _ => holders.push(period.holder),
            }
        }
        holders
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_holder_counts_once_seen_in_two_snapshots() {
        let mut history = History::default();
        for (company, name, date) in [
            ("A", "Alpha Net", "2010-01-01"),
            ("A", "Alpha Net", "2010-04-01"),
            ("X", "Mistake", "2010-07-01"),
            ("A", "Alpha Net", "2010-10-01"),
            ("A", "Alpha Net", "2011-01-01"),
            ("A2", "ALPHA-NET", "2011-04-01"),
            ("B", "Beta", "2011-07-01"),
            ("B", "Beta", "2011-10-01"),
        ] {
            history.add(company.into(), name, date);
        }
        let holders = history.holders();
        let found: Vec<[&str; 3]> = holders
            .iter()
            .map(|it| [&it.name[..], &it.first_seen, &it.last_seen])
            .collect();
        let alpha = ["ALPHA-NET", "2010-01-01", "2011-04-01"];
        assert_eq!(found, [alpha, ["Beta", "2011-07-01", "2011-10-01"]]);
    }
}
