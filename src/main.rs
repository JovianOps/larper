#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use eframe::egui::{self, Color32, Key, RichText};
use rand::rng;
use rand::seq::{IndexedRandom, SliceRandom};
use serde_json::Value;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::Arc;
use std::time::Duration;

const API: &str = "https://en.wikipedia.org/w/api.php";
const TRENDS_URL: &str = "https://mastodon.social/api/v1/trends/links";
const PAGE_PARAMS: &[(&str, &str)] = &[
    ("action", "query"), ("format", "json"), ("prop", "extracts|description|info|categories"),
    ("exintro", "1"), ("explaintext", "1"), ("exlimit", "max"), ("inprop", "url"), ("clshow", "!hidden"), ("cllimit", "max"),
];
const RANDOM_PARAMS: &[(&str, &str)] = &[("generator", "random"), ("grnnamespace", "0"), ("grnlimit", "20")];
// Wikimedia asks API clients to identify themselves with a contact URL; generic agents get throttled harder.
const USER_AGENT: &str = concat!("larper/", env!("CARGO_PKG_VERSION"), " (https://github.com/jovianops/larper)");
const MAX_BATCHES: usize = 4;
const HISTORY_KEY: &str = "history";
const MODE_KEY: &str = "mode";
const SOURCE_KEY: &str = "source";
const HISTORY_KEEP: usize = 50;

/// Rarity is rolled first. Rarer tiers only accept longer articles (more to larp with),
/// so they cost more searches to find, show more facts, and demand a harder performance.
struct Rarity {
    name: &'static str,
    weight: u32,
    color: Color32,
    min_extract: usize,
    facts: usize,
    level: &'static str,
    stars: usize,
}
const RARITIES: &[Rarity] = &[
    Rarity { name: "Common", weight: 50, color: Color32::from_rgb(0xb0, 0xb0, 0xb0), min_extract: 250, facts: 3, level: "Gentle", stars: 1 },
    Rarity { name: "Uncommon", weight: 28, color: Color32::from_rgb(0x4c, 0xc2, 0x6a), min_extract: 400, facts: 4, level: "Casual", stars: 2 },
    Rarity { name: "Rare", weight: 14, color: Color32::from_rgb(0x4a, 0x9e, 0xff), min_extract: 550, facts: 5, level: "Committed", stars: 3 },
    Rarity { name: "Epic", weight: 6, color: Color32::from_rgb(0xb0, 0x6a, 0xff), min_extract: 750, facts: 6, level: "Method actor", stars: 4 },
    Rarity { name: "Legendary", weight: 2, color: Color32::from_rgb(0xff, 0xb0, 0x20), min_extract: 1000, facts: 8, level: "Unhinged", stars: 5 },
];

const ROLES: &[&str] = &[
    "a lifelong expert on",
    "an obsessive amateur historian of",
    "a tour guide for",
    "a skeptic who has spent years debunking",
    "someone who claims a personal connection to",
    "a fan who has read everything about",
    "a returning veteran of",
    "a rival of anyone who loves",
];
/// Where articles come from.
#[derive(PartialEq)]
enum Kind {
    /// Random articles from all of Wikipedia.
    Random,
    /// Wikipedia's internet culture categories for last year and this year.
    Recent,
    /// Links being shared most on Mastodon right now.
    Trending,
}
struct Source {
    name: &'static str,
    kind: Kind,
}
const SOURCES: &[Source] = &[
    Source { name: "Anything", kind: Kind::Random },
    Source { name: "Last year & this year", kind: Kind::Recent },
    Source { name: "Trending now", kind: Kind::Trending },
];
/// Per-year Wikipedia categories that make up the recent source.
const RECENT_CATEGORIES: &[&str] = &["Internet memes introduced in {y}", "{y} in Internet culture", "{y} YouTube videos"];

/// The current year in UTC, from the system clock.
fn current_year() -> i64 {
    let days = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() / 86_400) as i64;
    year_from_days(days)
}

/// Gregorian year of a day counted from 1970-01-01 (Howard Hinnant's civil_from_days).
fn year_from_days(days: i64) -> i64 {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let month_from_march = (5 * doy + 2) / 153;
    yoe + era * 400 + i64::from(month_from_march >= 10)
}

fn recent_categories(year: i64) -> Vec<String> {
    [year - 1, year]
        .iter()
        .flat_map(|y| RECENT_CATEGORIES.iter().map(move |c| format!("Category:{}", c.replace("{y}", &y.to_string()))))
        .collect()
}
/// Recent pages and news can be about real deaths and attacks. Larping those means faking a link to real victims, so skip them.
/// Matched anywhere in a word.
const TRAGEDY_WORDS: &[&str] = &["deaths", "killing", "murder", "shooting", "massacre", "terroris", "attack", "disaster", "accident", "crash", "suicide", "assassinat", "victim", "bombing", "genocide", "warfare", "invasion", "abuse", "funeral", "obituar"];
/// Matched only as whole words, so "studies" and "deadline" pass.
const TRAGEDY_WHOLE_WORDS: &[&str] = &["war", "wars", "dies", "died", "dead", "killed", "kills", "shot"];

/// Where the larp happens. Everything except the article and the role depends on it.
struct Mode {
    name: &'static str,
    verb: &'static str,
    places: &'static [&'static str],
    times: &'static [&'static str],
    donts: &'static [&'static str],
    mishaps: &'static [&'static str],
}
const MODES: &[Mode] = &[
    Mode {
        name: "Real life",
        verb: "Be",
        places: &["at a coffee shop", "at a family dinner", "on a long train ride", "at a house party", "in a waiting room", "at a hardware store", "at a wedding", "on a video call", "at the gym", "at a library", "while queueing for anything"],
        times: &["10 minutes", "30 minutes", "one hour", "a whole afternoon", "one evening", "until someone notices"],
        donts: &[
            "Never admit where you read it.",
            "Never say \"I just looked this up\".",
            "Never check your phone mid-sentence.",
            "Never correct someone who is more wrong than you.",
            "Never use the word \"basically\".",
            "Never break character to laugh at your own fact.",
        ],
        mishaps: &[
            "Someone asks a follow-up question. Answer slowly, then change the subject to weather.",
            "A real expert shows up. Say you \"prefer not to compare notes\".",
            "You laugh by accident. Cover it by clearing your throat gravely.",
            "Someone asks for proof. Say it is in the other coat.",
            "You forget the details. Pretend you did not hear the question.",
            "A child sees through you instantly. Offer them a small mint and move on.",
        ],
    },
    Mode {
        name: "Social media",
        verb: "Post as",
        places: &["on X", "in a Reddit thread", "in your Instagram stories", "in a Discord server", "in TikTok comments", "on LinkedIn", "under a YouTube video", "in the family group chat", "on Threads", "in a Facebook group"],
        times: &["one post", "a five-post thread", "24 hours", "a whole week", "every reply today", "until someone fact-checks you"],
        donts: &[
            "Never link your source.",
            "Never delete a post. Edit it to add \"EDIT: thanks for the support\".",
            "Never reply within the first hour.",
            "Never use more than one emoji per post.",
            "Never admit you just looked this up.",
            "Never answer a direct message about it.",
        ],
        mishaps: &[
            "Someone replies \"source?\". Post a blurry photo and say \"trust me\".",
            "A real expert quotes you. Reply \"interesting take\" and go quiet.",
            "You get ratioed. Double down with a longer thread.",
            "Someone finds the article you read. Claim you were interviewed for it.",
            "A friend comments \"since when??\". Ignore them completely.",
            "The post goes viral. Pin it and never explain.",
        ],
    },
];
/// Words that end with a dot without ending the sentence ("St. Louis", "Mr. Smith").
const ABBREVIATIONS: &[&str] = &["mr", "mrs", "ms", "dr", "st", "jr", "sr", "prof", "mt", "ft", "vs", "etc", "inc", "ltd", "co", "no", "gen", "col", "lt", "sgt", "rev", "fr", "approx", "ca", "c"];

const ACCENT: Color32 = Color32::from_rgb(0xff, 0x7a, 0x45);
const DIM: Color32 = Color32::from_rgb(0x9a, 0x92, 0x85);

struct Found {
    title: String,
    desc: String,
    facts: Vec<String>,
    url: String,
    role: &'static str,
    place: &'static str,
    mode: &'static Mode,
    rarity: &'static Rarity,
    rolled: &'static Rarity,
    time: &'static str,
    dont: &'static str,
    mishap: &'static str,
    /// Where the article came from, when it is not a random Wikipedia article.
    from: Option<String>,
}

impl Found {
    fn larp(&self) -> String {
        format!("{} {} {} {}, for {}. Commit at {} intensity.", self.mode.verb, self.role, self.title, self.place, self.time, self.rarity.level.to_lowercase())
    }

    fn as_text(&self) -> String {
        let facts: String = self.facts.iter().map(|s| format!("- {s}\n")).collect();
        format!(
            "[{}] {} ({})\n\n{}\n\nCheat sheet:\n{facts}\nDon't: {}\nIf it goes wrong: {}\n\n{}\n",
            self.rarity.name, self.title, self.desc, self.larp(), self.dont, self.mishap, self.url
        )
    }
}

fn first_sentences(text: &str, n: usize) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut start = 0;
    for i in 0..chars.len() {
        let c = chars[i];
        if !matches!(c, '.' | '!' | '?') {
            continue;
        }
        // A closing quote or bracket can follow the terminator: `He said "Go." Then`.
        let mut j = i + 1;
        while chars.get(j).is_some_and(|x| matches!(x, '"' | '\'' | '”' | '’' | ')')) {
            j += 1;
        }
        let next_starts_sentence = chars.get(j).is_some_and(|x| x.is_whitespace())
            && chars.get(j + 1).is_some_and(|&x| x.is_uppercase() || matches!(x, '"' | '“' | '('));
        if !next_starts_sentence {
            continue;
        }
        if c == '.' {
            let mut word: Vec<char> = chars[start..i].iter().rev().take_while(|x| !x.is_whitespace()).copied().collect();
            word.reverse();
            let word: String = word.into_iter().skip_while(|x| !x.is_alphanumeric()).collect();
            let initial = word.chars().count() == 1 && word.chars().all(char::is_uppercase);
            if word.contains('.') || initial || ABBREVIATIONS.contains(&word.to_lowercase().as_str()) {
                continue;
            }
        }
        out.push(chars[start..j].iter().collect::<String>().trim().to_string());
        start = j;
        if out.len() == n {
            return out;
        }
    }
    let rest: String = chars[start..].iter().collect();
    if !rest.trim().is_empty() && out.len() < n {
        out.push(rest.trim().to_string());
    }
    out
}

/// Pages nobody can larp: disambiguations, lists, and pages without a short description.
fn is_junk(title: &str, desc: &str, extract: &str) -> bool {
    let head: String = extract.chars().take(150).collect();
    desc.is_empty()
        || desc.contains("disambiguation")
        || desc.contains("same term")
        || desc.starts_with("Wikimedia list")
        || head.contains("may refer to")
        || title.starts_with("List of")
        || title.starts_with("Lists of")
}

/// The best tier an article of `len` characters qualifies for, never above the rolled one.
fn tier_for(len: usize, rolled: &Rarity) -> Option<&'static Rarity> {
    RARITIES.iter().rev().find(|r| r.min_extract <= rolled.min_extract && r.min_extract <= len)
}

/// True if any of `texts` (category names, or a headline and its blurb) is about a tragedy.
fn is_tragedy(texts: &[&str]) -> bool {
    texts.iter().any(|c| {
        let c = c.to_lowercase().replace("star wars", "");
        TRAGEDY_WORDS.iter().any(|w| c.contains(w)) || c.split(|x: char| !x.is_alphanumeric()).any(|w| TRAGEDY_WHOLE_WORDS.contains(&w))
    })
}

struct Candidate {
    title: String,
    desc: String,
    extract: String,
    url: String,
}

/// One API call. Waits out HTTP 429 a few times before giving up.
fn call(agent: &ureq::Agent, url: &str, params: &[(&str, &str)]) -> Result<Value, String> {
    for _ in 0..4 {
        let resp = agent
            .get(url)
            .header("User-Agent", USER_AGENT)
            .query_pairs(params.iter().copied())
            .call()
            .map_err(|e| format!("network error: {e}"))?;
        if resp.status().as_u16() == 429 {
            let wait = resp
                .headers()
                .get("retry-after")
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.parse::<u64>().ok())
                .unwrap_or(2)
                .clamp(1, 8);
            std::thread::sleep(Duration::from_secs(wait));
            continue;
        }
        if !resp.status().is_success() {
            return Err(format!("network error: http status {}", resp.status().as_u16()));
        }
        return resp.into_body().read_json().map_err(|e| format!("bad response: {e}"));
    }
    Err("Wikipedia is rate limiting this IP. Wait a minute and try again.".into())
}

/// Every article in `categories`, paired with the category name it came from (without "Category:").
fn category_titles(agent: &ureq::Agent, categories: &[String]) -> Result<Vec<(String, String)>, String> {
    let mut titles = Vec::new();
    for cat in categories {
        let params = [("action", "query"), ("format", "json"), ("list", "categorymembers"), ("cmtitle", cat.as_str()), ("cmnamespace", "0"), ("cmtype", "page"), ("cmlimit", "max")];
        let v = call(agent, API, &params)?;
        let label = cat.trim_start_matches("Category:");
        titles.extend(v["query"]["categorymembers"].as_array().into_iter().flatten().filter_map(|m| Some((m["title"].as_str()?.to_string(), label.to_string()))));
    }
    Ok(titles)
}

fn fetch(agent: &ureq::Agent, mode: &'static Mode, source: &Source, checked: &AtomicUsize) -> Result<Found, String> {
    let rolled = RARITIES.choose_weighted(&mut rng(), |r| r.weight).unwrap();
    if source.kind == Kind::Trending {
        return fetch_trending(agent, mode, rolled, checked);
    }
    let recent = source.kind == Kind::Recent;
    let categories = if recent { recent_categories(current_year()) } else { Vec::new() };
    let mut titles = category_titles(agent, &categories)?;
    // A page can sit in several of the categories.
    titles.sort();
    titles.dedup_by(|a, b| a.0 == b.0);
    titles.shuffle(&mut rng());
    let mut best: Option<Candidate> = None;
    let mut batches = 0;
    'search: while batches < MAX_BATCHES {
        let joined;
        let mut params = PAGE_PARAMS.to_vec();
        if recent {
            let Some(chunk) = titles.chunks(20).nth(batches) else { break };
            joined = chunk.iter().map(|(t, _)| t.as_str()).collect::<Vec<_>>().join("|");
            params.push(("titles", &joined));
        } else {
            params.extend_from_slice(RANDOM_PARAMS);
        }
        let v = match call(agent, API, &params) {
            Ok(v) => v,
            Err(_) if best.is_some() => break,
            Err(e) => return Err(e),
        };
        batches += 1;

        let mut pages: Vec<&Value> = v["query"]["pages"].as_object().map(|m| m.values().collect()).unwrap_or_default();
        pages.shuffle(&mut rng());
        checked.fetch_add(pages.len(), Ordering::Relaxed);
        for page in pages {
            let s = |k: &str| page[k].as_str().unwrap_or("").to_string();
            let (title, desc) = (s("title"), s("description"));
            let extract = s("extract").split_whitespace().collect::<Vec<_>>().join(" ");
            let cats: Vec<&str> = page["categories"].as_array().into_iter().flatten().filter_map(|c| c["title"].as_str()).collect();
            if is_junk(&title, &desc, &extract) || (recent && is_tragedy(&cats)) {
                continue;
            }
            let len = extract.chars().count();
            if best.as_ref().is_none_or(|b| len > b.extract.chars().count()) {
                best = Some(Candidate { title, desc, extract, url: s("fullurl") });
            }
            if len >= rolled.min_extract {
                break 'search;
            }
        }
        std::thread::sleep(Duration::from_millis(400));
    }
    // Keep the longest usable article and drop to the tier it qualifies for, instead of failing the roll.
    let b = best.ok_or_else(|| format!("nothing usable in {batches} batches of articles. Try again."))?;
    let rarity = tier_for(b.extract.chars().count(), rolled)
        .ok_or_else(|| format!("rolled {} but every article was too short. Try again.", rolled.name))?;
    let from = titles.iter().find(|(t, _)| *t == b.title).map(|(_, c)| format!("Picked from Wikipedia's \"{c}\""));
    Ok(finish(b, rarity, rolled, mode, from))
}

fn fetch_trending(agent: &ureq::Agent, mode: &'static Mode, rolled: &'static Rarity, checked: &AtomicUsize) -> Result<Found, String> {
    let v = call(agent, TRENDS_URL, &[("limit", "20")])?;
    let links = v.as_array().map(Vec::as_slice).unwrap_or_default();
    checked.fetch_add(links.len(), Ordering::Relaxed);
    let mut usable: Vec<Candidate> = links
        .iter()
        .filter_map(|l| {
            let s = |k: &str| l[k].as_str().unwrap_or("").split_whitespace().collect::<Vec<_>>().join(" ");
            let (title, extract, provider) = (s("title"), s("description"), s("provider_name"));
            if title.is_empty() || extract.is_empty() || is_tragedy(&[&title, &extract]) {
                return None;
            }
            let desc = if provider.is_empty() { "A trending link".to_string() } else { format!("via {provider}") };
            Some(Candidate { title, desc, extract, url: s("url") })
        })
        .collect();
    usable.shuffle(&mut rng());
    let b = usable.pop().ok_or("nothing trending right now passed the filter. Try again.")?;
    // News blurbs are short and rarely reach the rolled tier; settle for Common instead of failing.
    let rarity = tier_for(b.extract.chars().count(), rolled).unwrap_or(&RARITIES[0]);
    Ok(finish(b, rarity, rolled, mode, Some("Trending on Mastodon right now".into())))
}

fn finish(b: Candidate, rarity: &'static Rarity, rolled: &'static Rarity, mode: &'static Mode, from: Option<String>) -> Found {
    let mut r = rng();
    Found {
        from,
        facts: first_sentences(&b.extract, rarity.facts),
        title: b.title,
        desc: b.desc,
        url: b.url,
        role: ROLES.choose(&mut r).unwrap(),
        place: mode.places.choose(&mut r).unwrap(),
        mode,
        rarity,
        rolled,
        time: mode.times.choose(&mut r).unwrap(),
        dont: mode.donts.choose(&mut r).unwrap(),
        mishap: mode.mishaps.choose(&mut r).unwrap(),
    }
}

enum State {
    Idle,
    Searching(Receiver<Result<Found, String>>),
    Done(Found),
    Failed(String),
}

struct App {
    state: State,
    agent: ureq::Agent,
    mode: usize,
    source: usize,
    checked: Arc<AtomicUsize>,
    history: Vec<(String, &'static str)>,
}

impl App {
    fn new(storage: Option<&dyn eframe::Storage>) -> Self {
        let history = storage
            .and_then(|s| s.get_string(HISTORY_KEY))
            .unwrap_or_default()
            .lines()
            .filter_map(|line| {
                let (rarity, title) = line.split_once('\t')?;
                let r = RARITIES.iter().find(|r| r.name == rarity)?;
                Some((title.to_string(), r.name))
            })
            .collect();
        let agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(15)))
            .http_status_as_error(false)
            .build()
            .into();
        let mode = storage
            .and_then(|s| s.get_string(MODE_KEY))
            .and_then(|m| MODES.iter().position(|x| x.name == m))
            .unwrap_or(0);
        let source = storage
            .and_then(|s| s.get_string(SOURCE_KEY))
            .and_then(|m| SOURCES.iter().position(|x| x.name == m))
            .unwrap_or(0);
        App { state: State::Idle, agent, mode, source, checked: Arc::new(AtomicUsize::new(0)), history }
    }

    fn start(&mut self, ctx: &egui::Context) {
        let (tx, rx) = channel();
        let checked = Arc::new(AtomicUsize::new(0));
        self.checked = checked.clone();
        let agent = self.agent.clone();
        let mode = &MODES[self.mode];
        let source = &SOURCES[self.source];
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(fetch(&agent, mode, source, &checked));
            ctx.request_repaint();
        });
        self.state = State::Searching(rx);
    }
}

impl eframe::App for App {
    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        let lines: Vec<String> = self.history.iter().take(HISTORY_KEEP).map(|(t, r)| format!("{r}\t{t}")).collect();
        storage.set_string(HISTORY_KEY, lines.join("\n"));
        storage.set_string(MODE_KEY, MODES[self.mode].name.to_string());
        storage.set_string(SOURCE_KEY, SOURCES[self.source].name.to_string());
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        if let State::Searching(rx) = &self.state {
            match rx.try_recv() {
                Ok(Ok(f)) => {
                    self.history.insert(0, (f.title.clone(), f.rarity.name));
                    self.state = State::Done(f);
                }
                Ok(Err(e)) => self.state = State::Failed(e),
                Err(TryRecvError::Empty) => ui.ctx().request_repaint_after(Duration::from_millis(100)),
                Err(TryRecvError::Disconnected) => self.state = State::Failed("search thread died".into()),
            }
        }

        egui::CentralPanel::default().show(ui, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    ui.label(RichText::new("lar").size(32.0).strong());
                    ui.label(RichText::new("per").size(32.0).strong().color(ACCENT));
                });
                ui.label(RichText::new("Pulls articles from Wikipedia and trending news and turns one into a larp. No AI.").color(DIM));
                ui.add_space(12.0);

                let busy = matches!(self.state, State::Searching(_));
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Larp").color(DIM));
                    for (i, m) in MODES.iter().enumerate() {
                        ui.selectable_value(&mut self.mode, i, m.name);
                    }
                });
                ui.horizontal(|ui| {
                    ui.label(RichText::new("From").color(DIM));
                    for (i, s) in SOURCES.iter().enumerate() {
                        ui.selectable_value(&mut self.source, i, s.name);
                    }
                });
                ui.add_space(6.0);
                let label = if self.history.is_empty() { "Search for something to larp" } else { "Search again" };
                let btn = egui::Button::new(RichText::new(label).strong()).min_size(egui::vec2(0.0, 36.0));
                let clicked = ui.add_enabled(!busy, btn).on_hover_text("Space or Enter").clicked();
                let key = !busy && ui.input(|i| i.key_pressed(Key::Space) || i.key_pressed(Key::Enter));
                // One start per frame, even when Space both clicks the focused button and fires the shortcut.
                if clicked || key {
                    let ctx = ui.ctx().clone();
                    self.start(&ctx);
                }
                let checked = self.checked.load(Ordering::Relaxed);
                let status = match &self.state {
                    State::Searching(_) => format!("searching Wikipedia... checked {checked} random articles"),
                    State::Done(f) if !std::ptr::eq(f.rarity, f.rolled) => {
                        format!("rolled {} but the best of {checked} articles was {}.", f.rolled.name, f.rarity.name)
                    }
                    State::Done(_) => format!("found one after checking {checked} articles."),
                    State::Failed(e) => e.clone(),
                    State::Idle => String::new(),
                };
                ui.label(RichText::new(status).monospace().color(DIM));
                ui.horizontal_wrapped(|ui| {
                    let total: u32 = RARITIES.iter().map(|r| r.weight).sum();
                    for r in RARITIES {
                        ui.label(RichText::new(format!("{} {}%", r.name, r.weight * 100 / total)).small().color(r.color));
                    }
                });
                ui.add_space(8.0);

                let mut shown = 0;
                if let State::Done(f) = &self.state {
                    shown = 1;
                    egui::Frame::group(ui.style()).inner_margin(16.0).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(format!("◆ {}", f.rarity.name.to_uppercase())).strong().color(f.rarity.color));
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if ui.small_button("Copy").clicked() {
                                    ui.ctx().copy_text(f.as_text());
                                }
                            });
                        });
                        ui.heading(&f.title);
                        ui.label(RichText::new(&f.desc).strong().color(ACCENT));
                        if let Some(c) = &f.from {
                            ui.label(RichText::new(c).small().color(DIM));
                        }
                        ui.add_space(6.0);
                        ui.label(RichText::new(format!("{}  ·  {}  ·  {} {}{}  ·  {}", f.mode.name, f.place, f.rarity.level, "●".repeat(f.rarity.stars), "○".repeat(5 - f.rarity.stars), f.time)).color(DIM));
                        section(ui, "Your larp");
                        ui.label(f.larp());
                        section(ui, "Cheat sheet (from the source)");
                        for s in &f.facts {
                            ui.label(format!("•  {s}"));
                        }
                        section(ui, "Don't");
                        ui.label(f.dont);
                        section(ui, "If it goes wrong");
                        ui.label(f.mishap);
                        if !f.url.is_empty() {
                            section(ui, "Read more");
                            ui.hyperlink(&f.url);
                        }
                    });
                }
                if self.history.len() > shown {
                    ui.add_space(12.0);
                    let earlier = self.history[shown..].iter().take(5).map(|(t, r)| format!("{t} ({r})")).collect::<Vec<_>>().join(", ");
                    ui.label(RichText::new(format!("Earlier: {earlier}")).color(DIM));
                }
            });
        });
    }
}

fn section(ui: &mut egui::Ui, title: &str) {
    ui.add_space(10.0);
    ui.label(RichText::new(title.to_uppercase()).small().color(DIM));
}

/// Window icon: an accent-colored disc, drawn here so there is no image file to ship.
fn icon() -> egui::IconData {
    const S: usize = 64;
    let mut rgba = Vec::with_capacity(S * S * 4);
    for y in 0..S {
        for x in 0..S {
            let (dx, dy) = (x as f32 - 31.5, y as f32 - 31.5);
            let px: [u8; 4] = if dx * dx + dy * dy <= 30.0 * 30.0 { [0xff, 0x7a, 0x45, 0xff] } else { [0; 4] };
            rgba.extend_from_slice(&px);
        }
    }
    egui::IconData { rgba, width: S as u32, height: S as u32 }
}

fn main() -> eframe::Result {
    let opts = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([620.0, 720.0]).with_title("Larper").with_icon(icon()),
        ..Default::default()
    };
    eframe::run_native("Larper", opts, Box::new(|cc| {
        cc.egui_ctx.set_visuals(egui::Visuals::dark());
        Ok(Box::new(App::new(cc.storage)))
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_plain_sentences_and_stops_at_n() {
        let s = first_sentences("One is here. Two is here. Three is here.", 2);
        assert_eq!(s, ["One is here.", "Two is here."]);
    }

    #[test]
    fn keeps_abbreviations_and_initials_together() {
        let text = "Mr. Smith moved to St. Louis in 1990. He joined the U.S. Army. J. R. R. Tolkien liked him.";
        assert_eq!(
            first_sentences(text, 5),
            ["Mr. Smith moved to St. Louis in 1990.", "He joined the U.S. Army.", "J. R. R. Tolkien liked him."]
        );
    }

    #[test]
    fn splits_on_question_exclamation_and_quotes() {
        let s = first_sentences("Why not? Because! He said \"Go.\" Then left.", 5);
        assert_eq!(s, ["Why not?", "Because!", "He said \"Go.\"", "Then left."]);
    }

    #[test]
    fn returns_text_without_terminator() {
        assert_eq!(first_sentences("no end here", 3), ["no end here"]);
    }

    #[test]
    fn tier_never_exceeds_roll_and_drops_to_fit() {
        let legendary = &RARITIES[4];
        assert_eq!(tier_for(1200, legendary).unwrap().name, "Legendary");
        assert_eq!(tier_for(600, legendary).unwrap().name, "Rare");
        assert_eq!(tier_for(1200, &RARITIES[0]).unwrap().name, "Common");
        assert!(tier_for(100, legendary).is_none());
    }

    /// Hits the real Wikipedia API: `cargo test -- --ignored`.
    #[test]
    #[ignore]
    fn live_fetch_finds_an_article() {
        let agent: ureq::Agent = ureq::Agent::config_builder().http_status_as_error(false).build().into();
        for source in SOURCES {
            let f = fetch(&agent, &MODES[1], source, &AtomicUsize::new(0)).expect(source.name);
            assert!(!f.title.is_empty() && !f.facts.is_empty() && f.url.starts_with("https://"), "{}", source.name);
            assert!(f.rarity.min_extract <= f.rolled.min_extract);
            assert_eq!(f.from.is_some(), source.kind != Kind::Random, "{}", source.name);
        }
    }

    #[test]
    fn every_mode_can_roll_and_names_its_verb() {
        for m in MODES {
            assert!(!m.places.is_empty() && !m.times.is_empty() && !m.donts.is_empty() && !m.mishaps.is_empty(), "{}", m.name);
            let f = Found {
                title: "Brie".into(), desc: "cheese".into(), facts: vec![], url: String::new(),
                role: ROLES[0], place: m.places[0], mode: m, rarity: &RARITIES[0], rolled: &RARITIES[0],
                time: m.times[0], dont: m.donts[0], mishap: m.mishaps[0], from: None,
            };
            assert!(f.larp().starts_with(&format!("{} {}", m.verb, ROLES[0])));
        }
    }

    #[test]
    fn finds_the_year_from_days() {
        assert_eq!(year_from_days(0), 1970);
        assert_eq!(year_from_days(20_453), 2025); // 2025-12-31
        assert_eq!(year_from_days(20_454), 2026); // 2026-01-01
        assert_eq!(year_from_days(-1), 1969);
        assert_eq!(recent_categories(2026)[0], "Category:Internet memes introduced in 2025");
        assert_eq!(recent_categories(2026).len(), 2 * RECENT_CATEGORIES.len());
    }

    #[test]
    fn spots_tragedies_by_category() {
        assert!(is_tragedy(&["Category:2025 mass shootings in the United States"]));
        assert!(is_tragedy(&["Category:Internet memes introduced in 2025", "Category:2025 deaths"]));
        assert!(!is_tragedy(&["Category:Internet memes introduced in 2025", "Category:Viral videos", "Category:Award winners", "Category:Warner Bros. films", "Category:Star Wars concepts"]));
        assert!(is_tragedy(&["Category:Memes related to the Russo-Ukrainian war"]));
        assert!(is_tragedy(&["Al Leong, martial artist in 'Die Hard', dies at 74", "He was a stuntman."]));
        assert!(!is_tragedy(&["New studies of bee bodies", "The deadline moved."]));
    }

    #[test]
    fn rejects_disambiguation_and_lists() {
        assert!(is_junk("Mercury", "Topics referred to by the same term", "Mercury may refer to: a planet"));
        assert!(is_junk("Foo", "a thing", "Foo may refer to: bar"));
        assert!(is_junk("List of cheeses", "Wikimedia list article", "x"));
        assert!(is_junk("Foo", "", "x"));
        assert!(!is_junk("Brie", "French cheese", "Brie is a soft cheese."));
    }
}
