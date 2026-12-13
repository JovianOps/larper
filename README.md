# larper

Larper finds something for you to larp. Press a button and it pulls articles from Wikipedia or trending news, picks one, and turns it into a role to play. There is no AI. The cheat sheet is copied from the article itself, and the rest is rolled from small hand-written lists.

## How it works

1. A rarity tier is rolled: Common 50%, Uncommon 28%, Rare 14%, Epic 6%, Legendary 2%.
2. One request to the Wikipedia API returns 20 articles with their intro text and short description. With **From: Anything** they are random articles from all of Wikipedia. With **From: Last year & this year** they come from Wikipedia's "Internet memes introduced in *year*", "*year* in Internet culture", and "*year* YouTube videos" categories for the current and previous year, worked out from your clock. With **From: Trending now** it takes one of the 20 links most shared on Mastodon (mastodon.social) right now; those blurbs are short, so they usually land as Common.
3. Lists, disambiguation pages, and articles without a description are skipped. In the recent source, pages Wikipedia files under deaths, killings, attacks, disasters, wars, and similar tragedies are skipped too, and in the trending source so are headlines and blurbs that use those words: larping those would mean faking a link to real victims. The first article long enough for the rolled tier wins. Up to 4 batches are tried.
4. If no article is long enough, the longest one found is used and the tier drops to the one it qualifies for. The status line says so.
5. The result shows a role, a place, a duration, an intensity, the first few sentences of the article as a cheat sheet, a rule not to break, what to do if it goes wrong, and a link to read more.

Rarer tiers only accept longer articles, so they give you more material, show more facts, and demand a harder performance. They also take more searching to find, so a rare roll can drop to a lower tier. Searching again rolls a new tier.

| Tier | Chance | Intensity | Facts | Minimum article length |
|---|---|---|---|---|
| Common | 50% | Gentle | 3 | 250 characters |
| Uncommon | 28% | Casual | 4 | 400 |
| Rare | 14% | Committed | 5 | 550 |
| Epic | 6% | Method actor | 6 | 750 |
| Legendary | 2% | Unhinged | 8 | 1000 |

## Download

Get a build from the [latest release](../../releases/latest): `larper.exe` for Windows, `larper-linux-x86_64` for Linux, or `larper-macos-arm64` for Apple silicon Macs. Each is a single file with no installer and needs an internet connection. The macOS build is unsigned: right-click it and choose Open the first time. On Linux, run `chmod +x` on it first.

There is also a web version in `index.html` that runs in any browser with the same rules.

## Use

- Pick **Real life** or **Social media** above the search button. Social media larps happen in a post, thread, or comment section, with their own places, durations, rules, and mishaps. Your choice is remembered.
- Pick **Anything**, **Last year & this year**, or **Trending now** to choose where articles come from. This choice is remembered too.
- Space or Enter searches again.
- **Copy** puts the whole larp on the clipboard as text.
- Your last 50 finds are remembered between runs.

## Build from source

You need Rust and, on Windows, the Visual Studio Build Tools with the C++ workload.

```
cargo run --release
```

Run it from PowerShell or cmd. Git Bash puts its own `link` command ahead of the MSVC linker and the build fails.

Run the tests with `cargo test`. `cargo test -- --ignored` also runs a test that calls the real Wikipedia API.

The release binary is `target/release/larper.exe`. Pushing a tag that starts with `v` (for example `v0.2.0`) builds Windows, Linux, and macOS binaries on GitHub Actions and attaches them to a release. Every push and pull request runs clippy and the tests.

## About

Larper is built with Rust and [egui](https://github.com/emilk/egui) through `eframe`. Articles come from the English Wikipedia API and are the work of Wikipedia contributors, under CC BY-SA. `index.html` is the web version. It follows the same rules as `src/main.rs`, so change both together.

## Limits

- Wikipedia rate limits heavy use. If it answers with HTTP 429, larper waits and retries, then stops with a message.
- Random articles are often villages, minor places, or obscure people, so some picks are dull. Search again.
