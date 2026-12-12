#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use eframe::egui::{self, Color32, RichText};
use rand::rng;
use rand::seq::{IndexedRandom, SliceRandom};
use serde_json::Value;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::Arc;
use std::time::Duration;

const API_URL: &str = "https://en.wikipedia.org/w/api.php?action=query&format=json&generator=random&grnnamespace=0&grnlimit=20&prop=extracts%7Cdescription%7Cinfo&exintro=1&explaintext=1&exlimit=max&inprop=url";
const MAX_BATCHES: usize = 6;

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
const PLACES: &[&str] = &["at a coffee shop", "at a family dinner", "on a long train ride", "at a house party", "in a waiting room", "at a wedding", "on a video call", "in a group chat", "at the gym", "at a library", "while queueing for anything"];
const TIMES: &[&str] = &["10 minutes", "30 minutes", "one hour", "a whole afternoon", "one evening", "until someone notices"];

const ACCENT: Color32 = Color32::from_rgb(0xff, 0x7a, 0x45);
const DIM: Color32 = Color32::from_rgb(0x9a, 0x92, 0x85);

struct Found {
    title: String,
    desc: String,
    facts: Vec<String>,
    url: String,
    role: &'static str,
    place: &'static str,
    rarity: &'static Rarity,
    time: &'static str,
}

fn first_sentences(text: &str, n: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let chars: Vec<char> = text.chars().collect();
    for (i, &c) in chars.iter().enumerate() {
        cur.push(c);
        let end = c == '.' && chars.get(i + 1).is_some_and(|x| x.is_whitespace())
            && chars.get(i + 2).is_some_and(|x| x.is_uppercase())
            && cur.trim().chars().rev().nth(1).is_some_and(|p| p.is_lowercase() || p.is_ascii_digit() || p == ')');
        if end {
            out.push(cur.trim().to_string());
            cur.clear();
            if out.len() == n {
                return out;
            }
        }
    }
    if !cur.trim().is_empty() && out.len() < n {
        out.push(cur.trim().to_string());
    }
    out
}

fn fetch(checked: &AtomicUsize) -> Result<Found, String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(15)))
        .http_status_as_error(false)
        .build()
        .into();
    let rarity = RARITIES.choose_weighted(&mut rng(), |r| r.weight).unwrap();
    let mut rate_limited = 0;
    let mut batches = 0;
    while batches < MAX_BATCHES {
        let resp = agent
            .get(API_URL)
            .header("User-Agent", "larper/0.1")
            .call()
            .map_err(|e| format!("network error: {e}"))?;
        if resp.status().as_u16() == 429 {
            rate_limited += 1;
            if rate_limited > 3 {
                return Err("Wikipedia is rate limiting this IP. Wait a minute and try again.".into());
            }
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
        let v: Value = resp.into_body().read_json().map_err(|e| format!("bad response: {e}"))?;
        batches += 1;

        let mut pages: Vec<&Value> = v["query"]["pages"].as_object().map(|m| m.values().collect()).unwrap_or_default();
        pages.shuffle(&mut rng());
        checked.fetch_add(pages.len(), Ordering::Relaxed);
        for page in pages {
            let s = |k: &str| page[k].as_str().unwrap_or("").to_string();
            let (title, desc) = (s("title"), s("description"));
            let extract = s("extract").split_whitespace().collect::<Vec<_>>().join(" ");
            let junk = desc.is_empty()
                || desc.contains("disambiguation")
                || extract.chars().count() < rarity.min_extract
                || title.starts_with("List of")
                || title.starts_with("Lists of");
            if junk {
                continue;
            }
            let mut r = rng();
            return Ok(Found {
                title,
                desc,
                facts: first_sentences(&extract, rarity.facts),
                url: s("fullurl"),
                role: ROLES.choose(&mut r).unwrap(),
                place: PLACES.choose(&mut r).unwrap(),
                rarity,
                time: TIMES.choose(&mut r).unwrap(),
            });
        }
        std::thread::sleep(Duration::from_millis(400));
    }
    Err(format!("rolled {} but nothing matched in {MAX_BATCHES} batches. Try again.", rarity.name))
}

enum State {
    Idle,
    Searching(Receiver<Result<Found, String>>),
    Done(Found),
    Failed(String),
}

struct App {
    state: State,
    checked: Arc<AtomicUsize>,
    history: Vec<(String, &'static str)>,
}

impl App {
    fn start(&mut self, ctx: &egui::Context) {
        let (tx, rx) = channel();
        let checked = Arc::new(AtomicUsize::new(0));
        self.checked = checked.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(fetch(&checked));
            ctx.request_repaint();
        });
        self.state = State::Searching(rx);
    }
}

impl eframe::App for App {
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
                ui.label(RichText::new("Pulls random Wikipedia articles and turns one into a larp. No AI.").color(DIM));
                ui.add_space(12.0);

                let busy = matches!(self.state, State::Searching(_));
                let label = if self.history.is_empty() { "Search for something to larp" } else { "Search again" };
                let btn = egui::Button::new(RichText::new(label).strong()).min_size(egui::vec2(0.0, 36.0));
                if ui.add_enabled(!busy, btn).clicked() {
                    let ctx = ui.ctx().clone();
                    self.start(&ctx);
                }
                let status = match &self.state {
                    State::Searching(_) => format!("searching Wikipedia... checked {} random articles", self.checked.load(Ordering::Relaxed)),
                    State::Done(_) => format!("found one after checking {} articles.", self.checked.load(Ordering::Relaxed)),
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

                if let State::Done(f) = &self.state {
                    egui::Frame::group(ui.style()).inner_margin(16.0).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(RichText::new(format!("◆ {}", f.rarity.name.to_uppercase())).strong().color(f.rarity.color));
                        ui.heading(&f.title);
                        ui.label(RichText::new(&f.desc).strong().color(ACCENT));
                        ui.add_space(6.0);
                        ui.label(RichText::new(format!("{}  ·  {} {}{}  ·  {}", f.place, f.rarity.level, "●".repeat(f.rarity.stars), "○".repeat(5 - f.rarity.stars), f.time)).color(DIM));
                        section(ui, "Your larp");
                        ui.label(format!("Be {} {} {}, for {}. Commit at {} intensity.", f.role, f.title, f.place, f.time, f.rarity.level.to_lowercase()));
                        section(ui, "Cheat sheet (from the article)");
                        for s in &f.facts {
                            ui.label(format!("•  {s}"));
                        }
                        if !f.url.is_empty() {
                            section(ui, "Read more");
                            ui.hyperlink(&f.url);
                        }
                    });
                    if self.history.len() > 1 {
                        ui.add_space(12.0);
                        let earlier = self.history[1..].iter().take(5).map(|(t, r)| format!("{t} ({r})")).collect::<Vec<_>>().join(", ");
                        ui.label(RichText::new(format!("Earlier: {earlier}")).color(DIM));
                    }
                }
            });
        });
    }
}

fn section(ui: &mut egui::Ui, title: &str) {
    ui.add_space(10.0);
    ui.label(RichText::new(title.to_uppercase()).small().color(DIM));
}

fn main() -> eframe::Result {
    let opts = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([620.0, 720.0]).with_title("Larper"),
        ..Default::default()
    };
    eframe::run_native("Larper", opts, Box::new(|cc| {
        cc.egui_ctx.set_visuals(egui::Visuals::dark());
        Ok(Box::new(App { state: State::Idle, checked: Arc::new(AtomicUsize::new(0)), history: Vec::new() }))
    }))
}
