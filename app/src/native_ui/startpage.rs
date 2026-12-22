use super::canvas::{Align, Canvas, Color, Rect};
use super::icons::{self, Icon};
use super::theme::{rgb, Theme};
use super::{ChromeState, HitTarget};

const SEARCH_PLACEHOLDER: &str = "Pesquisar na web ou digitar um endereço";
const CLOCK_DEFAULT: &str = "12:00";

struct DialItem {
    title: &'static str,
    url: &'static str,
    monogram: &'static str,
    color: Color,
}

fn dial_items() -> [DialItem; 3] {
    [
        DialItem {
            title: "YouTube",
            url: "https://www.youtube.com/",
            monogram: "Y",
            color: rgb(0xf1, 0xb6, 0xbf),
        },
        DialItem {
            title: "GitHub",
            url: "https://github.com/",
            monogram: "G",
            color: rgb(0xa8, 0xc7, 0xfa),
        },
        DialItem {
            title: "Wikipédia",
            url: "https://www.wikipedia.org/",
            monogram: "W",
            color: rgb(0xf1, 0xb6, 0xbf),
        },
    ]
}

struct Layout {
    tabs: Rect,
    tab_home: Rect,
    tab_compras: Rect,
    tab_viagens: Rect,
    tab_plus: Rect,
    quick_icons: [Rect; 3],
    search: Rect,
    dial: Vec<Rect>,
    cards: [Rect; 4],
    weather_input: Rect,
    weather_button: Rect,
    footer: Rect,
    footer_left: Rect,
    footer_right: Rect,
}

fn dial_cell_w(rect: Rect) -> f64 {
    let narrow = rect.w < 560.0;
    if narrow { 86.0 } else { 112.0 }
}

/// Area a hover over `target` changes on the start page.
pub fn hover_rect(rect: Rect, state: &ChromeState, target: &HitTarget) -> Option<Rect> {
    let l = layout(rect, state);
    match target {
        HitTarget::StartSearch => Some(l.search),
        HitTarget::SpeedDial(url) => dial_items().iter().zip(l.dial).find(|(i, _)| i.url == *url).map(|(_, r)| r),
        _ => None,
    }
}

fn layout(rect: Rect, _state: &ChromeState) -> Layout {
    let narrow = rect.w < 760.0;
    let pad_x = if narrow { 16.0 } else { 24.0 };
    let avail = (rect.w - 2.0 * pad_x).max(0.0);

    // Top centered pill tabs strip.
    let tab_y = rect.y + if narrow { 14.0 } else { 20.0 };
    let tab_h = 40.0;
    let strip_w = 352.0_f64.min(avail);
    let tabs = Rect::new(rect.x + (rect.w - strip_w) / 2.0, tab_y, strip_w, tab_h);
    let inner = Rect::new(tabs.x + 6.0, tabs.y + 6.0, (tabs.w - 12.0).max(0.0), tab_h - 12.0);
    let scale = if strip_w < 352.0 { (inner.w / 340.0).max(0.25) } else { 1.0 };
    let gap = 2.0;
    let tab_w = 64.0 * scale;
    let compras_w = 78.0 * scale;
    let viagens_w = 74.0 * scale;
    let plus_w = 28.0 * scale;
    let gap_w = 12.0 * scale;
    let quick_w = 28.0 * scale;
    let mut cursor = inner.x;
    let tab_home = Rect::new(cursor, inner.y, tab_w, inner.h);
    cursor += tab_w + gap;
    let tab_compras = Rect::new(cursor, inner.y, compras_w, inner.h);
    cursor += compras_w + gap;
    let tab_viagens = Rect::new(cursor, inner.y, viagens_w, inner.h);
    cursor += viagens_w + gap;
    let tab_plus = Rect::new(cursor, inner.y, plus_w, inner.h);
    cursor += plus_w + gap_w;
    let mut quick_icons = [Rect::new(0.0, 0.0, 0.0, 0.0); 3];
    for slot in &mut quick_icons {
        *slot = Rect::new(cursor, inner.y, quick_w, inner.h);
        cursor += quick_w + gap;
    }

    // Centered rounded search bar.
    let search_y = tabs.bottom() + if narrow { 14.0 } else { 18.0 };
    let search_w = avail.min(726.0).max(120.0);
    let search = Rect::new(rect.x + (rect.w - search_w) / 2.0, search_y, search_w, 46.0);

    // Speed dial pastel monogram row.
    let dial_top = search.bottom() + if narrow { 14.0 } else { 20.0 };
    let items = dial_items();
    let dial_gap = 12.0;
    let max_cell = dial_cell_w(rect);
    let cell_w = ((avail - dial_gap * items.len().saturating_sub(1) as f64) / items.len().max(1) as f64).min(max_cell).max(40.0);
    let cell_h = 78.0;
    let dial_w = cell_w * items.len() as f64 + dial_gap * items.len().saturating_sub(1) as f64;
    let dial_x = rect.x + (rect.w - dial_w) / 2.0;
    let dial: Vec<Rect> = (0..items.len())
        .map(|i| Rect::new(dial_x + i as f64 * (cell_w + dial_gap), dial_top, cell_w, cell_h))
        .collect();

    // Bottom centered floating pill.
    let footer_w = 232.0_f64.min(avail);
    let footer_h = 40.0;
    let footer = Rect::new(
        rect.x + (rect.w - footer_w) / 2.0,
        (rect.bottom() - 16.0 - footer_h).max(dial[0].bottom() + 8.0),
        footer_w,
        footer_h,
    );
    let footer_left = Rect::new(footer.x, footer.y, footer.w / 2.0, footer.h);
    let footer_right = Rect::new(footer.x + footer.w / 2.0, footer.y, footer.w / 2.0, footer.h);

    // Centered 2x2 widget grid.
    let grid_top = dial[0].bottom() + if narrow { 12.0 } else { 18.0 };
    let grid_w = avail.min(832.0).max(120.0);
    let gap_x = 18.0;
    let gap_y = 18.0;
    let available_h = (footer.y - 14.0 - grid_top).max(0.0);
    let card_h = ((available_h - gap_y) / 2.0).clamp(96.0, 156.0);
    let card_w = ((grid_w - gap_x) / 2.0).max(0.0);
    let grid_x = rect.x + (rect.w - grid_w) / 2.0;
    let card_at = |col: usize, row: usize| {
        Rect::new(
            grid_x + col as f64 * (card_w + gap_x),
            grid_top + row as f64 * (card_h + gap_y),
            card_w,
            card_h,
        )
    };
    let cards = [card_at(0, 0), card_at(1, 0), card_at(0, 1), card_at(1, 1)];

    // Weather form (bottom-right card) inner controls.
    let weather = cards[3];
    let btn_w = 96.0_f64.min((weather.w - 32.0).max(0.0));
    let btn_h = 30.0;
    let row_x = weather.x + 14.0;
    let row_w = (weather.w - 28.0).max(0.0);
    let row_y = weather.y + weather.h - 58.0;
    let input_w = (row_w - btn_w - 8.0).max(0.0);
    let weather_input = Rect::new(row_x, row_y, input_w, btn_h);
    let weather_button = Rect::new(row_x + row_w - btn_w, row_y, btn_w, btn_h);

    Layout {
        tabs,
        tab_home,
        tab_compras,
        tab_viagens,
        tab_plus,
        quick_icons,
        search,
        dial,
        cards,
        weather_input,
        weather_button,
        footer,
        footer_left,
        footer_right,
    }
}

/// Linear blend of two COLORREF colors: `t` = 0 gives `a`, 1 gives `b`.
fn mix(a: Color, b: Color, t: f64) -> Color {
    let ch = |shift: u32| {
        let (x, y) = (((a >> shift) & 0xff) as f64, ((b >> shift) & 0xff) as f64);
        ((x + (y - x) * t).round().clamp(0.0, 255.0) as u32) << shift
    };
    ch(0) | ch(8) | ch(16)
}

/// Card background with the lake showing through (GDI has no alpha, so the glyphs are
/// pre-blended toward the card color).
fn draw_card(c: &Canvas<'_>, r: Rect, page: Rect, state: &ChromeState, theme: &Theme) {
    c.round_rect(r, 10.0, theme.bg2, Some(theme.line));
    let inner = Rect::new(r.x + 3.0, r.y + 3.0, (r.w - 6.0).max(0.0), (r.h - 6.0).max(0.0));
    c.with_clip(inner, || {
        draw_koi(c, page, inner, state, mix(theme.bg2, theme.text, KOI_UNDER_CARD), mix(theme.bg2, theme.servo, KOI_UNDER_CARD));
    });
}

fn draw_header(
    c: &Canvas<'_>,
    card: Rect,
    icon: Option<Icon>,
    title: &str,
    chevron: bool,
    theme: &Theme,
) {
    let mut x = card.x + 14.0;
    if let Some(ic) = icon {
        let ir = Rect::new(x, card.y + 13.0, 16.0, 16.0);
        icons::draw(c, ic, ir, theme.text3);
        x += 22.0;
    }
    let right_pad = if chevron { 30.0 } else { 12.0 };
    let tr = Rect::new(x, card.y + 10.0, (card.x + card.w - x - right_pad).max(0.0), 20.0);
    c.text(c.fonts.small, title, tr, theme.text3, Align::Left);
    if chevron {
        let cr = Rect::new(card.right() - 26.0, card.y + 13.0, 14.0, 14.0);
        icons::draw(c, Icon::ChevronRight, cr, theme.text3);
    }
}

fn draw_list_card(
    c: &Canvas<'_>,
    card: Rect,
    icon: Icon,
    title: &str,
    items: &[(String, String)],
    empty: &str,
    page: Rect,
    state: &ChromeState,
    theme: &Theme,
) {
    draw_card(c, card, page, state, theme);
    draw_header(c, card, Some(icon), title, true, theme);
    let list_w = (card.w - 28.0).max(0.0);
    if items.is_empty() {
        let r = Rect::new(card.x + 14.0, card.y + 40.0, list_w, 20.0);
        c.text(c.fonts.small, empty, r, theme.text3, Align::Left);
        return;
    }
    for (i, (t, u)) in items.iter().take(3).enumerate() {
        let label = if t.trim().is_empty() { u.as_str() } else { t.as_str() };
        let r = Rect::new(card.x + 14.0, card.y + 38.0 + i as f64 * 20.0, list_w, 18.0);
        c.text(c.fonts.small, label, r, theme.text2, Align::Left);
    }
}

/// Card rect and text rects of the clock widget when the start page is active.
pub fn clock_card_rect(rect: Rect, state: &ChromeState) -> Option<Rect> {
    state.snap.active_url.starts_with("godri://").then(|| layout(rect, state).cards[2])
}

fn clock_text_rects(card: Rect, state: &ChromeState) -> (Rect, Rect) {
    let hm_r = Rect::new(card.x + 14.0, card.y + 36.0, (card.w - 28.0).max(0.0), 48.0);
    let date_r = Rect::new(card.x + 14.0, card.y + 86.0, (card.w - 28.0).max(0.0), 18.0);
    let _ = state;
    (hm_r, date_r)
}

/// Bounding rect of the clock's changing text (for a partial repaint).
pub fn clock_refresh_region(rect: Rect, state: &ChromeState) -> Option<Rect> {
    let card = clock_card_rect(rect, state)?;
    let (hm_r, date_r) = clock_text_rects(card, state);
    Some(Rect::new(hm_r.x, hm_r.y, hm_r.w, date_r.bottom() - hm_r.y))
}

/// Repaints only the clock's time/date text over the existing card background.
pub fn refresh_clock_text(c: &Canvas<'_>, rect: Rect, state: &ChromeState, theme: &Theme) {
    let Some(card) = clock_card_rect(rect, state) else { return };
    let (hm_r, date_r) = clock_text_rects(card, state);
    c.fill_rect(hm_r, theme.bg2);
    c.fill_rect(date_r, theme.bg2);
    let hm = if state.snap.clock_hm.trim().is_empty() {
        CLOCK_DEFAULT
    } else {
        state.snap.clock_hm.as_str()
    };
    c.text(c.fonts.hero, hm, hm_r, theme.text, Align::Left);
    if !state.snap.clock_date.trim().is_empty() {
        c.text(c.fonts.small, &state.snap.clock_date, date_r, theme.text3, Align::Left);
    }
}

/// Draws the clock card alone (also used to repaint just that card when the minute changes).
pub fn draw_clock_card(c: &Canvas<'_>, rect: Rect, state: &ChromeState, theme: &Theme) {
    if !state.snap.active_url.starts_with("godri://") {
        return;
    }
    let clock_card = layout(rect, state).cards[2];
    draw_card(c, clock_card, rect, state, theme);
    draw_header(c, clock_card, Some(Icon::History), "Relógio", false, theme);
    let hm = if state.snap.clock_hm.trim().is_empty() {
        CLOCK_DEFAULT
    } else {
        state.snap.clock_hm.as_str()
    };
    let hm_r = Rect::new(
        clock_card.x + 14.0,
        clock_card.y + 36.0,
        (clock_card.w - 28.0).max(0.0),
        48.0,
    );
    c.text(c.fonts.hero, hm, hm_r, theme.text, Align::Left);
    if !state.snap.clock_date.trim().is_empty() {
        let date_r = Rect::new(
            clock_card.x + 14.0,
            clock_card.y + 86.0,
            (clock_card.w - 28.0).max(0.0),
            18.0,
        );
        c.text(c.fonts.small, &state.snap.clock_date, date_r, theme.text3, Align::Left);
    }
}

/// Logical size of one koi glyph cell (Consolas 13 px).
pub const KOI_CELL_W: f64 = 7.15;
pub const KOI_CELL_H: f64 = 15.0;
/// How strongly the lake shows through a card (0 = hidden, 1 = full strength).
const KOI_UNDER_CARD: f64 = 0.4;

/// Grid (cols, rows) the lake needs to cover `rect`.
pub fn koi_grid(rect: Rect) -> (usize, usize) {
    ((rect.w / KOI_CELL_W).floor().max(0.0) as usize, (rect.h / KOI_CELL_H).floor().max(0.0) as usize)
}

/// Paints the koi as one monospace string per row and color (body, then coral spots).
fn draw_koi(c: &Canvas<'_>, rect: Rect, view: Rect, state: &ChromeState, body_color: Color, spot_color: Color) {
    let (cols, rows) = state.koi.size();
    if cols == 0 || rows == 0 {
        return;
    }
    let mut body = vec![vec![b' '; cols]; rows];
    let mut spots = body.clone();
    for cell in state.koi.cells() {
        let grid = if cell.spot { &mut spots } else { &mut body };
        grid[cell.row as usize][cell.col as usize] = cell.ch;
    }
    let cw = c.text_width(c.fonts.mono, "M").max(1.0);
    // Only the rows and columns inside `view` are drawn (cards ask for their own area).
    let r0 = (((view.y - rect.y) / KOI_CELL_H).floor().max(0.0)) as usize;
    let r1 = ((((view.bottom() - rect.y) / KOI_CELL_H).ceil().max(0.0)) as usize).min(rows);
    let c0 = (((view.x - rect.x) / cw).floor().max(0.0)) as usize;
    let c1 = ((((view.right() - rect.x) / cw).ceil().max(0.0)) as usize).min(cols);
    if r0 >= r1 || c0 >= c1 {
        return;
    }
    for (grid, color) in [(&body, body_color), (&spots, spot_color)] {
        for row in r0..r1 {
            let line = &grid[row][c0..c1];
            let y = rect.y + row as f64 * KOI_CELL_H;
            // Draw only the runs of glyphs (merging gaps of up to 2 blanks): short strings are much cheaper.
            for (start, end) in glyph_runs(line) {
                let r = Rect::new(rect.x + (c0 + start) as f64 * cw, y, (end - start) as f64 * cw + cw, KOI_CELL_H);
                c.text(c.fonts.mono, std::str::from_utf8(&line[start..end]).unwrap_or(""), r, color, Align::Left);
            }
        }
    }
}

/// Half-open (start, end) ranges of non-blank glyphs in `line`; gaps of up to 2 blanks stay inside a run.
fn glyph_runs(line: &[u8]) -> Vec<(usize, usize)> {
    let mut runs = Vec::new();
    let mut i = 0;
    while i < line.len() {
        if line[i] == b' ' {
            i += 1;
            continue;
        }
        let start = i;
        let mut end = i + 1;
        let mut gap = 0;
        while end < line.len() && gap <= 2 {
            gap = if line[end] == b' ' { gap + 1 } else { 0 };
            end += 1;
        }
        runs.push((start, end - gap));
        i = end;
    }
    runs
}

pub fn draw(c: &Canvas<'_>, rect: Rect, state: &ChromeState, theme: &Theme) {
    c.fill_rect(rect, theme.bg1);
    c.with_clip(rect, || draw_koi(c, rect, rect, state, theme.text, theme.servo));
    let l = layout(rect, state);

    // 1. Tabs strip.
    c.round_rect(l.tabs, 12.0, theme.bg0, None);
    c.round_rect(l.tab_home, 8.0, theme.bg3, None);
    c.text(c.fonts.small, "Início", l.tab_home, theme.text, Align::Center);
    c.text(c.fonts.small, "Compras", l.tab_compras, theme.text2, Align::Center);
    c.text(c.fonts.small, "Viagens", l.tab_viagens, theme.text2, Align::Center);
    icons::draw(c, Icon::Plus, l.tab_plus, theme.text2);
    for (slot, ic) in l.quick_icons.iter().zip([Icon::Bookmark, Icon::History, Icon::Reading]) {
        c.round_rect(*slot, 6.0, theme.bg1, None);
        let inner = Rect::new(slot.x + 4.0, slot.y + 4.0, (slot.w - 8.0).max(0.0), (slot.h - 8.0).max(0.0));
        icons::draw(c, ic, inner, theme.text2);
    }

    // 2. Search bar.
    let search_hover = state.hovered == HitTarget::StartSearch;
    let search_fill = if search_hover { theme.bg3 } else { theme.bg2 };
    let search_stroke = if search_hover { theme.accent } else { theme.line };
    c.round_rect(l.search, 14.0, search_fill, Some(search_stroke));
    let search_icon = Rect::new(l.search.x + 14.0, l.search.y + (l.search.h - 18.0) / 2.0, 18.0, 18.0);
    icons::draw(c, Icon::Search, search_icon, theme.text3);
    let search_inner = Rect::new(
        l.search.x + 38.0,
        l.search.y,
        (l.search.w - 52.0).max(0.0),
        l.search.h,
    );
    c.text(c.fonts.ui, SEARCH_PLACEHOLDER, search_inner, theme.text3, Align::Left);

    // 3. Speed dial pastel monogram squares.
    for (i, item) in dial_items().iter().enumerate() {
        let cell = l.dial[i];
        let hovered = state.hovered == HitTarget::SpeedDial(item.url.to_string());
        if hovered {
            c.round_rect(cell, 10.0, theme.bg2, None);
        }
        let side = 48.0;
        let square = Rect::new(cell.x + (cell.w - side) / 2.0, cell.y, side, side);
        c.round_rect(square, 12.0, item.color, None);
        let mono_r = Rect::new(square.x, square.y, square.w, square.h);
        c.text(c.fonts.bold, item.monogram, mono_r, rgb(0x1c, 0x1c, 0x1c), Align::Center);
        let label_r = Rect::new(cell.x + 2.0, square.bottom() + 6.0, (cell.w - 4.0).max(0.0), 18.0);
        c.text(c.fonts.small, item.title, label_r, theme.text2, Align::Center);
    }

    // 4. 2x2 widget grid.
    let bookmarks: Vec<(String, String)> = state.snap.bookmarks.iter().rev().take(3).cloned().collect();
    draw_list_card(
        c,
        l.cards[0],
        Icon::Bookmark,
        "Favoritos",
        &bookmarks,
        "Nenhum favorito ainda. Use Ctrl+D numa página.",
        rect,
        state,
        theme,
    );
    let history: Vec<(String, String)> = state.snap.history.iter().take(3).cloned().collect();
    draw_list_card(
        c,
        l.cards[1],
        Icon::History,
        "Recentes",
        &history,
        "O histórico aparece aqui.",
        rect,
        state,
        theme,
    );

    // Clock card.
    draw_clock_card(c, rect, state, theme);

    // Weather card.
    let weather_card = l.cards[3];
    draw_card(c, weather_card, rect, state, theme);
    draw_header(c, weather_card, Some(Icon::Cloud), "Clima", false, theme);
    let sub = Rect::new(
        weather_card.x + 14.0,
        weather_card.y + 36.0,
        (weather_card.w - 28.0).max(0.0),
        18.0,
    );
    c.text(
        c.fonts.small,
        "Mostre a temperatura da sua cidade.",
        sub,
        theme.text3,
        Align::Left,
    );
    c.round_rect(l.weather_input, 15.0, theme.bg1, Some(theme.line));
    let input_inner = Rect::new(
        l.weather_input.x + 12.0,
        l.weather_input.y,
        (l.weather_input.w - 24.0).max(0.0),
        l.weather_input.h,
    );
    c.text(c.fonts.small, "Ex.: Salvador", input_inner, theme.text3, Align::Left);
    c.round_rect(l.weather_button, 15.0, theme.bg3, Some(theme.line_strong));
    c.text(c.fonts.small, "Definir cidade", l.weather_button, theme.text, Align::Center);

    // 5. Floating footer pill.
    c.round_rect(l.footer, 10.0, theme.bg0, Some(theme.line));
    c.text(c.fonts.small, "+ Atalho", l.footer_left, theme.text2, Align::Center);
    c.text(c.fonts.small, "+ Widget", l.footer_right, theme.text2, Align::Center);
    let mid_x = l.footer.x + l.footer.w / 2.0;
    c.line(
        mid_x,
        l.footer.y + 8.0,
        mid_x,
        l.footer.bottom() - 8.0,
        theme.line_strong,
        1.0,
    );
}

pub fn hit_test(rect: Rect, state: &ChromeState, _theme: &Theme, x: f64, y: f64) -> HitTarget {
    let l = layout(rect, state);
    if l.search.contains(x, y) {
        return HitTarget::StartSearch;
    }
    for (i, item) in dial_items().iter().enumerate() {
        if l.dial[i].contains(x, y) {
            return HitTarget::SpeedDial(item.url.to_string());
        }
    }
    HitTarget::None
}

/// Clicks on the parts this file draws.
pub(super) fn on_click(state: &mut super::ChromeState, target: &super::HitTarget) -> Option<super::NativeAction> {
    use super::{NativeAction, HitTarget};
    Some(match target.clone() {
        HitTarget::StartSearch => {
            let url = super::ChromeState::display_url(&state.snap.active_url).to_owned();
            state.omnibox.focus_with(&url);
            NativeAction::FocusOmnibox
        }
        HitTarget::SpeedDial(url) => NativeAction::Navigate(url),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::native_ui::theme::Theme;

    #[test]
    fn layout_stays_within_rect_and_is_responsive() {
        for w in [1100.0, 700.0] {
            let rect = Rect::new(40.0, 82.0, w, 680.0);
            let state = ChromeState::default();
            let l = layout(rect, &state);
            assert_eq!(l.dial.len(), 3);
            assert!(l.tabs.x >= rect.x && l.tabs.right() <= rect.right());
            assert!(l.search.x >= rect.x && l.search.right() <= rect.right());
            assert!(l.search.y > l.tabs.bottom());
            assert!(l.search.bottom() < l.dial[0].y);
            assert!(l.dial[0].bottom() < l.cards[0].y);
            assert!(l.footer.bottom() <= rect.bottom());
            for r in [
                l.tabs,
                l.tab_home,
                l.tab_compras,
                l.tab_viagens,
                l.tab_plus,
                l.search,
                l.footer,
                l.footer_left,
                l.footer_right,
                l.weather_input,
                l.weather_button,
            ] {
                assert!(r.x >= rect.x && r.right() <= rect.right(), "horizontal bounds {r:?}");
                assert!(r.y >= rect.y && r.bottom() <= rect.bottom(), "vertical bounds {r:?}");
            }
            for slot in l.quick_icons {
                assert!(slot.x >= rect.x && slot.right() <= rect.right());
            }
            for (i, d) in l.dial.iter().enumerate() {
                assert!(d.x >= rect.x && d.right() <= rect.right(), "dial {i}: {d:?}");
                if i > 0 {
                    assert!(l.dial[i - 1].right() < d.x, "dial spacing {i}");
                }
            }
            // 2x2 cards ordered top-left, top-right, bottom-left, bottom-right.
            let [tl, tr, bl, br] = l.cards;
            assert!(tl.right() < tr.x && bl.right() < br.x);
            assert!(tl.bottom() < bl.y && tr.bottom() < br.y);
            assert!((tr.y - tl.y).abs() < 0.01 && (br.y - bl.y).abs() < 0.01);
            for (i, card) in l.cards.iter().enumerate() {
                assert!(card.x >= rect.x && card.right() <= rect.right(), "card x {i}: {card:?}");
                assert!(card.y >= rect.y && card.bottom() <= rect.bottom(), "card y {i}: {card:?}");
                assert!(l.footer.y >= card.bottom(), "footer overlaps card {i}");
            }
            // Weather controls stay inside the weather card.
            let wc = l.cards[3];
            assert!(l.weather_input.x >= wc.x && l.weather_input.right() <= wc.right());
            assert!(l.weather_button.x >= wc.x && l.weather_button.right() <= wc.right());
            assert!(l.weather_input.bottom() <= wc.bottom() && l.weather_button.bottom() <= wc.bottom());
        }
    }

    #[test]
    fn glyph_runs_split_on_wide_gaps_and_trim_blanks() {
        assert!(glyph_runs(b"     ").is_empty());
        assert_eq!(glyph_runs(b"  ab  c    d "), vec![(2, 7), (11, 12)]);
        assert_eq!(glyph_runs(b"abc"), vec![(0, 3)]);
    }

    #[test]
    fn mix_blends_channels_and_keeps_endpoints() {
        let (a, b) = (rgb(0, 100, 200), rgb(100, 200, 0));
        assert_eq!(mix(a, b, 0.0), a);
        assert_eq!(mix(a, b, 1.0), b);
        assert_eq!(mix(a, b, 0.5), rgb(50, 150, 100));
    }

    #[test]
    fn hit_test_maps_search_and_speed_dial() {
        let theme = Theme::vivaldi_dark();
        let state = ChromeState::default();
        let rect = Rect::new(40.0, 82.0, 1100.0, 680.0);
        let l = layout(rect, &state);

        let s = l.search;
        assert_eq!(
            hit_test(rect, &state, &theme, s.x + s.w / 2.0, s.y + s.h / 2.0),
            HitTarget::StartSearch
        );
        assert_eq!(hit_test(rect, &state, &theme, rect.x + 2.0, rect.y + 2.0), HitTarget::None);

        for (i, item) in dial_items().iter().enumerate() {
            let d = l.dial[i];
            let hit = hit_test(rect, &state, &theme, d.x + d.w / 2.0, d.y + d.h / 2.0);
            assert_eq!(hit, HitTarget::SpeedDial(item.url.to_string()), "dial {i}");
        }

        let narrow = Rect::new(40.0, 82.0, 700.0, 680.0);
        let ln = layout(narrow, &state);
        let last = ln.dial[2];
        assert_eq!(
            hit_test(narrow, &state, &theme, last.x + last.w / 2.0, last.y + last.h / 2.0),
            HitTarget::SpeedDial(dial_items()[2].url.to_string())
        );
    }
}
