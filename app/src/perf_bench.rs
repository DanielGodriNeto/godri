//! Hot-path microbenchmarks for router, rules, blocker, cosmetics, scriptlets,
//! site_prefs, and https_only. Run with:
//! `cargo test --release -p godri perf_bench -- --ignored --nocapture`

use std::collections::HashSet;
use std::hint::black_box;
use std::time::Instant;

use crate::blocker::{build_engine, hiding_css, Blocker, ImageMode, Kind, Lists, Load, Mode, PageGuard};
use crate::cosmetic::{inject_script, parse_collected};
use crate::engine::EngineKind;
use crate::https_only::Upgrader;
use crate::router::pick_engine;
use crate::rules::Rules;
use crate::settings::EnginePolicy;
use crate::site_actions::drops_for_site;
use crate::site_prefs::SitePrefs;

fn bench_ns(name: &str, iters: usize, batch: usize, mut f: impl FnMut(usize)) {
    for i in 0..iters.min(200) * batch {
        f(i);
    }
    let mut samples = Vec::with_capacity(iters);
    let mut seq = 0usize;
    for _ in 0..iters {
        let t0 = Instant::now();
        for _ in 0..batch {
            f(seq);
            seq += 1;
        }
        samples.push((t0.elapsed().as_nanos() as f64) / (batch as f64));
    }
    samples.sort_by(|a, b| a.total_cmp(b));
    let p50 = samples[samples.len() / 2];
    let p95 = samples[(samples.len() * 95) / 100];
    let mean = samples.iter().sum::<f64>() / (samples.len() as f64);
    eprintln!("[bench] {name:<44} mean={mean:>9.1} ns  p50={p50:>9.1} ns  p95={p95:>9.1} ns");
}

fn sample_lists() -> Lists {
    let mut ads = String::with_capacity(128 * 1024);
    let mut privacy = String::with_capacity(64 * 1024);
    let mut ubo = String::with_capacity(64 * 1024);
    ads.push_str("[Adblock Plus 2.0]\n");
    privacy.push_str("[Adblock Plus 2.0]\n");
    ubo.push_str("[Adblock Plus 2.0]\n");
    for i in 0..2000 {
        ads.push_str(&format!("||ad{i}.doubleclick.net^\n||banner{i}.ads.example.com/js/\n##.ad-slot-{i}\n##div[data-ad-id=\"slot{i}\"]\n"));
        privacy.push_str(&format!("||tracker{i}.analytics.example^$third-party\n||metrics{i}.example.org/collect$script,xhr\n"));
    }
    ads.push_str("youtube.com##ytd-ad-slot-renderer\nyoutube.com##.ytp-ad-overlay-container\nyoutube.com##+js(set-constant, ytInitialPlayerResponse.adPlacements, undefined)\n");
    ubo.push_str("youtube.com##+js(set-constant, ytInitialPlayerResponse.adPlacements, undefined)\nyoutube.com##+js(aopr, ytplayer.config)\n");
    Lists {
        ads: Some(ads),
        privacy: Some(privacy),
        ubo: vec![ubo],
        fallback: "||fallback.example^\n".into(),
    }
}

#[test]
#[ignore]
fn run_hot_path_benchmarks() {
    let empty_rules = Rules::default();
    let mut pop_rules = Rules::default();
    for i in 0..50 {
        pop_rules.remember(&format!("https://site{i}.example.com/"), if i % 2 == 0 { EngineKind::Chromium } else { EngineKind::Servo });
    }

    let yt_urls = [
        "https://www.youtube.com/watch?v=dQw4w9WgXcQ",
        "https://m.youtube.com/feed/subscriptions",
        "https://docs.google.com/document/d/123",
        "https://en.wikipedia.org/wiki/Rust_(programming_language)",
        "https://notyoutube.com/watch",
    ];

    bench_ns("router::pick_engine(Auto, empty_rules, yt)", 2_000, 100, |i| {
        black_box(pick_engine(black_box(yt_urls[i % yt_urls.len()]), &empty_rules, EnginePolicy::Auto));
    });
    bench_ns("router::pick_engine(Auto, 50_rules, miss)", 2_000, 100, |i| {
        black_box(pick_engine(black_box(yt_urls[i % yt_urls.len()]), &pop_rules, EnginePolicy::Auto));
    });
    bench_ns("router::pick_engine(Auto, 50_rules, hit)", 2_000, 100, |_| {
        black_box(pick_engine(black_box("https://www.site12.example.com/watch"), &pop_rules, EnginePolicy::Auto));
    });
    bench_ns("router::pick_engine(Servo, 50_rules, yt)", 2_000, 100, |_| {
        black_box(pick_engine(black_box("https://www.youtube.com/watch?v=1"), &pop_rules, EnginePolicy::Servo));
    });
    bench_ns("rules::Rules::get(empty)", 2_000, 100, |_| {
        black_box(empty_rules.get(black_box("https://www.youtube.com/watch?v=1")));
    });
    bench_ns("rules::Rules::get(50_rules, miss)", 2_000, 100, |_| {
        black_box(pop_rules.get(black_box("https://www.youtube.com/watch?v=1")));
    });

    let off_blocker = Blocker::default();
    let lists = sample_lists();
    let ads_blocker = Blocker::default();
    ads_blocker.configure(Mode::Ads, HashSet::new());
    ads_blocker.install(Mode::Ads, build_engine(Mode::Ads, &lists).unwrap());

    let allow_20: HashSet<String> = (0..20).map(|i| format!("allowed{i}.example.com")).collect();
    let ads_allow_blocker = Blocker::default();
    ads_allow_blocker.configure(Mode::Ads, allow_20);
    ads_allow_blocker.install(Mode::Ads, build_engine(Mode::Ads, &lists).unwrap());

    let page = "https://www.youtube.com/watch?v=dQw4w9WgXcQ";
    let sub_reqs = [
        ("https://www.youtube.com/s/player/abc/base.js", Kind::Script),
        ("https://i.ytimg.com/vi/dQw4w9WgXcQ/hqdefault.jpg", Kind::Image),
        ("https://ad42.doubleclick.net/pagead/js/lidar.js", Kind::Script),
        ("https://tracker99.analytics.example/collect?v=2", Kind::Xhr),
        ("https://www.youtube.com/youtubei/v1/player", Kind::Xhr),
    ];

    bench_ns("blocker::blocks(Mode::Off)", 2_000, 100, |i| {
        let (u, k) = sub_reqs[i % sub_reqs.len()];
        black_box(off_blocker.blocks(black_box(u), black_box(page), k));
    });
    bench_ns("blocker::blocks(Ads, empty_allow)", 1_000, 20, |i| {
        let (u, k) = sub_reqs[i % sub_reqs.len()];
        black_box(ads_blocker.blocks(black_box(u), black_box(page), k));
    });
    bench_ns("blocker::blocks(Ads, 20_allow)", 1_000, 20, |i| {
        let (u, k) = sub_reqs[i % sub_reqs.len()];
        black_box(ads_allow_blocker.blocks(black_box(u), black_box("https://sub.www.youtube.com/watch"), k));
    });

    let guard = PageGuard::default();
    guard.navigating(page);
    bench_ns("PageGuard::should_drop(Ads, repeated_reqs)", 1_000, 50, |i| {
        let (u, k) = sub_reqs[i % sub_reqs.len()];
        black_box(guard.should_drop(&ads_blocker, black_box(u), Some(black_box(page)), Load::Resource(k)));
    });
    bench_ns("PageGuard::should_drop(Off)", 2_000, 100, |i| {
        let (u, k) = sub_reqs[i % sub_reqs.len()];
        black_box(guard.should_drop(&off_blocker, black_box(u), Some(black_box(page)), Load::Resource(k)));
    });

    let classes: Vec<String> = (0..1000).map(|i| if i % 50 == 0 { format!("ad-slot-{i}") } else { format!("yt-ui-elem-{i}") }).collect();
    let ids: Vec<String> = (0..500).map(|i| format!("yt-id-{i}")).collect();
    let selectors: Vec<String> = (0..3000).map(|i| format!(".ad-slot-{i}")).collect();

    bench_ns("blocker::cosmetic_css(Ads, site_only)", 1_000, 1, |_| {
        black_box(ads_blocker.cosmetic_css(black_box(page), None));
    });
    bench_ns("blocker::cosmetic_css(Ads, 1500_classes_ids)", 400, 1, |_| {
        black_box(ads_blocker.cosmetic_css(black_box(page), Some((&classes, &ids))));
    });
    bench_ns("blocker::hiding_css(3000_selectors)", 200, 1, |_| {
        black_box(hiding_css(selectors.clone()));
    });
    bench_ns("blocker::scriptlet_js(Ads, yt)", 1_000, 1, |_| {
        black_box(ads_blocker.scriptlet_js(black_box(page)));
    });

    let collected_inner = serde_json::json!({"c": classes, "i": ids}).to_string();
    let collected_answer = serde_json::to_string(&collected_inner).unwrap();
    bench_ns("cosmetic::parse_collected(1500_items)", 400, 1, |_| {
        black_box(parse_collected(black_box(&collected_answer)));
    });
    let sample_css = hiding_css(selectors);
    bench_ns("cosmetic::inject_script(3000_rules)", 400, 1, |_| {
        black_box(inject_script(1, black_box(&sample_css)));
    });

    let empty_sites = SitePrefs::default();
    let mut pop_sites = SitePrefs::default();
    for i in 0..50 {
        pop_sites.update(&format!("site{i}.example.com"), |p| {
            p.images = (i % 3 == 0).then_some(ImageMode::All);
            p.no_scripts = i % 4 == 0;
        });
    }
    bench_ns("site_actions::drops_for_site(empty_prefs)", 2_000, 100, |_| {
        black_box(drops_for_site(&empty_sites, Some(black_box(page)), black_box("https://i.ytimg.com/x/hq.jpg"), Load::Resource(Kind::Image)));
    });
    bench_ns("site_actions::drops_for_site(50_sites, miss)", 2_000, 100, |_| {
        black_box(drops_for_site(&pop_sites, Some(black_box(page)), black_box("https://i.ytimg.com/x/hq.jpg"), Load::Resource(Kind::Image)));
    });

    let mut upgrader = Upgrader::default();
    bench_ns("https_only::Upgrader::decide(https)", 2_000, 100, |_| {
        black_box(upgrader.decide(black_box("https://www.youtube.com/watch?v=1")));
    });
}
