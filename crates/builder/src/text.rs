// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

use std::collections::{HashMap, HashSet};

use regex::RegexSet;
use serde::Deserialize;

use crate::load_json;

const MAX_TEXT_CHARS: usize = 128;

#[derive(Deserialize)]
pub struct Patterns {
    pub address: String,
    pub asn: String,
    pub whois_geofeed_url: String,
    pub geofeed_line: String,
    pub geofeed_reference: String,
}

#[derive(Deserialize)]
struct TextRules {
    folding: HashMap<String, String>,
    needle_minimum_length: usize,
    placeholders: HashSet<String>,
    placeholder_domains: HashSet<String>,
    corrections: HashMap<String, String>,
    junk_markers: Vec<String>,
    question_mark_share: f64,
    street_words: HashSet<String>,
    street_leaders: Vec<String>,
    #[serde(default)]
    postal_addresses: Vec<String>,
    patterns: Patterns,
}

pub struct Text {
    rules: TextRules,
    folding: HashMap<char, String>,
    postal_addresses: RegexSet,
}

impl Text {
    pub fn load() -> Text {
        Self::new(load_json("text.json"))
    }

    #[cfg(test)]
    pub fn from_rules(rules: &str) -> Text {
        Self::new(serde_json::from_str(rules).expect("text rules"))
    }

    fn new(rules: TextRules) -> Text {
        let mut folding = HashMap::new();
        for (replacement, characters) in &rules.folding {
            for character in characters.chars() {
                folding.insert(character, replacement.clone());
                let upper = character.to_uppercase();
                if upper.len() == 1 {
                    folding.extend(upper.map(|letter| (letter, replacement.clone())));
                }
            }
        }
        let postal_addresses =
            RegexSet::new(&rules.postal_addresses).expect("address patterns");
        Text { rules, folding, postal_addresses }
    }

    pub fn patterns(&self) -> &Patterns {
        &self.rules.patterns
    }

    pub fn fold(&self, text: &str) -> String {
        let mut output = String::with_capacity(text.len());
        for character in text.chars() {
            match self.folding.get(&character) {
                Some(replacement) => output.push_str(replacement),
                None if character.is_alphanumeric() => {
                    output.extend(character.to_lowercase())
                }
                None => output.push(' '),
            }
        }
        output.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    pub fn clean(&self, text: &str) -> Option<String> {
        let text = decode_ampersands(mended(text));
        let corrections = self.rules.corrections.iter();
        let text =
            corrections.fold(text, |text, (wrong, right)| text.replace(wrong, right));
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        let text: String = text.chars().take(MAX_TEXT_CHARS).collect();
        let text = text.trim_end_matches([',', ';', ':', '/', '-', '_', '|', ' ']).trim();
        let questions = text.chars().filter(|&character| character == '?').count();
        let share = questions as f64 / text.chars().count().max(1) as f64;
        let junk =
            self.rules.junk_markers.iter().any(|marker| text.contains(marker.as_str()));
        let zeros = text.chars().all(|character| character == '0' || character == ' ');
        let placeholder = self.rules.placeholders.contains(&text.to_lowercase());
        let rejected =
            junk || zeros || placeholder || share > self.rules.question_mark_share;
        (!text.is_empty() && !rejected).then(|| text.to_string())
    }

    pub fn company(&self, text: &str) -> Option<String> {
        let company = self.clean(text)?;
        let letters: Vec<char> = company.chars().collect();
        let has_lost_letters = letters.windows(3).any(|near| {
            near[1] == '?' && near[0] != ' ' && !matches!(near[2], ' ' | ')' | '"')
        }) || letters.contains(&'\u{fffd}');
        if has_lost_letters || !company.contains(char::is_alphabetic) {
            return None;
        }

        let lower = company.to_lowercase();
        let leads_like_street = lower
            .starts_with(|character: char| character.is_ascii_digit())
            || self
                .rules
                .street_leaders
                .iter()
                .any(|leader| lower.starts_with(leader.as_str()));
        let words: Vec<&str> = lower
            .split(|character: char| !character.is_alphanumeric() && character != 'ß')
            .collect();
        let is_street_word = |word: &&str| self.rules.street_words.contains(*word);
        let has_house_number = lower.split_once(", ").is_some_and(|(_, rest)| {
            rest.starts_with(|character: char| character.is_ascii_digit())
        });
        let is_street = if is_street_word(&words[0]) {
            has_house_number
        } else {
            leads_like_street && words.iter().any(is_street_word)
        };
        (!is_street).then_some(company)
    }

    pub fn is_postal_address(&self, company: &str) -> bool {
        self.postal_addresses.is_match(company)
    }

    pub fn website(&self, text: &str) -> Option<String> {
        let text = self.clean(text)?.to_lowercase();
        let text = text.split_once("://").map_or(text.as_str(), |(_, rest)| rest);
        let text = text.strip_prefix("www.").unwrap_or(text);
        let text = text.split(['?', '#', ' ']).next()?.trim_end_matches(['/', '.']);
        let host = text.split(['/', ':']).next()?;
        let numeric =
            host.chars().all(|character| character.is_ascii_digit() || character == '.');
        let valid = host.contains('.')
            && !numeric
            && !self.rules.placeholder_domains.contains(host);
        valid.then(|| text.to_string())
    }

    pub fn host(&self, website: &str) -> Option<String> {
        let website = self.website(website)?;
        website.split(['/', ':']).next().map(str::to_string)
    }

    pub fn mailbox(&self, text: &str) -> Option<String> {
        let text = self.clean(text)?.to_lowercase();
        let (local, domain) = text.split_once('@')?;
        let valid = !local.is_empty()
            && !local.starts_with("invalid")
            && domain.contains('.')
            && !domain.starts_with('.')
            && !domain.ends_with('.')
            && !text.contains(char::is_whitespace)
            && !self.rules.placeholder_domains.contains(domain);
        valid.then_some(text)
    }

    pub fn contains_word(&self, haystack_folded: &str, needle_folded: &str) -> bool {
        if needle_folded.len() < self.rules.needle_minimum_length {
            return false;
        }
        format!(" {haystack_folded} ").contains(&format!(" {needle_folded} "))
    }
}

pub fn decode_line(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(text) => text.to_string(),
        Err(_) => bytes.iter().map(|&byte| byte as char).collect(),
    }
}

/// Text of a source in its right encoding, without invisible characters and with single
/// spaces. Every text that is published as its source has it goes through here.
pub fn mended(text: &str) -> String {
    // a no-break space can be the second half of a letter, so only real spaces split
    let words: Vec<String> = text.split(' ').map(mend_double_encoding).collect();
    let is_visible = |character: &char| {
        let is_invisible = matches!(character, '\u{200b}'..='\u{200f}' | '\u{feff}');
        !is_invisible && (character.is_whitespace() || !character.is_control())
    };
    let text: String = words.join(" ").chars().filter(is_visible).collect();
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn decode_ampersands(mut text: String) -> String {
    while text.contains("&amp;") {
        text = text.replace("&amp;", "&");
    }
    text
}

fn mend_double_encoding(text: &str) -> String {
    if !text.contains(['Ã', 'Â']) {
        return text.to_string();
    }
    let bytes: Option<Vec<u8>> =
        text.chars().map(|character| u8::try_from(u32::from(character)).ok()).collect();
    bytes
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .unwrap_or_else(|| text.to_string())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn text() -> Text {
        let rules = json!({
            "folding": {},
            "needle_minimum_length": 3,
            "placeholders": ["n/a"],
            "placeholder_domains": [],
            "corrections": {"Amphiteathre": "Amphitheatre"},
            "junk_markers": [],
            "question_mark_share": 0.5,
            "street_words": [],
            "street_leaders": [],
            "patterns": {
                "address": "", "asn": "", "whois_geofeed_url": "",
                "geofeed_line": "", "geofeed_reference": "",
            },
        });
        Text::new(serde_json::from_value(rules).unwrap())
    }

    #[test]
    fn postal_addresses_are_told_from_companies() {
        let text = Text::from_rules(include_str!("../../../data/text.json"));
        for address in [
            "Tencent Building, Kejizhongyi Avenue",
            "Level 29, Tower Building",
            "Level 23",
            "NetEase Building No.16 Ke Yun Road",
            "Unit D,E,F,G 28th Floor",
        ] {
            assert!(text.is_postal_address(address), "{address}");
        }
        for company in [
            "Level 3 Parent, LLC",
            "IM Level 7 SRL",
            "First Floor, Inc.",
            "JANE STREET",
            "BroadBand Tower, Inc.",
        ] {
            assert!(!text.is_postal_address(company), "{company}");
        }
    }

    #[test]
    fn clean_drops_control_characters_but_keeps_word_breaks() {
        let text = text();
        assert_eq!(
            text.clean("Acme\u{0}\u{1b}[31m Corp").as_deref(),
            Some("Acme[31m Corp")
        );
        assert_eq!(
            text.clean("Acme\tCorp\r\nLtd\u{85}Inc").as_deref(),
            Some("Acme Corp Ltd Inc")
        );
        assert_eq!(text.clean("\u{7f}\u{9b}\u{0}"), None);
    }

    #[test]
    fn texts_of_sources_are_mended() {
        for (text, right) in [
            ("Av. JosÃ© Rodrigues  Naves 03", "Av. José Rodrigues Naves 03"),
            ("São Paulo, JosÃ©", "São Paulo, José"),
            ("PRESTAÇÃO DE SERVIÇOS", "PRESTAÇÃO DE SERVIÇOS"),
            ("VoilÃ\u{a0} SA", "Voilà SA"),
            ("\u{feff}New\u{a0}York\u{200b}", "New York"),
            ("\u{a0}", ""),
        ] {
            assert_eq!(mended(text), right);
        }
    }

    #[test]
    fn clean_corrects_known_typos() {
        let cleaned = text().clean("1600 Amphiteathre Parkway");
        assert_eq!(cleaned.as_deref(), Some("1600 Amphitheatre Parkway"));
    }

    #[test]
    fn clean_caps_length() {
        let text = text();
        let long = "word ".repeat(100);
        let cleaned = text.clean(&long).unwrap();
        assert!(cleaned.chars().count() <= MAX_TEXT_CHARS);
        assert!(cleaned.starts_with("word word"));
        assert!(!cleaned.ends_with(' '));
        let exact = "x".repeat(MAX_TEXT_CHARS);
        assert_eq!(text.clean(&exact).as_deref(), Some(exact.as_str()));
        assert_eq!(text.clean(&"é".repeat(300)).unwrap().chars().count(), MAX_TEXT_CHARS);
    }

    #[test]
    fn only_names_are_companies() {
        let text = Text::from_rules(include_str!("../../../data/text.json"));
        let company = |name: &str| text.company(name);
        assert_eq!(company("Tele &amp;amp; Net").as_deref(), Some("Tele & Net"));
        assert_eq!(company("1966"), None);
        assert_eq!(company("Avenida Aranha, 26 Castelo"), None);
        assert_eq!(company("12 Main Street"), None);
        for name in ["Via Net Works", "Route 66 Broadband", "1&1 Internet SE"] {
            assert_eq!(company(name).as_deref(), Some(name));
        }
        assert_eq!(company("Pre?aria Ltda"), None);
        assert!(company("The Why? Network").is_some());
        let mended = company("Associa\u{fffd}\u{fffd}o de Ensino");
        assert_eq!(mended.as_deref(), Some("Associação de Ensino"));
    }

    #[test]
    fn websites_are_hosts() {
        let text = Text::from_rules(include_str!("../../../data/text.json"));
        let website = |site: &str| text.host(site);
        let host = Some("canada.ca".to_string());
        for site in ["https://www.canada.ca/fr/x?y", "canada.ca.", "Canada.ca:443/"] {
            assert_eq!(website(site), host);
        }
        assert_eq!(website("1.2.3.4/x"), None);
    }

    #[test]
    fn placeholders_are_no_mailboxes() {
        let text = Text::from_rules(include_str!("../../../data/text.json"));
        assert_eq!(text.mailbox("invalid-irt@zxinc.org"), None);
        assert!(text.mailbox("abuse@zxinc.org").is_some());
    }
}
