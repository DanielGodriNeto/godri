//! Deterministic property tests for private-tab, agent-tab and tab-policy invariants (#118, #121).

use std::time::{Duration, Instant};

use crate::agent::rules as scope;
use crate::closed::{ClosedStack, ClosedTab};
use crate::engine::EngineKind;
use crate::gesture::ViewRole;
use crate::hibernate;
use crate::library::Library;
use crate::proptest::check;
use crate::reuse::Reuse;
use crate::saved_sessions::{self, SavedSessions};
use crate::session::{Session, SessionTab};
use crate::site_prefs::SitePrefs;
use crate::tab_policy::{self, CloseTo, NewTabAt, Remaining};
use crate::tabs::private::tests::{blank, Fake};

use super::*;

#[test]
fn prop_private_and_agent_tabs_never_emit_history_events() {
    check("private_agent_no_history", 0x118_0001, 400, |rng| {
        let private = rng.gen_bool();
        let is_agent = rng.gen_bool();
        let same_url = rng.gen_bool();
        let same_title = rng.gen_bool();
        let is_blank = rng.gen_range(5) == 0;
        let is_internal_url = !is_blank && rng.gen_range(5) == 0;

        let init_url = "https://init.example/";
        let target_url: &'static str = if same_url {
            init_url
        } else if is_blank {
            "about:blank"
        } else if is_internal_url {
            "godri://settings"
        } else {
            "https://visited.example/secret"
        };
        let target_title: &'static str = if same_title { init_url } else { "Secret Title" };

        let mut tab = blank(1, init_url, private);
        if is_agent {
            tab.agent = Some(AgentTab::default());
        }
        tab.engine = Some(Box::new(Fake { url: target_url, title: target_title }));

        let mut out = Refresh::default();
        refresh_tab(&mut tab, &mut out);

        if private || is_agent {
            if !out.events.is_empty() {
                return Err("private or agent tab emitted history event".into());
            }
        }
        let mut lib = Library::default();
        for ev in out.events {
            match ev {
                PageEvent::Committed { url, title } => {
                    lib.record_visit(&url, &title, 100);
                }
                PageEvent::Retitled { url, title } => {
                    lib.retitle(&url, &title);
                }
            }
        }
        for entry in &lib.history {
            if entry.url == "about:blank" || is_internal(&entry.url) || entry.url.is_empty() {
                return Err(format!("disallowed URL reached history: {}", entry.url));
            }
        }
        Ok(())
    });
}

#[test]
fn prop_session_never_leaks_private_or_agent_tabs() {
    check("session_isolation", 0x118_0002, 300, |rng| {
        let count = 1 + rng.gen_range(20);
        let mut tabs = Vec::with_capacity(count);
        let mut secret_urls = Vec::new();
        let workspaces = vec!["Geral".to_string(), "Estudos".to_string(), scope::WORKSPACE.to_string()];

        for idx in 0..count {
            let id = (idx + 1) as u32;
            let private = rng.gen_bool();
            let is_agent = rng.gen_bool();
            let url = format!("https://tab-{id}.example/p{idx}");
            let mut tab = blank(id, &url, private);
            tab.pinned = rng.gen_bool();
            tab.workspace = rng.choose(&workspaces).clone();
            if is_agent {
                tab.agent = Some(AgentTab::default());
            }
            if private || is_agent {
                secret_urls.push(url);
            }
            tabs.push(tab);
        }
        let active = rng.gen_range(count + 2);
        let session = session_of(&tabs, active, &workspaces);

        if session.workspaces.iter().any(|w| w == scope::WORKSPACE) {
            return Err("agent workspace leaked into session.workspaces".into());
        }
        for st in &session.tabs {
            if secret_urls.contains(&st.url) {
                return Err(format!("private or agent tab leaked into session: {}", st.url));
            }
        }
        if session.tabs.is_empty() {
            if session.active != 0 {
                return Err("empty session must have active == 0".into());
            }
        } else if session.active >= session.tabs.len() {
            return Err(format!("session.active {} >= len {}", session.active, session.tabs.len()));
        } else if let Some(front) = tabs.get(active) {
            if !front.private && front.agent.is_none() && session.tabs[session.active].url != front.url {
                return Err("session.active did not follow saved active tab".into());
            }
        }

        // Also verify SavedSessions + scoped filtering over arbitrary URLs.
        let mut saved = SavedSessions::default();
        let mut raw_tabs: Vec<SessionTab> = session.tabs.clone();
        raw_tabs.push(SessionTab {
            url: "javascript:alert(1)".into(),
            title: "bad".into(),
            pinned: false,
            group: None,
            group_suggested: false,
            group_locked: false,
            workspace: "Geral".into(),
        });
        raw_tabs.push(SessionTab {
            url: "file:///C:/secret.txt".into(),
            title: "bad2".into(),
            pinned: false,
            group: None,
            group_suggested: false,
            group_locked: false,
            workspace: "Geral".into(),
        });
        let polluted = Session { tabs: raw_tabs, active: rng.gen_range(count + 4), workspaces: session.workspaces.clone() };
        if saved.save("snap", &polluted, 1) {
            let got = saved.get(saved.items()[0].id).unwrap();
            if got.tabs.iter().any(|t| t.url.starts_with("javascript:") || t.url.starts_with("file:")) {
                return Err("disallowed scheme survived SavedSessions::save".into());
            }
            if !got.tabs.is_empty() && got.active >= got.tabs.len() {
                return Err("SavedSessions produced out-of-bounds active".into());
            }
            let part = saved_sessions::scoped(got, Some("Geral"));
            if part.tabs.iter().any(|t| t.workspace != "Geral") {
                return Err("scoped session kept wrong workspace".into());
            }
            if !part.tabs.is_empty() && part.active >= part.tabs.len() {
                return Err("scoped session produced out-of-bounds active".into());
            }
        }
        Ok(())
    });
}

#[test]
fn prop_private_tabs_never_feed_reopen_layout_thumbs_cookies_or_grouping() {
    check("private_isolation_surfaces", 0x118_0003, 400, |rng| {
        let count = 1 + rng.gen_range(10);
        let mut tabs = Vec::with_capacity(count);
        let mut ids = Vec::with_capacity(count);
        let mut private_urls = Vec::new();
        let cookies = vec!["sid=secret".to_string(), "csrf=tok".to_string()];

        for idx in 0..count {
            let id = (idx + 1) as u32;
            let private = rng.gen_bool();
            let is_agent = rng.gen_bool();
            let internal = rng.gen_range(4) == 0;
            let url = if internal {
                let scheme = if rng.gen_bool() { "godri" } else { "tandem" };
                format!("{scheme}://page-{id}")
            } else {
                format!("https://site-{id}.example/")
            };
            let mut tab = blank(id, &url, private);
            if is_agent {
                tab.agent = Some(AgentTab::default());
            }
            if private {
                private_urls.push(url.clone());
                if closed_entry(&tab, true).is_some() {
                    return Err("private tab entered closed_entry".into());
                }
                if may_thumbnail(&tab) || may_remember_site(&tab) || teaches_grouping(&tab) {
                    return Err("private tab allowed thumbnail, site-memory or grouping".into());
                }
                if !carried_cookies(&tab, &cookies).is_empty() {
                    return Err("private tab carried cookies".into());
                }
                if remembers_engine_choice(tab.persists()) {
                    return Err("private tab remembered engine choice".into());
                }
                if !child_is_private(&tab) {
                    return Err("child of private tab was not private".into());
                }
                if engine_for(&tab, EngineKind::Servo) != EngineKind::Chromium {
                    return Err("private tab used Servo instead of Chromium".into());
                }
            }
            if is_agent {
                if role_of(&tab) != ViewRole::Agent {
                    return Err("agent tab lost ViewRole::Agent".into());
                }
                if may_thumbnail(&tab) || may_remember_site(&tab) {
                    return Err("agent tab allowed thumbnail or site-memory".into());
                }
            } else if private && role_of(&tab) != ViewRole::Private {
                return Err("private tab lost ViewRole::Private".into());
            }
            ids.push(id);
            tabs.push(tab);
        }
        rng.shuffle(&mut ids);
        let laid = layout_urls(&tabs, &ids);
        if laid.iter().any(|u| private_urls.contains(u)) {
            return Err("private URL leaked into layout_urls".into());
        }
        Ok(())
    });
}

#[test]
fn prop_reuse_zoom_and_hibernation_respect_isolation() {
    check("reuse_zoom_hibernate_isolation", 0x118_0004, 400, |rng| {
        let mut reuse = Reuse::default();
        let make_tab = |id: u32, priv_flag: bool, agent_flag: bool, host: &str| {
            let mut t = blank(id, &format!("https://{host}/"), priv_flag);
            if agent_flag {
                t.agent = Some(AgentTab::default());
            }
            t
        };

        // Switches involving only private or agent tabs must teach Reuse nothing.
        let p1 = make_tab(1, true, false, "priv-alpha.example");
        let a1 = make_tab(2, false, true, "agent-beta.example");
        note_switch_between(&mut reuse, Some(&p1), Some(&a1), 20_000);
        note_switch_between(&mut reuse, Some(&a1), Some(&p1), 20_000);
        if reuse.take_dirty() || reuse.len() != 0 {
            return Err("Reuse learned from private/agent switch".into());
        }

        // Mixed switch: only the normal tab's domain may be recorded.
        let n1 = make_tab(3, false, false, "normal-gamma.example");
        note_switch_between(&mut reuse, Some(&n1), Some(&p1), 20_000);
        if reuse.probability("https://priv-alpha.example/") != crate::reuse::NEUTRAL {
            return Err("Reuse recorded private site on mixed switch".into());
        }

        // SitePrefs zoom never alters agent tabs; SitePrefs zoom clamps cleanly.
        let mut sites = SitePrefs::default();
        let z = if rng.gen_range(10) == 0 {
            f64::NAN
        } else {
            (rng.gen_range_u64(1, 1000) as f64) / 100.0
        };
        sites.set_zoom("agent-beta.example", z);
        let mut agent_tab = a1;
        agent_tab.zoom = 1.0;
        apply_site_zoom(&mut agent_tab, "https://other.example/", &sites);
        if (agent_tab.zoom - 1.0).abs() > f64::EPSILON || agent_tab.zoom_known {
            return Err("apply_site_zoom modified an agent tab".into());
        }

        // Hibernation: private and agent tabs are never unloadable and never pass may_unload.
        let now = Instant::now();
        let count = 2 + rng.gen_range(12);
        let active_idx = rng.gen_range(count);
        let mut cands = Vec::with_capacity(count);
        let mut protected_ids = Vec::new();
        for i in 0..count {
            let id = (i + 1) as u32;
            let private = rng.gen_bool();
            let agent = rng.gen_bool();
            let tiled = rng.gen_bool();
            let pinned = rng.gen_bool();
            let mut t = make_tab(id, private, agent, &format!("site{i}.example"));
            t.pinned = pinned;
            t.last_active = now - Duration::from_secs(rng.gen_range_u64(0, 7200));
            t.engine = Some(Box::new(Fake { url: "https://x.example/", title: "X" }));
            if private || agent {
                if may_unload(&t) {
                    return Err("may_unload returned true for private/agent tab".into());
                }
            }
            if private || agent || tiled || pinned || i == active_idx {
                protected_ids.push(id);
            }
            cands.push(candidate_of(&t, i == active_idx, tiled, crate::reuse::NEUTRAL, &sites));
        }
        let downloading = rng.gen_bool();
        let plan = hibernate::plan(&cands, now, 10, 4096, 1024, downloading);
        if downloading && !plan.unload.is_empty() {
            return Err("hibernate::plan unloaded tabs while downloading".into());
        }
        for id in &plan.unload {
            if protected_ids.contains(id) {
                return Err(format!("hibernate::plan unloaded protected tab {id}"));
            }
        }
        Ok(())
    });
}

#[test]
fn prop_agent_workspace_addressable_is_exact_and_tab_policy_stays_in_bounds() {
    check("addressable_and_tab_policy", 0x118_0005, 500, |rng| {
        let ws = rng.gen_adversarial_str(16);
        let created = rng.gen_bool();
        let expected = created && ws == scope::WORKSPACE;
        if scope::addressable(&ws, created) != expected {
            return Err(format!("addressable({ws:?}, {created}) mismatch"));
        }

        // Tab policy bounds over arbitrary tab lists and policies.
        let len = 2 + rng.gen_range(20);
        let now = Instant::now();
        let closed = rng.gen_range(len);
        let active = rng.gen_range(len);
        let remaining: Vec<Remaining> = (0..len - 1)
            .map(|_| Remaining {
                used_at: rng.gen_bool().then(|| now - Duration::from_secs(rng.gen_range_u64(0, 10_000))),
                same_workspace: rng.gen_bool(),
            })
            .collect();
        let policy = if rng.gen_bool() { CloseTo::Neighbor } else { CloseTo::Recent };
        let next_active = tab_policy::active_after_close(closed, active, &remaining, policy);
        if next_active >= remaining.len() {
            return Err(format!("active_after_close returned {next_active} >= {}", remaining.len()));
        }

        let new_policy = if rng.gen_bool() { NewTabAt::End } else { NewTabAt::AfterActive };
        let active_pair = rng.gen_bool().then(|| (rng.gen_range(len), rng.gen_bool()));
        let idx = tab_policy::insert_index(new_policy, active_pair, len);
        if idx > len {
            return Err(format!("insert_index returned {idx} > {len}"));
        }
        if let Some((_, true)) = active_pair {
            if idx != len {
                return Err("pinned active tab caused new tab insertion before end".into());
            }
        }

        // ClosedStack capacity invariant.
        let mut stack = ClosedStack::default();
        let ops = 1 + rng.gen_range(40);
        for n in 0..ops {
            if rng.gen_range(4) == 0 {
                stack.pop();
            } else {
                stack.push(ClosedTab { url: format!("https://s{n}.example/"), title: format!("{n}") });
            }
            if stack.len() > 20 {
                return Err(format!("ClosedStack exceeded cap 20: {}", stack.len()));
            }
        }
        Ok(())
    });
}
