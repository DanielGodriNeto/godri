//! Idle-tab hibernation: which tabs are due (pure, clock injected) and the
//! timer thread that asks the event loop to check.

use std::time::{Duration, Instant};

const SUSPEND_EPS: Duration = Duration::from_millis(1);

/// Hidden pages are paused (not unloaded) after this many seconds, whatever the user setting.
pub const SUSPEND_SECONDS: u64 = 30;

/// Soft cap on simultaneously live web tabs before background tabs are reclaimed early.
pub const SOFT_LIVE_TAB_CAP: usize = 6;

/// Minimum gap between background memory trims after suspend/unload/pressure.
pub const TRIM_COOLDOWN: Duration = Duration::from_secs(60);

/// Percentage of `ceiling_mb` where soft pressure starts reclaiming idle background tabs
/// and trimming working sets before hitting the hard ceiling.
const SOFT_PRESSURE_PCT: u64 = 75;

/// Minimum idle time before soft memory pressure (75%–100% of ceiling) reclaims a tab.
const SOFT_PRESSURE_MIN_IDLE: Duration = Duration::from_secs(5 * 60);

/// What the policy needs to know about one tab.
pub struct Candidate {
    pub id: u32,
    pub active: bool,
    pub pinned: bool,
    /// A web tab that currently owns an engine.
    pub live_web: bool,
    pub last_active: Instant,
    /// The page makes sound now.
    pub audible: bool,
    /// The page holds text typed into a form that nothing has sent yet.
    pub dirty: bool,
    /// The tab's site is on the user's "never hibernate" list.
    pub never_hibernate: bool,
    /// The page is in a call (microphone or camera in use).
    pub in_call: bool,
    /// Chance, per thousand, that the user returns to this tab's site (`reuse::NEUTRAL` if unknown).
    pub reuse: u32,
    /// The engine was already asked to pause for this idle stretch.
    pub suspended: bool,
}

/// Signals that keep a tab loaded, besides its own protections.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Signals {
    /// The tab's site is on the "never hibernate" list.
    pub never_hibernate: bool,
    /// The page makes sound or plays media.
    pub audible: bool,
    /// The page is in a call (microphone or camera in use).
    pub in_call: bool,
    /// Any download is running.
    pub downloading: bool,
}

impl Candidate {
    /// Could be unloaded: a web tab nobody is looking at, holding nothing the user would miss.
    pub fn unloadable(&self) -> bool {
        self.live_web && !self.active && !self.pinned && !self.audible && !self.dirty && !self.never_hibernate && !self.in_call
    }

    /// Signals for this tab; `downloading` is the current download state of the browser.
    pub fn signals(&self, downloading: bool) -> Signals {
        Signals {
            never_hibernate: self.never_hibernate,
            audible: self.audible,
            in_call: self.in_call,
            downloading,
        }
    }
}

/// Whether `tab` may be archived after being idle. Same protections as hibernation, but it
/// also applies to tabs whose engine was already unloaded by hibernation (no live engine).
pub fn can_archive(tab: &Candidate, signals: &Signals) -> bool {
    !tab.active
        && !tab.pinned
        && !tab.audible
        && !tab.dirty
        && !tab.never_hibernate
        && !tab.in_call
        && !signals.never_hibernate
        && !signals.audible
        && !signals.in_call
        && !signals.downloading
}

/// Ids of archivable tabs idle strictly longer than `minutes` at `now`. 0 minutes = off;
/// a running download pauses archiving for every tab.
pub fn archive_due(tabs: &[Candidate], now: Instant, minutes: u64, downloading: bool) -> Vec<u32> {
    if minutes == 0 || downloading {
        return Vec::new();
    }
    let limit = Duration::from_secs(minutes.saturating_mul(60));
    tabs.iter()
        .filter(|t| can_archive(t, &t.signals(downloading)))
        .filter(|t| now.saturating_duration_since(t.last_active) > limit)
        .map(|t| t.id)
        .collect()
}

/// Earliest instant an archivable tab passes the archive idle limit; `None` when off or
/// while a download runs. A deadline already in the past means now.
pub fn archive_deadline(tabs: &[Candidate], now: Instant, minutes: u64, downloading: bool) -> Option<Instant> {
    if minutes == 0 || downloading {
        return None;
    }
    let limit = Duration::from_secs(minutes.saturating_mul(60)) + SUSPEND_EPS;
    let mut next: Option<Instant> = None;
    for t in tabs.iter().filter(|t| can_archive(t, &t.signals(downloading))) {
        let at = t.last_active + limit;
        if at <= now {
            return Some(now);
        }
        if next.is_none_or(|cur| at < cur) {
            next = Some(at);
        }
    }
    next
}

/// Whether `tab` may hibernate now. Pure: all state arrives in `tab` and `signals`.
/// Refuses tabs on the "never hibernate" list, playing sound/media, in a call or
/// with an active download (and every protection `Candidate::unloadable` already checks).
pub fn can_hibernate(tab: &Candidate, signals: &Signals) -> bool {
    tab.unloadable()
        && !signals.never_hibernate
        && !signals.audible
        && !signals.in_call
        && !signals.downloading
}

/// What one tick should do.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Plan {
    /// Hidden pages to pause (they stay loaded).
    pub suspend: Vec<u32>,
    /// Tabs to unload.
    pub unload: Vec<u32>,
}

/// Ids of unloadable tabs idle strictly longer than `limit` at `now`.
fn due_after(tabs: &[Candidate], now: Instant, limit: Duration) -> Vec<u32> {
    tabs.iter()
        .filter(|t| can_hibernate(t, &t.signals(false)))
        .filter(|t| now.saturating_duration_since(t.last_active) > limit)
        .map(|t| t.id)
        .collect()
}

/// Ids of tabs idle for longer than `minutes` at `now`. 0 minutes = never.
/// Tabs with sound or unsent form text are never due.
pub fn due(tabs: &[Candidate], now: Instant, minutes: u64) -> Vec<u32> {
    if minutes == 0 {
        return Vec::new();
    }
    due_after(tabs, now, Duration::from_secs(minutes.saturating_mul(60)))
}

/// Ids of unloadable background tabs idle for at least `max_idle` at `now`
/// (used by explicit `drop_inactive` reclamation).
pub fn inactive_due(tabs: &[Candidate], now: Instant, max_idle: Duration) -> Vec<u32> {
    tabs.iter()
        .filter(|t| can_hibernate(t, &t.signals(false)))
        .filter(|t| now.saturating_duration_since(t.last_active) >= max_idle)
        .map(|t| t.id)
        .collect()
}

/// The tick's decision. Pausing follows `SUSPEND_SECONDS`; unloading follows the idle limit,
/// hard/soft memory pressure, and the live tab cap (`SOFT_LIVE_TAB_CAP`). A running download
/// keeps every tab loaded.
pub fn plan(tabs: &[Candidate], now: Instant, minutes: u64, used_mb: u64, ceiling_mb: u64, downloading: bool) -> Plan {
    let suspend = due_after(tabs, now, Duration::from_secs(SUSPEND_SECONDS))
        .into_iter()
        .filter(|id| tabs.iter().any(|t| t.id == *id && !t.suspended))
        .collect();
    if downloading {
        return Plan { suspend, unload: Vec::new() };
    }
    let mut unload = due(tabs, now, minutes);
    unload.extend(over_budget_all(tabs, now, used_mb, ceiling_mb, &unload));
    if let Some(id) = soft_over_budget(tabs, now, used_mb, ceiling_mb)
        .filter(|id| !unload.contains(id))
    {
        unload.push(id);
    }
    if minutes > 0 {
        reclaim_over_cap(tabs, now, &mut unload);
    }
    Plan { suspend, unload }
}

/// Reuse chances closer than this (per thousand) count as equal; then idle time decides.
const REUSE_BAND: u32 = 100;

/// Unloadable tabs ordered by reclaim priority: least likely reuse, then longest idle, then id.
fn victims<'a>(tabs: &'a [Candidate], skip: &[u32]) -> Vec<&'a Candidate> {
    let mut out: Vec<&Candidate> = tabs.iter().filter(|t| can_hibernate(t, &t.signals(false)) && !skip.contains(&t.id)).collect();
    out.sort_by_key(|t| (t.reuse / REUSE_BAND, t.last_active, t.id));
    out
}

fn pick_victim(tabs: &[Candidate], now: Instant, min_idle: Duration, skip: &[u32]) -> Option<u32> {
    tabs.iter()
        .filter(|t| can_hibernate(t, &t.signals(false)) && !skip.contains(&t.id))
        .filter(|t| now.saturating_duration_since(t.last_active) >= min_idle)
        .min_by_key(|t| (t.reuse / REUSE_BAND, t.last_active, t.id))
        .map(|t| t.id)
}

/// All unloadable background tabs to unload to get under the memory ceiling, in reclaim
/// priority order. Newly opened tabs are eligible immediately; protections still apply.
pub fn over_budget_all(tabs: &[Candidate], now: Instant, used_mb: u64, ceiling_mb: u64, skip: &[u32]) -> Vec<u32> {
    let _ = now;
    if ceiling_mb == 0 || used_mb <= ceiling_mb {
        return Vec::new();
    }
    victims(tabs, skip).into_iter().map(|t| t.id).collect()
}

/// The first tab to unload to get under the memory ceiling: the one least likely to be reused,
/// and among similar chances the one idle the longest. None when memory is fine or nothing may
/// be unloaded.
pub fn over_budget(tabs: &[Candidate], now: Instant, used_mb: u64, ceiling_mb: u64) -> Option<u32> {
    over_budget_all(tabs, now, used_mb, ceiling_mb, &[]).into_iter().next()
}

/// Soft memory pressure (75%–100% of `ceiling_mb`): reclaims one idle background tab
/// (past `SOFT_PRESSURE_MIN_IDLE`) per tick before hitting the hard ceiling.
fn soft_over_budget(tabs: &[Candidate], now: Instant, used_mb: u64, ceiling_mb: u64) -> Option<u32> {
    if ceiling_mb == 0 || used_mb > ceiling_mb {
        return None;
    }
    if used_mb.saturating_mul(100) < ceiling_mb.saturating_mul(SOFT_PRESSURE_PCT) {
        return None;
    }
    pick_victim(tabs, now, SOFT_PRESSURE_MIN_IDLE, &[])
}

/// When more than `SOFT_LIVE_TAB_CAP` web tabs are live, reclaims excess unloadable
/// background tabs in one batch (newly opened included), lowest reuse likelihood first.
fn reclaim_over_cap(tabs: &[Candidate], now: Instant, unload: &mut Vec<u32>) {
    let _ = now;
    let live_count = tabs.iter().filter(|t| t.live_web).count();
    let excess = live_count.saturating_sub(SOFT_LIVE_TAB_CAP).saturating_sub(unload.len());
    if excess == 0 {
        return;
    }
    for t in victims(tabs, unload).into_iter().take(excess) {
        unload.push(t.id);
    }
}

/// True when process working sets should be trimmed back to the OS: a tab was suspended or
/// unloaded this tick, or background memory reached the soft pressure threshold.
pub fn should_trim(
    tabs: &[Candidate],
    used_mb: u64,
    ceiling_mb: u64,
    suspended_any: bool,
    unloaded_any: bool,
) -> bool {
    let _ = tabs;
    if suspended_any || unloaded_any {
        return true;
    }
    ceiling_mb > 0 && used_mb.saturating_mul(100) >= ceiling_mb.saturating_mul(SOFT_PRESSURE_PCT)
}

/// True when enough time passed since the last trim (or none happened yet).
pub fn trim_due(last: Option<Instant>, now: Instant) -> bool {
    last.is_none_or(|t| now.saturating_duration_since(t) >= TRIM_COOLDOWN)
}

/// Earliest instant the idle-tab policy (suspend, unload or the live-tab cap) has new work.
/// `None` when no unloadable hidden tab is waiting for a deadline; the caller schedules its
/// own clock and memory checks.
pub fn next_deadline(tabs: &[Candidate], now: Instant, minutes: u64, downloading: bool) -> Option<Instant> {
    let mut next: Option<Instant> = None;
    let mut add = |at: Instant| {
        if at <= now {
            next = Some(now);
        } else if next.is_none_or(|cur| at < cur) {
            next = Some(at);
        }
    };
    let live = tabs.iter().filter(|t| t.live_web).count();
    let over_cap = minutes > 0 && live > SOFT_LIVE_TAB_CAP;
    for t in tabs.iter().filter(|t| can_hibernate(t, &t.signals(false))) {
        if !t.suspended {
            add(t.last_active + Duration::from_secs(SUSPEND_SECONDS) + SUSPEND_EPS);
        }
        if !can_hibernate(t, &t.signals(downloading)) || minutes == 0 {
            continue;
        }
        add(t.last_active + Duration::from_secs(minutes.saturating_mul(60)) + SUSPEND_EPS);
        if over_cap {
            add(now);
        }
    }
    next
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tab(id: u32, idle_min: u64, now: Instant) -> Candidate {
        Candidate {
            id,
            active: false,
            pinned: false,
            live_web: true,
            last_active: now - Duration::from_secs(idle_min * 60),
            audible: false,
            dirty: false,
            never_hibernate: false,
            in_call: false,
            reuse: crate::reuse::NEUTRAL,
            suspended: false,
        }
    }

    #[test]
    fn can_hibernate_refuses_each_protection_signal() {
        let now = Instant::now();
        let idle = tab(1, 60, now);
        assert!(can_hibernate(&idle, &Signals::default()));
        assert!(!can_hibernate(&idle, &Signals { audible: true, ..Signals::default() }));
        assert!(!can_hibernate(&idle, &Signals { in_call: true, ..Signals::default() }));
        assert!(!can_hibernate(&idle, &Signals { never_hibernate: true, ..Signals::default() }));
        assert!(!can_hibernate(&idle, &Signals { downloading: true, ..Signals::default() }));

        let mut playing = tab(2, 60, now);
        playing.audible = true;
        assert!(!can_hibernate(&playing, &playing.signals(false)));
        let mut call = tab(3, 60, now);
        call.in_call = true;
        assert!(!can_hibernate(&call, &call.signals(false)));
        let mut blocked_site = tab(4, 60, now);
        blocked_site.never_hibernate = true;
        assert!(!can_hibernate(&blocked_site, &blocked_site.signals(false)));
        assert!(!can_hibernate(&idle, &idle.signals(true)));
    }

    #[test]
    fn can_hibernate_refuses_when_several_signals_are_on() {
        let now = Instant::now();
        let mut all = tab(1, 60, now);
        all.audible = true;
        all.in_call = true;
        all.never_hibernate = true;
        let signals = all.signals(true);
        assert!(!can_hibernate(&all, &signals));
        let mut two = tab(2, 60, now);
        two.in_call = true;
        assert!(!can_hibernate(&two, &Signals { downloading: true, ..two.signals(false) }));
    }

    #[test]
    fn can_hibernate_still_refuses_active_or_recent_tabs() {
        let now = Instant::now();
        let mut active = tab(1, 0, now);
        active.active = true;
        assert!(!can_hibernate(&active, &Signals::default()));
        assert!(!can_hibernate(&tab(2, 60, now), &Signals { downloading: true, ..Signals::default() }));
    }

    #[test]
    fn never_hibernate_and_call_tabs_are_skipped_by_the_plan() {
        let now = Instant::now();
        let mut blocked = tab(1, 60, now);
        blocked.never_hibernate = true;
        let mut call = tab(2, 60, now);
        call.in_call = true;
        let p = plan(&[blocked, call], now, 15, 3000, 2048, false);
        assert!(p.unload.is_empty());
    }

    fn plan_for(tabs: &[Candidate], now: Instant, used_mb: u64, ceiling_mb: u64, downloading: bool) -> Plan {
        plan(tabs, now, 15, used_mb, ceiling_mb, downloading)
    }

    #[test]
    fn free_memory_candidates_skip_protected_tabs() {
        let now = Instant::now();
        let mut protected = [tab(1, 0, now), tab(2, 0, now), tab(3, 0, now), tab(4, 0, now), tab(5, 0, now)];
        protected[0].active = true;
        protected[1].pinned = true;
        protected[2].audible = true;
        protected[3].dirty = true;
        protected[4].live_web = false;
        assert!(protected.iter().all(|c| !c.unloadable()));
        assert!(tab(6, 0, now).unloadable());
    }

    #[test]
    fn selects_only_tabs_idle_longer_than_the_limit() {
        let now = Instant::now();
        let tabs = [tab(1, 20, now), tab(2, 10, now), tab(3, 15, now)];
        assert_eq!(due(&tabs, now, 15), vec![1]);
    }

    #[test]
    fn zero_minutes_means_never() {
        let now = Instant::now();
        assert!(due(&[tab(1, 999, now)], now, 0).is_empty());
    }

    #[test]
    fn skips_active_pinned_and_unloaded_tabs() {
        let now = Instant::now();
        let mut active = tab(1, 60, now);
        active.active = true;
        let mut pinned = tab(2, 60, now);
        pinned.pinned = true;
        let mut dead = tab(3, 60, now);
        dead.live_web = false;
        let ok = tab(4, 60, now);
        assert_eq!(due(&[active, pinned, dead, ok], now, 15), vec![4]);
    }

    #[test]
    fn a_tab_with_sound_is_never_due() {
        let now = Instant::now();
        let mut loud = tab(1, 60, now);
        loud.audible = true;
        assert!(due(&[loud], now, 15).is_empty());
    }

    #[test]
    fn a_tab_with_unsent_form_text_is_never_due() {
        let now = Instant::now();
        let mut typing = tab(1, 60, now);
        typing.dirty = true;
        assert_eq!(due(&[typing, tab(2, 60, now)], now, 15), vec![2]);
    }

    #[test]
    fn a_download_keeps_every_tab_loaded_but_still_pauses_them() {
        let now = Instant::now();
        let p = plan_for(&[tab(1, 60, now)], now, 5000, 2048, true);
        assert_eq!(p, Plan { suspend: vec![1], unload: vec![] });
    }

    #[test]
    fn under_the_ceiling_only_the_timer_unloads() {
        let now = Instant::now();
        let tabs = [tab(1, 20, now), tab(2, 10, now)];
        assert_eq!(plan_for(&tabs, now, 1000, 2048, false).unload, vec![1]);
    }

    #[test]
    fn over_the_ceiling_unloads_background_tabs_in_batch() {
        let now = Instant::now();
        let tabs = [tab(1, 5, now), tab(2, 9, now), tab(3, 7, now)];
        assert_eq!(over_budget(&tabs, now, 3000, 2048), Some(2));
        assert_eq!(plan_for(&tabs, now, 3000, 2048, false).unload, vec![2, 3, 1]);
    }

    #[test]
    fn pressure_does_not_double_count_a_tab_the_timer_already_picked() {
        let now = Instant::now();
        let tabs = [tab(1, 30, now), tab(2, 5, now)];
        assert_eq!(plan_for(&tabs, now, 3000, 2048, false).unload, vec![1, 2]);
    }

    #[test]
    fn pressure_spares_protected_pinned_and_active_tabs() {
        let now = Instant::now();
        let mut loud = tab(1, 60, now);
        loud.audible = true;
        let mut typing = tab(2, 60, now);
        typing.dirty = true;
        let mut pinned = tab(3, 60, now);
        pinned.pinned = true;
        let mut active = tab(4, 60, now);
        active.active = true;
        assert_eq!(over_budget(&[loud, typing, pinned, active], now, 9000, 2048), None);
        // A newly opened background tab is eligible immediately under the hard ceiling.
        let fresh = tab(5, 0, now);
        assert_eq!(over_budget(&[fresh], now, 9000, 2048), Some(5));
    }

    #[test]
    fn a_zero_ceiling_means_no_pressure_policy() {
        let now = Instant::now();
        assert_eq!(over_budget(&[tab(1, 60, now)], now, 9000, 0), None);
    }

    #[test]
    fn over_the_ceiling_a_site_the_user_rarely_returns_to_goes_before_a_longer_idle_one() {
        let now = Instant::now();
        let mut loved = tab(1, 60, now);
        loved.reuse = 900;
        let mut forgotten = tab(2, 10, now);
        forgotten.reuse = 100;
        assert_eq!(over_budget(&[loved, forgotten], now, 3000, 2048), Some(2));
    }

    #[test]
    fn similar_reuse_chances_fall_back_to_the_longest_idle() {
        let now = Instant::now();
        let mut a = tab(1, 10, now);
        a.reuse = 410;
        let mut b = tab(2, 30, now);
        b.reuse = 480;
        assert_eq!(over_budget(&[a, b], now, 3000, 2048), Some(2));
    }

    #[test]
    fn a_low_reuse_chance_never_overrides_the_protections() {
        let now = Instant::now();
        let mut loud = tab(1, 60, now);
        loud.audible = true;
        loud.reuse = 0;
        let mut typing = tab(2, 60, now);
        typing.dirty = true;
        typing.reuse = 0;
        let mut ok = tab(3, 60, now);
        ok.reuse = 900;
        assert_eq!(plan_for(&[loud, typing, ok], now, 3000, 2048, false).unload, vec![3]);
        let mut low = tab(4, 60, now);
        low.reuse = 0;
        assert_eq!(plan_for(&[low], now, 3000, 2048, true), Plan { suspend: vec![4], unload: vec![] });
    }

    #[test]
    fn the_idle_timer_ignores_the_reuse_chance() {
        let now = Instant::now();
        let mut loved = tab(1, 20, now);
        loved.reuse = 1000;
        assert_eq!(due(&[loved], now, 15), vec![1]);
    }

    #[test]
    fn hidden_tabs_suspend_after_thirty_seconds() {
        let now = Instant::now();
        let mut fresh = tab(1, 0, now);
        fresh.last_active = now - Duration::from_secs(20);
        let mut stale = tab(2, 0, now);
        stale.last_active = now - Duration::from_secs(40);
        let p = plan(&[fresh, stale], now, 10, 500, 2048, false);
        assert_eq!(p.suspend, vec![2]);
        assert!(p.unload.is_empty());
    }

    #[test]
    fn over_live_tab_cap_reclaims_excess_idle_tabs_before_ten_minutes() {
        let now = Instant::now();
        let mut active = tab(1, 0, now);
        active.active = true;
        // 8 live web tabs (> SOFT_LIVE_TAB_CAP = 6): 2 excess tabs should be reclaimed in batch,
        // lowest reuse / longest idle first; tabs 3..=8 are 3..=8 min idle (< 10 min).
        let fresh = tab(2, 1, now);
        let tabs = [
            active,
            fresh,
            tab(3, 3, now),
            tab(4, 4, now),
            tab(5, 5, now),
            tab(6, 6, now),
            tab(7, 7, now),
            tab(8, 8, now),
        ];
        let p = plan(&tabs, now, 10, 800, 2048, false);
        assert_eq!(p.unload, vec![8, 7]);
    }

    #[test]
    fn over_live_tab_cap_respects_zero_minutes_and_protections() {
        let now = Instant::now();
        let mut pinned = tab(1, 9, now);
        pinned.pinned = true;
        let tabs: Vec<Candidate> = std::iter::once(pinned)
            .chain((2..=9).map(|id| tab(id, 4, now)))
            .collect();
        // minutes == 0 disables automatic idle/cap unloading.
        assert!(plan(&tabs, now, 0, 800, 2048, false).unload.is_empty());
        // With minutes > 0, pinned tab 1 is spared and 3 excess tabs go.
        let p = plan(&tabs, now, 10, 800, 2048, false);
        assert_eq!(p.unload.len(), 3);
        assert!(!p.unload.contains(&1));
    }

    #[test]
    fn soft_pressure_reclaims_idle_tab_at_seventy_five_percent_ceiling() {
        let now = Instant::now();
        let tabs = [tab(1, 6, now), tab(2, 2, now)];
        // 1600 MB >= 75% of 2048 MB (1536 MB): tab 1 (6 min >= 5 min) is reclaimed.
        assert_eq!(plan(&tabs, now, 10, 1600, 2048, false).unload, vec![1]);
        // Tab 2 (2 min < 5 min) is spared under soft pressure.
        assert!(plan(&[tab(2, 2, now)], now, 10, 1600, 2048, false).unload.is_empty());
    }

    #[test]
    fn should_trim_triggers_on_reclaim_or_high_memory_not_live_tab_count() {
        let now = Instant::now();
        let few = [tab(1, 0, now), tab(2, 0, now)];
        assert!(!should_trim(&few, 1000, 2048, false, false));
        assert!(should_trim(&few, 1000, 2048, true, false));
        assert!(should_trim(&few, 1000, 2048, false, true));
        assert!(should_trim(&few, 1536, 2048, false, false));
        let many: Vec<Candidate> = (1..=7).map(|id| tab(id, 0, now)).collect();
        assert!(!should_trim(&many, 500, 2048, false, false));
    }

    #[test]
    fn newly_opened_tabs_over_cap_are_unloaded_in_one_batch() {
        let now = Instant::now();
        let mut active = tab(1, 0, now);
        active.active = true;
        let tabs: Vec<Candidate> = std::iter::once(active)
            .chain((2..=100).map(|id| tab(id, 0, now)))
            .collect();
        let p = plan(&tabs, now, 15, 500, 2048, false);
        assert_eq!(p.unload.len(), 94);
        assert!(!p.unload.contains(&1));
    }

    #[test]
    fn trim_cooldown_blocks_repeated_trims() {
        let now = Instant::now();
        assert!(trim_due(None, now));
        assert!(!trim_due(Some(now), now + Duration::from_secs(30)));
        assert!(trim_due(Some(now), now + Duration::from_secs(60)));
    }

    #[test]
    fn next_deadline_follows_suspend_then_unload_and_skips_suspended_tabs() {
        let now = Instant::now();
        let mut stale = tab(1, 0, now);
        stale.last_active = now - Duration::from_secs(40);
        assert_eq!(plan(std::slice::from_ref(&stale), now, 10, 500, 2048, false).suspend, vec![1]);
        // Already suspended: no repeated suspend deadline, only the idle unload one (10 min).
        stale.suspended = true;
        let at = next_deadline(std::slice::from_ref(&stale), now, 10, false).unwrap();
        assert_eq!(at, now - Duration::from_secs(40) + Duration::from_secs(600) + Duration::from_millis(1));
        // Downloading keeps the engine loaded: no unload deadline.
        assert!(next_deadline(std::slice::from_ref(&stale), now, 10, true).is_none());
        // Fresh hidden tab wakes exactly at the 30 s suspend threshold.
        let fresh = tab(2, 0, now);
        let at = next_deadline(&[fresh], now, 10, false).unwrap();
        assert!(at > now + Duration::from_secs(29) && at <= now + Duration::from_secs(31));
    }

    #[test]
    fn can_archive_refuses_each_protection_and_accepts_an_unloaded_tab() {
        let now = Instant::now();
        let idle = tab(1, 60, now);
        assert!(can_archive(&idle, &Signals::default()));
        let mut unloaded = tab(2, 60, now);
        unloaded.live_web = false;
        assert!(can_archive(&unloaded, &unloaded.signals(false)), "hibernated tabs can be archived");
        let changes: [fn(&mut Candidate); 6] = [
            |t| t.active = true,
            |t| t.pinned = true,
            |t| t.audible = true,
            |t| t.dirty = true,
            |t| t.never_hibernate = true,
            |t| t.in_call = true,
        ];
        for change in changes {
            let mut blocked = tab(3, 60, now);
            change(&mut blocked);
            assert!(!can_archive(&blocked, &blocked.signals(false)));
        }
        assert!(!can_archive(&idle, &Signals { downloading: true, ..Signals::default() }));
        assert!(!can_archive(&idle, &Signals { audible: true, ..Signals::default() }));
        assert!(!can_archive(&idle, &Signals { in_call: true, ..Signals::default() }));
        assert!(!can_archive(&idle, &Signals { never_hibernate: true, ..Signals::default() }));
    }

    #[test]
    fn archive_due_respects_the_limit_off_switch_and_downloads() {
        let now = Instant::now();
        let tabs = [tab(1, 120, now), tab(2, 30, now)];
        assert_eq!(archive_due(&tabs, now, 60, false), vec![2]);
        assert!(archive_due(&tabs, now, 0, false).is_empty(), "0 minutes turns archiving off");
        assert!(archive_due(&tabs, now, 60, true).is_empty(), "a download pauses archiving");
        let mut pinned = tab(3, 120, now);
        pinned.pinned = true;
        assert!(archive_due(&[pinned], now, 60, false).is_empty());
    }

    #[test]
    fn archive_deadline_is_the_earliest_archive_limit_and_none_when_off() {
        let now = Instant::now();
        let tabs = [tab(1, 20, now), tab(2, 40, now)];
        let at = archive_deadline(&tabs, now, 60, false).unwrap();
        assert_eq!(at, now - Duration::from_secs(40 * 60) + Duration::from_secs(60 * 60) + SUSPEND_EPS);
        assert!(archive_deadline(&tabs, now, 0, false).is_none());
        assert!(archive_deadline(&tabs, now, 60, true).is_none());
        let past = tab(3, 120, now);
        assert_eq!(archive_deadline(&[past], now, 60, false), Some(now));
    }

    #[test]
    fn inactive_due_filters_by_min_idle_and_protections() {
        let now = Instant::now();
        let mut active = tab(1, 10, now);
        active.active = true;
        let recent = tab(2, 1, now);
        let old = tab(3, 5, now);
        assert_eq!(inactive_due(&[active, recent, old], now, Duration::from_secs(3 * 60)), vec![3]);
    }
}
