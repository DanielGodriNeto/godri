//! Hover card of a tab: title and address, no thumbnail. The host owns the
//! layer and the 500 ms delay.

use crate::state::{ChromeState, HitTarget};
use crate::surface::{Align, Font, Rect, Surface};
use crate::theme::Theme;

const W: f64 = 240.0;
const H: f64 = 48.0;
const OFFSET: f64 = 6.0;
const MARGIN: f64 = 4.0;

/// Copy of what the floating layer shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Recorte {
    pub title: String,
    pub url: String,
}

pub fn recorte(state: &ChromeState) -> Option<Recorte> {
    let (HitTarget::Tab(id) | HitTarget::TabClose(id)) = state.hovered else { return None };
    let tab = state.snap.tabs.iter().find(|t| t.id == id)?;
    Some(Recorte { title: tab.title.clone(), url: ChromeState::display_url(&tab.url).to_string() })
}

pub fn size(window: Rect) -> (f64, f64) {
    (W.min((window.w - MARGIN * 2.0).max(0.0)), H)
}

/// Where the card goes: beside the tab bar, never over it.
pub fn place(window: Rect, bar: Rect, tab: Rect) -> Rect {
    let (w, h) = size(window);
    let (x, y) = if bar.h <= bar.w {
        let below = bar.y <= 100.0;
        (tab.x, if below { bar.bottom() + OFFSET } else { bar.y - h - OFFSET })
    } else if bar.x > window.x {
        (bar.x - w - OFFSET, tab.y)
    } else {
        (bar.right() + OFFSET, tab.y)
    };
    let clamp = |v: f64, low: f64, high: f64| v.min(high - MARGIN).max(low + MARGIN);
    Rect::new(clamp(x, window.x, window.right() - w), clamp(y, window.y, window.bottom() - h), w, h)
}

pub fn draw<S: Surface + ?Sized>(c: &S, rect: Rect, card: &Recorte, theme: &Theme) {
    c.round_rect(rect, 6.0, theme.bg3, Some(theme.line));
    let title = Rect::new(rect.x + 8.0, rect.y + 6.0, rect.w - 16.0, 18.0);
    c.with_clip(title, || c.text(Font::Bold, &card.title, title, theme.text, Align::Left));
    let url = Rect::new(title.x, title.bottom(), title.w, 16.0);
    c.with_clip(url, || c.text(Font::Small, &card.url, url, theme.text2, Align::Left));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follows_the_hovered_tab() {
        let mut s = ChromeState::default();
        assert_eq!(recorte(&s), None);
        let id = s.open_tab("Docs");
        s.hovered = HitTarget::Tab(id);
        assert_eq!(recorte(&s).expect("card").title, "Docs");
    }

    #[test]
    fn never_covers_the_bar_and_stays_in_the_window() {
        for width in [390.0, 640.0, 1000.0] {
            let window = Rect::new(0.0, 0.0, width, 760.0);
            let bars = [
                Rect::new(0.0, 40.0, width, 38.0),
                Rect::new(0.0, 698.0, width, 38.0),
                Rect::new(0.0, 40.0, 48.0, 700.0),
                Rect::new(width - 48.0, 40.0, 48.0, 700.0),
            ];
            for bar in bars {
                let tab = Rect::new(bar.right() - 40.0, bar.bottom() - 34.0, 36.0, 32.0);
                let r = place(window, bar, tab);
                assert!(r.x >= 0.0 && r.right() <= width && r.y >= 0.0 && r.bottom() <= 760.0, "{r:?}");
                let apart = r.right() <= bar.x || bar.right() <= r.x || r.bottom() <= bar.y || bar.bottom() <= r.y;
                assert!(apart, "{width} {bar:?} {r:?}");
            }
        }
    }
}
