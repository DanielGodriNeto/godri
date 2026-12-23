//! Painting of the v4 tab line.

use super::{Entry, Form, L};
use crate::icons::Icon;
use crate::state::{ChromeState, ChromeTab, HitTarget};
use crate::surface::{Align, Font, Rect, Surface};
use crate::theme::Theme;

pub fn draw<S: Surface + ?Sized>(c: &S, l: &L, state: &ChromeState, theme: &Theme) {
    let area = l.area;
    c.fill_rect(area, theme.chrome2);
    if l.form == Form::Edge {
        c.fill_rect(Rect::new(area.x + 2.0, area.y, 2.0, area.h), theme.line_strong);
        return;
    }
    // The divider faces the page: rows low in the window are the bottom position.
    let line = match l.form {
        Form::Row if area.y > 100.0 => Rect::new(area.x, area.y, area.w, 1.0),
        Form::Row => Rect::new(area.x, area.bottom() - 1.0, area.w, 1.0),
        _ if area.x > 0.0 => Rect::new(area.x, area.y, 1.0, area.h),
        _ => Rect::new(area.right() - 1.0, area.y, 1.0, area.h),
    };
    c.fill_rect(line, theme.line);

    for &(i, r) in &l.spaces {
        let Some(name) = state.snap.workspaces.get(i) else { continue };
        let current = *name == state.snap.workspace;
        if current {
            c.round_rect(r, 4.0, theme.bg3, Some(theme.line));
        }
        let label = match l.form {
            Form::Icons => &name[..name.chars().next().map_or(0, char::len_utf8)],
            _ => name.as_str(),
        };
        c.text(Font::Ui, label, r, if current { theme.text } else { theme.text2 }, Align::Center);
    }

    c.with_clip(l.clip, || {
        for entry in &l.entries {
            if let Some(tab) = state.snap.tabs.get(entry.index) {
                draw_tab(c, l, entry, tab, state, theme);
            }
        }
    });

    for item in &l.items {
        let r = item.rect;
        let hovered = state.hovered == item.target;
        let icon = match item.target {
            HitTarget::NewTab => Icon::Plus,
            HitTarget::TabListBtn if l.summary.is_none() => Icon::ChevronDown,
            _ => continue,
        };
        if hovered {
            c.round_rect(r, 4.0, theme.bg4, None);
        }
        let inner = Rect::new(r.x + (r.w - 16.0) / 2.0, r.y + (r.h - 16.0) / 2.0, 16.0, 16.0);
        c.draw_icon(icon, inner, if hovered { theme.text } else { theme.text2 });
    }

    if let Some((title, count)) = &l.summary {
        if let Some(item) = l.items.iter().find(|i| i.target == HitTarget::TabListBtn) {
            let r = item.rect;
            let hovered = state.hovered == HitTarget::TabListBtn;
            c.round_rect(r, 4.0, if hovered { theme.bg4 } else { theme.bg3 }, Some(theme.line));
            let mut left = r.x + 10.0;
            if l.summary_private {
                // Same badge and neutral underline as a private tab.
                let badge = Rect::new(left, r.y + (r.h - 16.0) / 2.0, 16.0, 16.0);
                c.round_rect(badge, 3.0, theme.line_strong, None);
                c.draw_icon(Icon::Lock, Rect::new(badge.x + 2.0, badge.y + 2.0, 12.0, 12.0), theme.text);
                c.fill_rect(Rect::new(r.x + 2.0, r.bottom() - 2.0, r.w - 4.0, 2.0), theme.text2);
                left += 22.0;
            }
            let text = Rect::new(left, r.y, (r.right() - 72.0 - left).max(0.0), r.h);
            c.with_clip(text, || c.text(Font::Ui, title, text, theme.text, Align::Left));
            let pill = Rect::new(r.right() - 66.0, r.y, 56.0, r.h);
            c.text(Font::Small, count, pill, theme.text2, Align::Right);
        }
    }
}

fn draw_tab<S: Surface + ?Sized>(c: &S, l: &L, e: &Entry, tab: &ChromeTab, state: &ChromeState, theme: &Theme) {
    let r = e.rect;
    let over_close = state.hovered == HitTarget::TabClose(e.id);
    let hovered = over_close || state.hovered == HitTarget::Tab(e.id);
    if tab.active {
        // The outline keeps the active tab visible on the light theme.
        c.round_rect(r, 4.0, theme.bg3, Some(theme.line));
        let color = if tab.private { theme.text2 } else { theme.accent };
        c.fill_rect(Rect::new(r.x + 2.0, r.bottom() - 2.0, r.w - 4.0, 2.0), color);
    } else if hovered {
        c.round_rect(r, 4.0, theme.bg4, None);
    }
    if tab.group.is_some() {
        c.fill_rect(Rect::new(r.x, r.y + 4.0, 2.0, r.h - 8.0), theme.line_strong);
    }

    let icon_only = tab.pinned || l.form == Form::Icons || r.w < 54.0;
    let fav_x = if icon_only { r.x + (r.w - 16.0) / 2.0 } else { r.x + 8.0 };
    let fav = Rect::new(fav_x, r.y + (r.h - 16.0) / 2.0, 16.0, 16.0);
    if tab.private {
        c.round_rect(fav, 3.0, theme.line_strong, None);
        c.draw_icon(Icon::Lock, Rect::new(fav.x + 2.0, fav.y + 2.0, 12.0, 12.0), theme.text);
        if tab.loading {
            c.circle(fav.x + 8.0, fav.y + 8.0, 10.0, None, Some((theme.text3, 1.5)));
        }
    } else if tab.loading {
        c.circle(fav.x + 8.0, fav.y + 8.0, 6.0, None, Some((theme.text3, 1.5)));
    } else {
        c.round_rect(fav, 3.0, theme.bg4, None);
        c.text(Font::Small, &e.letter, fav, theme.text, Align::Center);
    }
    let dot = state.snap.ui.agent_tab == Some(e.id);
    if icon_only {
        if dot {
            c.circle(r.right() - 6.0, r.y + 6.0, 3.0, Some(theme.agent), None);
        }
        return;
    }

    let close = l.items.iter().find(|i| i.target == HitTarget::TabClose(e.id));
    let show_close = close.filter(|_| tab.active || hovered);
    let mut end = show_close.map_or(r.right() - 8.0, |i| i.rect.x - 4.0);
    if let Some(item) = show_close {
        if over_close {
            c.round_rect(item.rect, 3.0, theme.bg0, None);
        }
        let x = item.rect;
        c.draw_icon(Icon::Close, Rect::new(x.x + 3.0, x.y + 3.0, 12.0, 12.0), theme.text2);
    }
    if tab.active && r.w >= 120.0 {
        end -= 14.0;
        let badge = Rect::new(end, r.y + 9.0, 12.0, 14.0);
        c.round_rect(badge, 2.0, theme.bg3, Some(theme.line));
        let engine = if tab.engine.eq_ignore_ascii_case("servo") { "S" } else { "C" };
        c.text(Font::Small, engine, badge, theme.text2, Align::Center);
        end -= 4.0;
    }
    if dot {
        end -= 6.0;
        c.circle(end + 3.0, r.y + r.h / 2.0, 3.0, Some(theme.agent), None);
        end -= 4.0;
    }
    if tab.audible || tab.muted {
        end -= 12.0;
        let icon = if tab.muted { Icon::Muted } else { Icon::Sound };
        c.draw_icon(icon, Rect::new(end, r.y + 10.0, 12.0, 12.0), theme.text2);
        end -= 4.0;
    }
    let text = Rect::new(fav.right() + 6.0, r.y, (end - fav.right() - 6.0).max(0.0), r.h);
    let ink = if tab.hibernated {
        theme.text3
    } else if tab.active {
        theme.text
    } else {
        theme.text2
    };
    c.with_clip(text, || c.text(Font::Ui, &tab.title, text, ink, Align::Left));
}
