# larper

Larper finds something for you to larp. Press a button and it pulls random Wikipedia articles, picks one, and turns it into a role to play. There is no AI. The cheat sheet is copied from the article itself, and the rest is rolled from small hand-written lists.

## How it works

1. A rarity tier is rolled: Common 50%, Uncommon 28%, Rare 14%, Epic 6%, Legendary 2%.
2. One request to the Wikipedia API returns 20 random articles with their intro text and short description.
3. Articles that are too short for the rolled tier, lists, disambiguation pages, and articles without a description are skipped. Up to 6 batches are tried.
4. The result shows a role, a place, a duration, an intensity, and the first few sentences of the article as a cheat sheet, with a link to read more.

Rarer tiers only accept longer articles, so they give you more material, show more facts, and demand a harder performance. They also take more searching to find, and sometimes nothing matches. Searching again rolls a new tier.

| Tier | Chance | Intensity | Facts | Minimum article length |
|---|---|---|---|---|
| Common | 50% | Gentle | 3 | 250 characters |
| Uncommon | 28% | Casual | 4 | 400 |
| Rare | 14% | Committed | 5 | 550 |
| Epic | 6% | Method actor | 6 | 750 |
| Legendary | 2% | Unhinged | 8 | 1000 |

## Download

Get `larper.exe` from the [latest release](../../releases/latest). It is a single Windows file. It needs an internet connection and has no installer.

## Build from source

You need Rust and, on Windows, the Visual Studio Build Tools with the C++ workload.

```
cargo run --release
```

Run it from PowerShell or cmd. Git Bash puts its own `link` command ahead of the MSVC linker and the build fails.

The release binary is `target/release/larper.exe`. Pushing a tag that starts with `v` (for example `v0.2.0`) builds it on GitHub Actions and attaches it to a release.

## About

Larper is built with Rust and [egui](https://github.com/emilk/egui) through `eframe`. Articles come from the English Wikipedia API and are the work of Wikipedia contributors, under CC BY-SA. `index.html` is an older web prototype that uses a fixed list instead of Wikipedia.

## Limits

- Wikipedia rate limits heavy use. If it answers with HTTP 429, larper waits and retries, then stops with a message.
- Random articles are often villages, minor places, or obscure people, so some picks are dull. Search again.
