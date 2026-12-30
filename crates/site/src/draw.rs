// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

use std::{
    collections::{BTreeSet, HashMap},
    fmt::Display,
    sync::LazyLock,
};

use serde::Deserialize;

use crate::pages::escape;

const PAINT: [(&str, [&str; 2]); 4] = [
    ("ground", ["#f1f3f3", "#1b2023"]),
    ("ink", ["#15191c", "#e8eced"]),
    ("muted", ["#434b50", "#b7c1c6"]),
    ("line", ["#b9c0c3", "#3d474d"]),
];
const KINDS: [(&str, [&str; 2]); 9] = [
    ("ip", ["#f0401f", "#ff6444"]),
    ("network", ["#e08a00", "#ffb02e"]),
    ("asn", ["#2448e8", "#7590ff"]),
    ("company", ["#7a2fd0", "#b886ff"]),
    ("domain", ["#00875a", "#2fca8f"]),
    ("country", ["#d81f78", "#ff62ab"]),
    ("provider", ["#15191c", "#e8eced"]),
    ("service", ["#007c90", "#42c5d8"]),
    ("unknown", ["#6b7479", "#8d989e"]),
];
const SITE: &str = "ip.tn3w.dev";
const EVERYWHERE: f64 = f64::INFINITY;

/// Advance and outline of every letter, in thousandths of the font size. Pictures may
/// not load fonts. `glyphs.py` makes them.
static GLYPHS: LazyLock<HashMap<Font, Letters>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("glyphs.json")).expect("valid JSON")
});
type Letters = HashMap<char, (f64, String)>;

#[derive(Deserialize, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[serde(rename_all = "lowercase")]
enum Font {
    Text,
    Bold,
    Mono,
}

#[derive(Deserialize, Clone, Copy, PartialEq, Default)]
#[serde(rename_all = "lowercase")]
pub enum Size {
    #[default]
    Badge,
    Card,
    Banner,
}

#[derive(Deserialize, Clone, Copy, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Style {
    Node,
    Grain,
    Split,
    Solid,
    Line,
}

#[derive(Deserialize, Clone, Copy, PartialEq, Default)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    #[default]
    Auto,
    Light,
    Dark,
}

pub struct Look {
    pub size: Size,
    pub style: Style,
    pub theme: Theme,
    pub color: Option<String>,
    pub label: Option<String>,
    pub corner: f64,
    pub height: f64,
    pub width: f64,
    pub has_grain: bool,
    pub has_dot: bool,
}

impl Look {
    fn is(&self, style: Style) -> bool {
        self.style == style
    }

    fn unless_solid(&self, fill: &'static str) -> &'static str {
        if self.is(Style::Solid) { "on" } else { fill }
    }

    fn on_head(&self, fill: &'static str) -> &'static str {
        if self.is(Style::Split) { "ground" } else { self.unless_solid(fill) }
    }
}

pub struct Field {
    pub key: &'static str,
    pub name: &'static str,
    pub value: String,
    pub phrase: String,
}

pub struct Entity {
    pub kind: &'static str,
    pub label: String,
    pub word: &'static str,
    pub about: String,
    pub fields: Vec<Field>,
    pub near: Vec<(&'static str, String)>,
}

pub fn picture(entity: &Entity, look: &Look, fields: &[&Field]) -> String {
    match look.size {
        Size::Badge => badge(entity, look, fields),
        Size::Card => card(entity, look, fields),
        Size::Banner => banner(entity, look, fields),
    }
}

fn brightness(color: &str) -> f64 {
    let parts = [(1, 0.2126), (3, 0.7152), (5, 0.0722)];
    let parts = parts.map(|(start, weight)| {
        let part = u8::from_str_radix(&color[start..start + 2], 16).unwrap_or_default();
        let part = f64::from(part) / 255.0;
        let is_low = part <= 0.04045;
        weight * if is_low { part / 12.92 } else { ((part + 0.055) / 1.055).powf(2.4) }
    });
    parts.iter().sum()
}

fn paint(kind: &str, look: &Look) -> String {
    let block = |theme: usize| {
        let of_kind = KINDS.iter().find(|(name, _)| *name == kind);
        let accent = of_kind.map_or("#15191c", |(_, colors)| colors[theme]);
        let accent = look.color.as_deref().unwrap_or(accent);
        let on = if brightness(accent) > 0.2 { "#15191c" } else { "#ffffff" };
        let kinds = KINDS.iter().filter(|_| look.size == Size::Banner);
        let colors = PAINT.iter().chain(kinds).map(|(name, color)| (*name, color[theme]));
        let colors = colors.chain([("accent", accent), ("on", on)]);
        let colors: String = colors.map(|(name, it)| format!("--{name}:{it};")).collect();
        format!(":root{{{colors}}}")
    };
    match look.theme {
        Theme::Light => block(0),
        Theme::Dark => block(1),
        Theme::Auto => {
            format!("{}@media(prefers-color-scheme:dark){{{}}}", block(0), block(1))
        }
    }
}

fn is_drawn(text: &str, font: Font) -> bool {
    text.chars().all(|letter| GLYPHS[&font].contains_key(&letter))
}

fn width(text: &str, size: f64, font: Font) -> f64 {
    let is_drawn = is_drawn(text, font);
    let widths = text.chars().map(|letter| match GLYPHS[&font].get(&letter) {
        Some((advance, _)) if is_drawn => advance / 1000.0,
        _ if letter > '\u{2e7f}' => 1.0,
        _ => 0.6,
    });
    widths.sum::<f64>() * size
}

fn fitted(text: &str, size: f64, font: Font, most: f64) -> String {
    if width(text, size, font) <= most {
        return text.into();
    }
    let mut short = text.to_string();
    while !short.is_empty() && width(&format!("{short}…"), size, font) > most {
        short.pop();
    }
    format!("{}…", short.trim_end())
}

fn number(number: f64) -> String {
    let text = format!("{number:.2}");
    text.trim_end_matches('0').trim_end_matches('.').into()
}

struct Words {
    size: f64,
    font: Font,
    fill: &'static str,
    most: f64,
}

#[derive(Default)]
struct Canvas {
    body: String,
    letters: BTreeSet<(Font, char)>,
}

impl Canvas {
    fn write(&mut self, text: &str, x: f64, y: f64, words: &Words) {
        let Words { size, font, fill, most } = *words;
        let text = fitted(text, size, font, most);
        let (x, y) = (number(x), number(y));
        if !is_drawn(&text, font) {
            self.body += &format!(
                "<text x=\"{x}\" y=\"{y}\" font-family=\"system-ui,sans-serif\" \
                 font-size=\"{size}\" fill=\"var(--{fill})\">{}</text>",
                escape(&text)
            );
            return;
        }
        let scale = size / 1000.0;
        self.body += &format!(
            "<g fill=\"var(--{fill})\" \
             transform=\"translate({x} {y}) scale({scale:.5} -{scale:.5})\">"
        );
        let mut start = 0.0;
        for letter in text.chars() {
            let (advance, outline) = &GLYPHS[&font][&letter];
            if !outline.is_empty() {
                self.letters.insert((font, letter));
                let id = letter_id(font, letter);
                self.body += &format!("<use href=\"#{id}\" x=\"{start}\"/>");
            }
            start += advance;
        }
        self.body += "</g>";
    }

    fn finish(self, title: &str, kind: &str, look: &Look, w: f64, h: f64) -> String {
        let letters = self.letters.iter().map(|&(font, letter)| {
            let (id, outline) = (letter_id(font, letter), &GLYPHS[&font][&letter].1);
            format!("<path id=\"{id}\" d=\"{outline}\"/>")
        });
        let letters: String = letters.collect();
        let (title, colors, w) = (escape(title), paint(kind, look), w.ceil());
        format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w}\" height=\"{h}\" \
             viewBox=\"0 0 {w} {h}\" role=\"img\" aria-label=\"{title}\">\
             <title>{title}</title><style>{colors}</style><defs>{letters}</defs>{}</svg>",
            self.body
        )
    }
}

fn letter_id(font: Font, letter: char) -> String {
    let font = match font {
        Font::Text => 't',
        Font::Bold => 'b',
        Font::Mono => 'm',
    };
    format!("{font}{}", u32::from(letter))
}

fn rect(x: f64, y: f64, w: f64, h: f64, fill: &str, more: &str) -> String {
    let [x, y, w, h] = [x, y, w, h].map(number);
    format!(
        "<rect x=\"{x}\" y=\"{y}\" width=\"{w}\" height=\"{h}\" fill=\"{fill}\" {more}/>"
    )
}

fn dot(x: f64, y: f64, r: f64, fill: &str, more: &str) -> String {
    let [x, y, r] = [x, y, r].map(number);
    format!("<circle cx=\"{x}\" cy=\"{y}\" r=\"{r}\" fill=\"{fill}\" {more}/>")
}

fn variable(name: &str) -> String {
    format!("var(--{name})")
}

/// Turns soft colour into random dots, denser where the colour is stronger.
// At .8 the noise repeats on the pixel grid, and vanishes at 80 % zoom.
fn grainy(id: &str, w: f64, h: f64, soft: &str) -> String {
    format!(
        "<filter id=\"{id}\" x=\"0\" y=\"0\" width=\"{w}\" height=\"{h}\" \
         filterUnits=\"userSpaceOnUse\" color-interpolation-filters=\"sRGB\">\
         <feTurbulence type=\"fractalNoise\" baseFrequency=\".737\" numOctaves=\"2\" \
         seed=\"3\" result=\"t\"/><feComposite in=\"SourceAlpha\" in2=\"t\" \
         operator=\"arithmetic\" k2=\"6.6\" k3=\"12\" k4=\"-8.6\" result=\"d\"/>\
         <feComponentTransfer in=\"SourceGraphic\"><feFuncA type=\"linear\" \
         slope=\"255\"/></feComponentTransfer><feComposite operator=\"in\" in2=\"d\"/>\
         </filter><g filter=\"url(#{id})\">{soft}</g>"
    )
}

fn cloud(x: f64, y: f64, r: f64, most: f64, fill: &str) -> String {
    let [x, y, r] = [x, y, r].map(number);
    format!(
        "<radialGradient id=\"g\" gradientUnits=\"userSpaceOnUse\" cx=\"{x}\" \
         cy=\"{y}\" r=\"{r}\"><stop stop-color=\"var(--{fill})\" \
         stop-opacity=\"{most}\"/><stop offset=\"1\" stop-color=\"var(--{fill})\" \
         stop-opacity=\"0\"/></radialGradient>"
    )
}

fn clipped(content: impl Display, more: &str) -> String {
    format!("<g clip-path=\"url(#c)\" {more}>{content}</g>")
}

fn badge(entity: &Entity, look: &Look, fields: &[&Field]) -> String {
    let h = look.height;
    let (size, gap, most) = (h * 0.6, (h * 0.4).round(), h * 18.0);
    let r = look.corner.min(h / 2.0);
    let (is_split, is_solid) = (look.is(Style::Split), look.is(Style::Solid));
    let is_line = look.is(Style::Line);
    let is_strong = is_split || is_solid;
    let low = |letter: f64, size: f64| h / 2.0 + letter * size / 2.0;

    let (name, font) = named(entity, look);
    let is_mono = font == Font::Mono;
    let name_size = if is_mono { size * 0.84 } else { size };
    let mut canvas = Canvas::default();
    let mut x = if is_line { 0.0 } else { gap };
    if look.has_dot {
        let r = h * 0.16;
        let fill = variable(look.unless_solid("accent"));
        canvas.body += &dot(x + r, h / 2.0, r, &fill, "");
        x += r * 2.0 + gap * 0.7;
    }
    let name = fitted(name, name_size, font, most);
    let words = Words { size: name_size, font, fill: look.on_head("ink"), most };
    canvas.write(&name, x, low(if is_mono { 0.8 } else { 0.65 }, name_size), &words);
    x += width(&name, name_size, font) + gap;

    let split = x;
    let fill = if is_strong { "on" } else { "ink" };
    let words = Words { size, font: Font::Text, fill, most };
    for (index, Field { phrase, .. }) in fields.iter().enumerate() {
        if is_line {
            let (x, r) = (x - gap * 0.25, h * 0.055);
            canvas.body += &dot(x, h / 2.0, r, "var(--muted)", "");
        } else if is_strong && (index > 0 || is_solid) {
            let (y, long) = (h * 0.25, h * 0.5);
            canvas.body += &rect(x - 0.5, y, 1.0, long, "var(--on)", "opacity=\".35\"");
        } else if !is_strong {
            canvas.body += &rect(x - 0.5, 1.0, 1.0, h - 2.0, "var(--line)", "");
        }
        x += if is_line { gap * 0.5 } else { gap };
        let phrase = fitted(phrase, size, Font::Text, most);
        canvas.write(&phrase, x, low(0.65, size), &words);
        x += width(&phrase, size, Font::Text) + gap;
    }

    let w = (if is_line { x - gap } else { x }).ceil();
    if !is_line {
        let back = badge_ground(look, w, h, r, split);
        canvas.body.insert_str(0, &back);
    }
    let phrases = fields.iter().map(|field| field.phrase.as_str());
    let title: Vec<&str> = [name.as_str()].into_iter().chain(phrases).collect();
    canvas.finish(&title.join(", "), entity.kind, look, w, h)
}

fn badge_ground(look: &Look, w: f64, h: f64, r: f64, split: f64) -> String {
    let (is_split, is_solid) = (look.is(Style::Split), look.is(Style::Solid));
    let clip = format!(
        "<clipPath id=\"c\"><rect width=\"{w}\" height=\"{h}\" rx=\"{r}\"/></clipPath>"
    );
    let mut ground = match look.style {
        Style::Solid => rect(0.0, 0.0, w, h, "var(--accent)", ""),
        Style::Split => {
            rect(0.0, 0.0, split, h, "var(--ink)", "")
                + &rect(split, 0.0, w - split, h, "var(--accent)", "")
        }
        _ => rect(0.0, 0.0, w, h, "var(--ground)", ""),
    };
    if look.has_grain {
        let reach = if is_split { split } else { w * 0.62 };
        let (most, opacity) = if is_solid { (0.3, 0.36) } else { (0.62, 0.36) };
        let opacity = if is_split { 0.6 } else { opacity };
        let soft = rect(0.0, 0.0, reach, h, "url(#g)", "");
        ground += &cloud(0.0, h * 0.6, reach, most, look.unless_solid("accent"));
        ground += &format!("<g opacity=\"{opacity}\">{}</g>", grainy("n", w, h, &soft));
    }
    clip + &clipped(ground, "") + &border(look, w, h, r)
}

fn border(look: &Look, w: f64, h: f64, r: f64) -> String {
    if look.is(Style::Solid) || look.is(Style::Split) && look.size == Size::Badge {
        return String::new();
    }
    let more = format!("rx=\"{r}\" stroke=\"var(--line)\"");
    rect(0.5, 0.5, w - 1.0, h - 1.0, "none", &more)
}

fn raster(w: f64, h: f64) -> String {
    let dots = [1.2, 3.7].map(|place| dot(place, place, 0.95, "var(--accent)", ""));
    format!(
        "<pattern id=\"p\" width=\"5\" height=\"5\" patternUnits=\"userSpaceOnUse\">{}\
         </pattern><radialGradient id=\"g\" cx=\".08\" cy=\".3\" r=\".62\">\
         <stop stop-color=\"#fff\" stop-opacity=\".6\"/><stop offset=\"1\" \
         stop-color=\"#fff\" stop-opacity=\"0\"/></radialGradient>\
         <mask id=\"m\">{}</mask>{}",
        dots.concat(),
        rect(0.0, 0.0, w, h, "url(#g)", ""),
        rect(0.0, 0.0, w, h, "url(#p)", "mask=\"url(#m)\""),
    )
}

fn backdrop(look: &Look, w: f64, h: f64, head: f64) -> String {
    let r = look.corner;
    let (is_split, is_solid) = (look.is(Style::Split), look.is(Style::Solid));
    if look.is(Style::Line) {
        return String::new();
    }
    let ground = if is_solid { "var(--accent)" } else { "var(--ground)" };
    let mut ground = rect(0.0, 0.0, w, h, ground, "");
    if is_split {
        ground += &rect(0.0, 0.0, w, head, "var(--ink)", "");
    }
    if look.has_grain {
        let paper = rect(0.0, 0.0, w, h, "var(--ink)", "opacity=\".08\"");
        let paper = if look.is(Style::Grain) { paper } else { String::new() };
        let reach = if is_split { head } else { h };
        let soft = paper + &rect(0.0, 0.0, w, reach, "url(#g)", "");
        let (most, opacity) = if is_solid { (0.32, 0.3) } else { (0.55, 0.36) };
        let opacity = if is_split { 0.6 } else { opacity };
        let fill = look.unless_solid("accent");
        ground += &cloud(w * 0.06, head * 0.75, w * 0.52, most, fill);
        ground += &format!("<g opacity=\"{opacity}\">{}</g>", grainy("n", w, h, &soft));
    } else if look.is(Style::Node) {
        ground += &raster(w, h);
    }
    format!(
        "<clipPath id=\"c\"><rect width=\"{w}\" height=\"{h}\" rx=\"{r}\"/></clipPath>{}",
        clipped(ground, "")
    ) + &border(look, w, h, r)
}

fn named<'a>(entity: &'a Entity, look: &'a Look) -> (&'a str, Font) {
    match &look.label {
        Some(label) => (label, Font::Bold),
        None if ["ip", "network", "asn"].contains(&entity.kind) => {
            (&entity.label, Font::Mono)
        }
        None => (&entity.label, Font::Bold),
    }
}

impl Canvas {
    fn heading(&mut self, entity: &Entity, look: &Look, x: f64, y: f64, most: f64) {
        let size = if look.size == Size::Card { 34.0 } else { 58.0 };
        let (name, font) = named(entity, look);
        let mut real = if font == Font::Mono { size * 0.8 } else { size };
        // half an address is useless, half a name is not
        let least = size * if font == Font::Mono { 0.26 } else { 0.5 };
        while real > least && width(name, real, font) > most {
            real -= 1.0;
        }
        let small = (size * 0.36_f64).max(13.0);
        let r = small * 0.34;
        let mut after = x;
        if look.has_dot {
            let fill = variable(look.unless_solid("accent"));
            self.body += &dot(x + r, y + small * 0.33, r, &fill, "");
            after += r * 2.0 + small * 0.5;
        }
        let fill = look.on_head("ink");
        let words = |size, font| Words { size, font, fill, most };
        let below = y + small + size * 0.95;
        self.write(entity.word, after, y + small * 0.65, &words(small, Font::Text));
        self.write(name, x, below, &words(real, font));
        let about = words(small * 1.05, Font::Text);
        self.write(&entity.about, x, below + small * 1.75, &about);
    }

    fn fact(&mut self, field: &Field, look: &Look, x: f64, y: f64, size: f64, most: f64) {
        let fill = look.unless_solid("muted");
        let name = Words { size: size * 0.78, font: Font::Text, fill, most };
        self.write(field.name, x, y, &name);
        let fill = look.unless_solid("ink");
        let value = Words { size, font: Font::Bold, fill, most };
        self.write(&field.value, x, y + size * 1.25, &value);
    }

    /// In one row, or in two if the letters would get too small.
    fn facts(&mut self, look: &Look, fields: &[&Field], x: f64, most: f64) {
        let gap = 28.0;
        let column = |columns: usize, index: usize, size: f64| {
            let fields = fields.iter().skip(index).step_by(columns);
            let widths = fields.map(|field| {
                let name = width(field.name, size * 0.78, Font::Text);
                name.max(width(&field.value, size, Font::Bold))
            });
            widths.fold(0.0, f64::max)
        };
        let all = |columns: usize, size: f64| {
            let widths = (0..columns).map(|index| column(columns, index, size) + gap);
            widths.sum::<f64>() - gap
        };
        let one = fields.len().max(1);
        let is_one_row = one < 3 || all(one, (look.width / 75.0).max(14.0)) <= most;
        let (columns, top, mut size) =
            if is_one_row { (one, 204.0, 23.0) } else { (one.div_ceil(2), 184.0, 19.0) };
        while size > 13.0 && all(columns, size) > most {
            size -= 1.0;
        }
        let gaps = columns.saturating_sub(1).max(1) as f64;
        let spare = ((most - all(columns, size)) / gaps).clamp(0.0, 40.0);
        let mut left = 0.0;
        for index in 0..columns {
            let fields = fields.iter().skip(index).step_by(columns);
            for (row, field) in fields.enumerate() {
                let y = top + row as f64 * 46.0;
                self.fact(field, look, x + left, y, size, (most - left).max(0.0) + 1.0);
            }
            left += column(columns, index, size) + gap + spare;
        }
    }

    fn sign(&mut self, right: f64, y: f64, fill: &'static str) {
        let words = Words { size: 12.0, font: Font::Text, fill, most: EVERYWHERE };
        self.write(SITE, right - width(SITE, 12.0, Font::Text), y, &words);
    }
}

fn title(entity: &Entity, look: &Look, fields: &[&Field]) -> String {
    let facts = fields.iter().map(|field| format!("{}: {}", field.name, field.value));
    let head = [named(entity, look).0.to_string(), entity.about.clone()];
    let all = head.into_iter().chain(facts).filter(|part| !part.is_empty());
    all.collect::<Vec<_>>().join(", ")
}

fn card(entity: &Entity, look: &Look, fields: &[&Field]) -> String {
    let (w, pad, head) = (look.width, 22.0, 104.0);
    let half = (w - pad * 2.0) / 2.0;
    let rows = fields.len().div_ceil(2) as f64;
    let h = head + if fields.is_empty() { 0.0 } else { 24.0 + rows * 48.0 };
    let mut canvas =
        Canvas { body: backdrop(look, w, h, head), letters: BTreeSet::new() };
    canvas.heading(entity, look, pad, 20.0, w - pad * 2.0);
    for (index, field) in fields.iter().enumerate() {
        let x = pad + (index % 2) as f64 * half;
        let y = head + 24.0 + (index / 2) as f64 * 48.0;
        canvas.fact(field, look, x, y, 16.0, half - 14.0);
    }
    canvas.sign(w - pad, 28.5, look.on_head("muted"));
    canvas.finish(&title(entity, look, fields), entity.kind, look, w, h)
}

fn banner(entity: &Entity, look: &Look, fields: &[&Field]) -> String {
    let (w, h, pad) = (look.width, 280.0, 40.0);
    let mut canvas =
        Canvas { body: backdrop(look, w, h, 168.0), letters: BTreeSet::new() };
    let free = relations(&mut canvas, entity, look, w - pad) - 34.0 - pad;
    canvas.heading(entity, look, pad, 30.0, free);

    let most = if look.is(Style::Split) { w - pad * 2.0 } else { free };
    canvas.facts(look, fields, pad, most);
    canvas.sign(w - pad, h - 18.0, look.unless_solid("muted"));
    canvas.finish(&title(entity, look, fields), entity.kind, look, w, h)
}

/// Draws the entity as a ball with its neighbours, up to `end`. Returns where it starts.
fn relations(canvas: &mut Canvas, entity: &Entity, look: &Look, end: f64) -> f64 {
    if entity.near.is_empty() && !look.has_grain {
        return end;
    }
    let scale = (look.width / 1200.0).max(0.78);
    let (middle, tall) = if look.is(Style::Split) { (84.0, 0.64) } else { (130.0, 1.0) };
    // the fewer neighbours, the larger, or they look lost
    let (ball, r, size, step) = match entity.near.len() {
        0 => (84.0, 0.0, 0.0, 0.0),
        1 => (70.0, 26.0, 24.0, 0.0),
        2 => (66.0, 19.0, 21.0, 104.0),
        3 => (64.0, 15.0, 19.0, 76.0),
        4 => (62.0, 13.0, 18.0, 60.0),
        _ => (62.0, 12.0, 18.0, 47.0),
    };
    let small = scale.min(if tall < 1.0 { 0.8 } else { 1.0 });
    let [ball, r, size] = [ball, r, size].map(|it| it * small);
    let (step, beside) = (step * tall, r + size * 0.45);
    let top = middle - step * entity.near.len().saturating_sub(1) as f64 / 2.0;
    let arm = |index: usize| {
        (142.0 + [34.0, 4.0, 26.0, 0.0, 30.0][index % 5]) * look.width / 1200.0
    };
    let most = (look.width * 0.43 - ball - arm(0) - beside).min(230.0);

    let names = entity.near.iter().map(|(_, name)| fitted(name, size, Font::Text, most));
    let names: Vec<String> = names.collect();
    let ends = names
        .iter()
        .enumerate()
        .map(|(index, name)| arm(index) + beside + width(name, size, Font::Text));
    let x = (end - ends.fold(ball, f64::max)).round();

    let ink = look.on_head("ink");
    let mut drawn = String::new();
    for (index, ((kind, _), name)) in entity.near.iter().zip(&names).enumerate() {
        let (to, y) = (x + arm(index), top + index as f64 * step);
        let words = Words { size, font: Font::Text, fill: ink, most: EVERYWHERE };
        canvas.write(name, to + beside, y + size * 0.33, &words);
        // providers have the colour of the ink
        let kind = if *kind == "provider" { ink } else { kind };
        let color = variable(look.unless_solid(kind));
        let [from, near, far, y] =
            [x + ball - 2.0, x + arm(index) * 0.6, to - arm(index) * 0.45, y].map(number);
        drawn += &if look.has_grain {
            format!(
                "<path d=\"M{from} {middle}C{near} {middle} {far} {y} {} {y}\" \
                 fill=\"none\" stroke=\"{color}\" stroke-opacity=\".5\" \
                 stroke-width=\"{}\"/>",
                number(to),
                number(2.6 * small),
            )
        } else {
            format!(
                "<path d=\"M{x} {middle}L{} {y}\" stroke=\"var(--{ink})\" \
                 stroke-opacity=\".4\" stroke-width=\"1.5\"/>",
                number(to)
            )
        };
        let (y, flat) = (top + index as f64 * step, r * 0.6);
        drawn += &if look.has_grain {
            dot(to, y, r, &color, "mask=\"url(#s)\"")
        } else {
            dot(to, y, flat, &color, "")
        };
    }
    let own = variable(look.unless_solid("accent"));
    if !look.has_grain {
        canvas.body += &(drawn + &dot(x, middle, ball * 0.46, &own, ""));
        return x - ball * 0.46;
    }
    drawn += &dot(x, middle, ball, &own, "mask=\"url(#s)\"");
    // shading of a ball: light from the upper left
    canvas.body += "<radialGradient id=\"b\" cx=\".36\" cy=\".32\" r=\".8\">\
        <stop stop-color=\"#fff\" stop-opacity=\".22\"/><stop offset=\"1\" \
        stop-color=\"#fff\"/></radialGradient><mask id=\"s\" \
        maskContentUnits=\"objectBoundingBox\">\
        <rect width=\"1\" height=\"1\" fill=\"url(#b)\"/></mask>";
    let start = (x - ball - 10.0).round();
    let inside = format!("<g transform=\"translate(-{start} 0)\">{drawn}</g>");
    let grain = grainy("o", (end - start).ceil(), 256.0, &inside);
    canvas.body += &format!("<g transform=\"translate({start} 0)\">{grain}</g>");
    x - ball
}
