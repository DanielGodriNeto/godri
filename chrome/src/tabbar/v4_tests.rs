use std::cell::RefCell;

use super::*;
use crate::icons::Icon;
use crate::state::ChromeState;
use crate::surface::{Align, Color, Font, Rect, Surface};
use crate::theme::Theme;

fn state(n: u32, pinned: u32, active: u32) -> ChromeState {
    let mut s = ChromeState::default();
    s.snap.workspace = "Trabalho".into();
    s.snap.workspaces = vec!["Trabalho".into(), "Casa".into()];
    for id in 1..=n {
        s.open_tab(&format!("Aba {id}"));
    }
    for t in &mut s.snap.tabs {
        t.pinned = t.id <= pinned;
        t.active = t.id == active;
        t.workspace = "Trabalho".into();
    }
    s
}

/// The five positions as the app lays them out for a window width.
fn positions(window: f64) -> Vec<Rect> {
    let side = if window < 640.0 {
        return vec![Rect::new(0.0, 40.0, window, 38.0), Rect::new(0.0, 700.0, window, 38.0)];
    } else if window < 1100.0 {
        48.0
    } else {
        232.0
    };
    vec![
        Rect::new(0.0, 40.0, window, 38.0),
        Rect::new(0.0, 700.0, window, 38.0),
        Rect::new(0.0, 40.0, side, 700.0),
        Rect::new(window - side, 40.0, side, 700.0),
        // Tabs off: the revealed strip.
        Rect::new(0.0, 40.0, 232.0, 700.0),
    ]
}

fn controls(l: &L) -> Vec<&Item> {
    items(l).iter().filter(|i| !matches!(i.target, HitTarget::TabClose(_))).collect()
}

fn shown(l: &L, id: u32) -> Option<Rect> {
    items(l).iter().find(|i| i.target == HitTarget::Tab(id)).map(|i| i.rect)
}

#[test]
fn no_tab_crosses_another_in_any_position() {
    for window in [390.0, 640.0, 1000.0, 1440.0] {
        for rect in positions(window) {
            for (n, pinned, active) in [(1, 0, 1), (8, 2, 8), (40, 3, 25), (30, 30, 30)] {
                let l = layout(rect, &state(n, pinned, active), &Theme::sumi_dark());
                let all = controls(&l);
                for (i, a) in all.iter().enumerate() {
                    let r = a.rect;
                    let ctx = format!("{window} {rect:?} {n} {a:?}");
                    assert!(r.x >= rect.x && r.right() <= rect.right(), "{ctx}");
                    assert!(r.y >= rect.y && r.bottom() <= rect.bottom(), "{ctx}");
                    for b in &all[i + 1..] {
                        let apart = r.right() <= b.rect.x
                            || b.rect.right() <= r.x
                            || r.bottom() <= b.rect.y
                            || b.rect.bottom() <= r.y;
                        assert!(apart, "{ctx} {b:?}");
                    }
                }
            }
        }
    }
}

#[test]
fn the_active_tab_stays_visible_and_readable() {
    for window in [640.0, 1000.0] {
        let l = layout(Rect::new(0.0, 40.0, window, 38.0), &state(40, 2, 30), &Theme::sumi_dark());
        assert!(shown(&l, 30).expect("active tab").w >= 140.0);
        assert!(items(&l).iter().any(|i| i.target == HitTarget::TabListBtn));
    }
}

#[test]
fn a_390_window_has_one_line_with_the_tab_list_button() {
    let l = layout(Rect::new(0.0, 40.0, 390.0, 38.0), &state(12, 1, 5), &Theme::sumi_dark());
    assert!(items(&l).iter().all(|i| !matches!(i.target, HitTarget::Tab(_))));
    let all = items(&l).iter().find(|i| i.target == HitTarget::TabListBtn).expect("list");
    assert!(all.rect.w > 140.0);
    assert!(item_name(&l, &state(12, 1, 5), HitTarget::TabListBtn).contains("12"));
}

#[test]
fn pins_come_first_and_have_no_close() {
    let mut s = state(3, 0, 1);
    s.snap.tabs[2].pinned = true;
    let l = layout(Rect::new(0.0, 40.0, 1000.0, 38.0), &s, &Theme::sumi_dark());
    assert!(shown(&l, 3).expect("pin").x < shown(&l, 1).expect("tab").x);
    assert!(items(&l).iter().all(|i| i.target != HitTarget::TabClose(3)));
}

#[test]
fn the_close_button_wins_over_its_tab() {
    let l = layout(Rect::new(0.0, 40.0, 1000.0, 38.0), &state(3, 0, 1), &Theme::sumi_dark());
    let x = items(&l).iter().find(|i| i.target == HitTarget::TabClose(1)).expect("close").rect;
    assert_eq!(hit_test(&l, x.x + 2.0, x.y + 2.0), HitTarget::TabClose(1));
}

#[test]
fn other_workspaces_are_hidden_and_private_tabs_are_named() {
    let mut s = state(3, 0, 1);
    s.snap.tabs[1].workspace = "Casa".into();
    s.snap.tabs[2].private = true;
    let l = layout(Rect::new(0.0, 40.0, 232.0, 700.0), &s, &Theme::sumi_dark());
    assert!(shown(&l, 2).is_none());
    assert!(item_name(&l, &s, HitTarget::Tab(3)).contains("privada"));
}

#[test]
fn the_hidden_tabs_edge_is_one_target() {
    let l = layout(Rect::new(0.0, 40.0, 6.0, 700.0), &state(3, 0, 1), &Theme::sumi_dark());
    assert_eq!(items(&l).len(), 1);
    assert_eq!(hit_test(&l, 2.0, 300.0), HitTarget::Part(Slot::Tabs, EDGE));
}

#[test]
fn many_workspaces_never_push_the_row_out() {
    let mut s = state(2, 0, 1);
    s.snap.workspaces = (0..30).map(|i| format!("Espaço {i}")).collect();
    s.snap.workspaces.push("Trabalho".into());
    let l = layout(Rect::new(0.0, 40.0, 1000.0, 38.0), &s, &Theme::sumi_dark());
    assert!(items(&l).iter().all(|i| i.rect.y >= 40.0 && i.rect.bottom() <= 78.0));
    assert!(shown(&l, 1).is_some());
}

#[test]
fn the_collapsed_column_stacks_the_spaces_above_the_buttons() {
    let mut s = state(3, 0, 1);
    s.snap.workspaces = (0..30).map(|i| format!("Espaço {i}")).collect();
    s.snap.workspaces.push("Trabalho".into());
    let l = layout(Rect::new(0.0, 40.0, 48.0, 700.0), &s, &Theme::sumi_dark());
    let chips: Vec<Rect> = l.spaces.iter().map(|&(_, r)| r).collect();
    assert!(chips.len() > 1);
    assert!(chips.windows(2).all(|w| w[0].bottom() <= w[1].y && w[0].x == w[1].x));
    assert!(items(&l).iter().any(|i| i.target == HitTarget::WorkspaceBtn));
    let list = items(&l).iter().find(|i| i.target == HitTarget::TabListBtn).expect("list").rect;
    assert!(chips.iter().all(|r| r.x >= 0.0 && r.right() <= 48.0 && r.bottom() < list.y));
    assert!(shown(&l, 1).is_some());
}

#[test]
fn the_current_space_is_never_dropped_from_the_row() {
    let mut s = state(2, 0, 1);
    s.snap.workspaces = (0..30).map(|i| format!("Espaço {i}")).collect();
    s.snap.workspaces.push("Trabalho".into());
    let l = layout(Rect::new(0.0, 40.0, 1000.0, 38.0), &s, &Theme::sumi_dark());
    let current = items(&l).iter().find(|i| i.target == HitTarget::WorkspaceBtn).expect("current");
    assert!(current.rect.right() <= 400.0);
    assert!(l.spaces.len() > 1);
}

#[derive(Default)]
struct Rec {
    icons: RefCell<Vec<Icon>>,
    clips: RefCell<Vec<Rect>>,
    stack: RefCell<Vec<Rect>>,
    texts: RefCell<Vec<(Rect, Option<Rect>)>>,
    icon_places: RefCell<Vec<(Icon, Rect, Option<Rect>)>>,
}

impl Surface for Rec {
    fn fill_rect(&self, _: Rect, _: Color) {}
    fn round_rect(&self, _: Rect, _: f64, _: Color, _: Option<Color>) {}
    fn text(&self, _: Font, _: &str, r: Rect, _: Color, _: Align) {
        let outer = self.stack.borrow().first().copied();
        self.texts.borrow_mut().push((r, outer));
    }
    fn line(&self, _: f64, _: f64, _: f64, _: f64, _: Color, _: f64) {}
    fn polyline(&self, _: &[(f64, f64)], _: Color, _: f64) {}
    fn polygon(&self, _: &[(f64, f64)], _: Option<Color>, _: Option<(Color, f64)>) {}
    fn circle(&self, _: f64, _: f64, _: f64, _: Option<Color>, _: Option<(Color, f64)>) {}
    fn arc(&self, _: Rect, _: f64, _: f64, _: f64, _: f64, _: Color, _: f64) {}
    fn with_clip<F: FnOnce()>(&self, r: Rect, f: F) {
        self.clips.borrow_mut().push(r);
        self.stack.borrow_mut().push(r);
        f();
        self.stack.borrow_mut().pop();
    }
    fn draw_icon(&self, icon: Icon, bounds: Rect, _: Color) {
        self.icons.borrow_mut().push(icon);
        let outer = self.stack.borrow().first().copied();
        self.icon_places.borrow_mut().push((icon, bounds, outer));
    }
}

#[test]
fn tabs_draw_inside_the_clip_and_buttons_outside() {
    let theme = Theme::sumi_dark();
    let col = Rect::new(0.0, 40.0, 232.0, 469.0);
    let mut s = state(40, 0, 1);
    assert!(scroll_by(&mut s, col, &theme, 20.0));
    let l = layout(col, &s, &theme);
    let rec = Rec::default();
    draw(&rec, &l, &s, &theme);
    assert!(rec.clips.borrow().contains(&l.clip));
    let texts = rec.texts.borrow();
    let tab_texts: Vec<_> = texts.iter().filter(|(_, o)| o.is_some()).collect();
    assert!(!tab_texts.is_empty());
    for (_, outer) in &tab_texts {
        assert_eq!(*outer, Some(l.clip));
    }
    for (r, outer) in texts.iter().filter(|(_, o)| o.is_none()) {
        assert!(r.y < l.clip.y, "texto sem recorte deve ser fixo acima da lista");
        let _ = outer;
    }
    let places = rec.icon_places.borrow();
    let buttons: Vec<_> = places.iter().filter(|(i, _, _)| *i == Icon::Plus || *i == Icon::ChevronDown).collect();
    assert!(buttons.iter().any(|(i, _, _)| *i == Icon::Plus));
    for (_, bounds, outer) in buttons {
        assert_eq!(*outer, None);
        assert!(bounds.y >= l.clip.bottom() - 0.01);
    }
}

#[test]
fn the_narrow_summary_button_marks_a_private_tab() {
    let theme = Theme::sumi_dark();
    let mut s = state(3, 0, 2);
    for private in [false, true] {
        s.snap.tabs[1].private = private;
        let l = layout(Rect::new(0.0, 40.0, 390.0, 38.0), &s, &theme);
        let rec = Rec::default();
        draw(&rec, &l, &s, &theme);
        assert_eq!(rec.icons.borrow().contains(&Icon::Lock), private);
        assert_eq!(item_name(&l, &s, HitTarget::TabListBtn).contains("privada"), private);
    }
}

#[test]
fn the_active_private_tab_draws_lock_in_fav() {
    let theme = Theme::sumi_dark();
    let mut s = state(2, 0, 1);
    assert!(s.snap.tabs[0].active);
    for private in [false, true] {
        s.snap.tabs[0].private = private;
        let l = layout(Rect::new(0.0, 40.0, 1000.0, 38.0), &s, &theme);
        let rec = Rec::default();
        draw(&rec, &l, &s, &theme);
        assert_eq!(rec.icons.borrow().contains(&Icon::Lock), private);
    }
}

#[test]
fn a_loading_active_private_tab_draws_lock() {
    let theme = Theme::sumi_dark();
    let mut s = state(2, 0, 1);
    assert!(s.snap.tabs[0].active);
    s.snap.tabs[0].private = true;
    s.snap.tabs[0].loading = true;
    let l = layout(Rect::new(0.0, 40.0, 1000.0, 38.0), &s, &theme);
    let rec = Rec::default();
    draw(&rec, &l, &s, &theme);
    assert!(rec.icons.borrow().contains(&Icon::Lock));
}

#[test]
fn a_loading_background_private_tab_draws_lock() {
    let theme = Theme::sumi_dark();
    let mut s = state(2, 0, 1);
    assert!(!s.snap.tabs[1].active);
    s.snap.tabs[1].private = true;
    s.snap.tabs[1].loading = true;
    let l = layout(Rect::new(0.0, 40.0, 1000.0, 38.0), &s, &theme);
    let rec = Rec::default();
    draw(&rec, &l, &s, &theme);
    assert!(rec.icons.borrow().contains(&Icon::Lock));
}

#[test]
fn scroll_limits() {
    let theme = Theme::sumi_dark();
    let col = Rect::new(0.0, 40.0, 232.0, 469.0);
    let mut s = state(40, 0, 1);
    assert!(!scroll_by(&mut s, col, &theme, -1000.0));
    assert_eq!(s.tab_offset, 0.0);
    assert!(scroll_by(&mut s, col, &theme, 1e6));
    let l = layout(col, &s, &theme);
    assert!(l.max_scroll > 0.0);
    assert_eq!(s.tab_offset, l.max_scroll);
    assert!(!scroll_by(&mut s, col, &theme, 1.0));
}

#[test]
fn nothing_scrolls_when_it_fits() {
    let theme = Theme::sumi_dark();
    let col = Rect::new(0.0, 40.0, 232.0, 469.0);
    let mut s = state(3, 0, 1);
    assert!(!scroll_by(&mut s, col, &theme, 100.0));
    assert_eq!(s.tab_offset, 0.0);
}

#[test]
fn active_stays_visible() {
    let theme = Theme::sumi_dark();
    let col = Rect::new(0.0, 40.0, 232.0, 469.0);
    let mut s = state(40, 0, 25);
    s.tab_reveal = true;
    let l = layout(col, &s, &theme);
    assert!(shown(&l, 25).is_some());
}

#[test]
fn scrolled_hits_only_visible() {
    let theme = Theme::sumi_dark();
    let area = Rect::new(0.0, 40.0, 232.0, 469.0);
    let mut s = state(40, 0, 1);
    assert!(scroll_by(&mut s, area, &theme, 300.0));
    let l = layout(area, &s, &theme);
    for item in items(&l).iter().filter(|i| matches!(i.target, HitTarget::Tab(_))) {
        assert!(item.rect.y >= area.y && item.rect.bottom() <= area.bottom());
    }
    assert!(shown(&l, 1).is_none());
}

#[test]
fn close_last_with_list_scrolled() {
    let theme = Theme::sumi_dark();
    let col = Rect::new(0.0, 40.0, 232.0, 469.0);
    let mut s = state(40, 0, 1);
    assert!(scroll_by(&mut s, col, &theme, 1e6));
    s.snap.tabs.truncate(3);
    let l = layout(col, &s, &theme);
    assert_eq!(l.scroll_offset, 0.0);
    for id in 1..=3 {
        assert!(shown(&l, id).is_some());
    }
}

#[test]
fn partial_tab_clipped_top_and_bottom() {
    let theme = Theme::sumi_dark();
    let col = Rect::new(0.0, 40.0, 232.0, 469.0);
    let mut s = state(40, 0, 1);
    assert!(scroll_by(&mut s, col, &theme, 20.0));
    let l = layout(col, &s, &theme);
    let top_entry = l
        .entries
        .iter()
        .find(|e| e.rect.y < l.clip.y - 0.01 && e.rect.bottom() > l.clip.y + 1.0)
        .expect("partial top tab");
    let top_item = shown(&l, top_entry.id).expect("top tab item");
    assert!(top_item.y >= l.clip.y - 0.01 && top_item.bottom() <= l.clip.bottom() + 0.01);
    let x = top_item.x + 20.0;
    assert_eq!(hit_test(&l, x, l.clip.y + 1.0), HitTarget::Tab(top_entry.id));
    assert_ne!(hit_test(&l, x, top_entry.rect.y + 1.0), HitTarget::Tab(top_entry.id));

    let mut found_bottom = false;
    for step in 0..400 {
        let mut sb = state(40, 0, 1);
        sb.tab_reveal = false;
        sb.tab_offset = step as f64 * 7.0;
        let lb = layout(col, &sb, &theme);
        if let Some(bot_entry) = lb
            .entries
            .iter()
            .find(|e| e.rect.y < lb.clip.bottom() && e.rect.bottom() > lb.clip.bottom() + 1.0)
        {
            let bot_item = shown(&lb, bot_entry.id).expect("bottom tab item");
            assert!(bot_item.y >= lb.clip.y - 0.01 && bot_item.bottom() <= lb.clip.bottom() + 0.01);
            let bx = bot_item.x + 20.0;
            assert_eq!(hit_test(&lb, bx, lb.clip.bottom() - 1.0), HitTarget::Tab(bot_entry.id));
            assert_ne!(hit_test(&lb, bx, bot_entry.rect.bottom() - 1.0), HitTarget::Tab(bot_entry.id));
            found_bottom = true;
            break;
        }
    }
    assert!(found_bottom, "partial bottom tab");
}

#[test]
fn all_60_pinned_plus_5_reachable() {
    let theme = Theme::sumi_dark();
    let col = Rect::new(0.0, 40.0, 232.0, 469.0);
    for id in 1..=65 {
        let s = state(65, 60, id);
        let l = layout(col, &s, &theme);
        assert!(shown(&l, id).is_some(), "tab {id} unreachable");
    }
}

#[test]
fn wheel_position_survives_title_change() {
    let theme = Theme::sumi_dark();
    let col = Rect::new(0.0, 40.0, 232.0, 469.0);
    let mut s = state(40, 0, 1);
    assert!(scroll_by(&mut s, col, &theme, 300.0));
    let off = s.tab_offset;
    s.snap.tabs[10].title = "Novo título".into();
    let l = layout(col, &s, &theme);
    assert_eq!(l.scroll_offset, off);
}

#[test]
fn tiny_column_no_panic() {
    let theme = Theme::sumi_dark();
    let rects = [
        Rect::new(0.0, 0.0, 61.0, 62.0),
        Rect::new(0.0, 40.0, 100.0, 101.0),
        Rect::new(0.0, 40.0, 232.0, 233.0),
    ];
    for rect in rects {
        let s = state(65, 60, 30);
        let l = layout(rect, &s, &theme);
        for item in items(&l) {
            assert!(item.rect.w >= 0.0 && item.rect.h >= 0.0);
        }
        for item in items(&l).iter().filter(|i| matches!(i.target, HitTarget::Tab(_))) {
            assert!(item.rect.y >= l.clip.y - 0.01 && item.rect.bottom() <= l.clip.bottom() + 0.01);
        }
        for item in items(&l).iter().filter(|i| matches!(i.target, HitTarget::TabClose(_))) {
            assert!(item.rect.y >= l.clip.y - 0.01 && item.rect.bottom() <= l.clip.bottom() + 0.01);
        }
        if l.clip.h >= TAB_H {
            assert!(items(&l).iter().any(|i| matches!(i.target, HitTarget::Tab(_))));
        }
    }
}

#[test]
fn logical_sizes_150_percent() {
    let theme = Theme::sumi_dark();
    let mut rects = Vec::new();
    for scale in [1.0_f64, 1.5_f64] {
        for width in [232.0, 48.0] {
            rects.push(Rect::new(0.0, 40.0, width, 1200.0 / scale - 40.0));
        }
    }
    assert_ne!(rects[0], rects[2]);
    assert_ne!(rects[1], rects[3]);
    for rect in rects {
        let mut s = state(40, 0, 1);
        assert!(scroll_by(&mut s, rect, &theme, 200.0));
        let l = layout(rect, &s, &theme);
        for item in items(&l).iter().filter(|i| matches!(i.target, HitTarget::Tab(_))) {
            assert!(item.rect.y >= l.clip.y - 0.01 && item.rect.bottom() <= l.clip.bottom() + 0.01);
        }
    }
}
