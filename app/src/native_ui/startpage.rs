use super::canvas::{Align, Canvas, Rect};
use super::theme::Theme;
use super::{ChromeState, HitTarget};

const TILES: [(&str, &str, &str); 8] = [
    ("Google", "https://www.google.com/", "google.com"),
    ("YouTube", "https://www.youtube.com/", "youtube.com"),
    ("GitHub", "https://github.com/", "github.com"),
    ("Wikipedia", "https://www.wikipedia.org/", "wikipedia.org"),
    ("DuckDuckGo", "https://duckduckgo.com/", "duckduckgo.com"),
    ("Reddit", "https://www.reddit.com/", "reddit.com"),
    ("Twitch", "https://www.twitch.tv/", "twitch.tv"),
    ("MDN", "https://developer.mozilla.org/", "developer.mozilla.org"),
];

struct Layout {
    hero: Rect,
    workspace_chip: Rect,
    engine_badge: Rect,
    search: Rect,
    tiles: Vec<Rect>,
    cheat: Rect,
}

fn workspace_label(workspace: &str) -> String {
    let name = if workspace.trim().is_empty() { "Geral" } else { workspace.trim() };
    format!("Espaço: {name}")
}

fn engine_label(engine: &str) -> String {
    let name = if engine.trim().is_empty() { "Nativo" } else { engine.trim() };
    format!("Motor: {name}")
}

fn chip_width(label: &str) -> f64 {
    (label.chars().count() as f64 * 7.0 + 28.0).clamp(72.0, 260.0)
}

fn column_count(rect: Rect) -> usize {
    if rect.w < 760.0 { 3 } else { 4 }
}

fn layout(rect: Rect, workspace: &str, engine: &str) -> Layout {
    let narrow = rect.w < 760.0;
    let pad_x = if narrow { 16.0 } else { 40.0 };
    let cols = column_count(rect);
    let avail = (rect.w - 2.0 * pad_x).max(0.0);

    let hero = Rect::new(rect.x, rect.y + 32.0, rect.w, 44.0);

    let ws_label = workspace_label(workspace);
    let eng_label = engine_label(engine);
    let ws_w = chip_width(&ws_label);
    let eng_w = chip_width(&eng_label);
    let gap = 8.0;
    let chip_h = 26.0;
    let chip_y = hero.bottom() + 4.0;
    let start_x = rect.x + ((rect.w - (ws_w + gap + eng_w)) / 2.0).max(pad_x);
    let workspace_chip = Rect::new(start_x, chip_y, ws_w, chip_h);
    let engine_badge = Rect::new(start_x + ws_w + gap, chip_y, eng_w, chip_h);

    let search_y = chip_y + chip_h + 24.0;
    let search_w = (rect.w - 2.0 * pad_x).min(726.0).max(120.0);
    let search = Rect::new(rect.x + (rect.w - search_w) / 2.0, search_y, search_w, 46.0);

    let grid_top = search.bottom() + 26.0;
    let grid_w = avail.min(if narrow { 492.0 } else { 640.0 });
    let gap_x = 12.0;
    let gap_y = 12.0;
    let tile_h = 110.0;
    let tile_w = ((grid_w - gap_x * (cols - 1) as f64) / cols as f64).max(0.0);
    let grid_x = rect.x + (rect.w - grid_w) / 2.0;
    let tiles = (0..TILES.len())
        .map(|i| {
            let col = (i % cols) as f64;
            let row = (i / cols) as f64;
            Rect::new(
                grid_x + col * (tile_w + gap_x),
                grid_top + row * (tile_h + gap_y),
                tile_w,
                tile_h,
            )
        })
        .collect();

    let cheat_w = (rect.w - 2.0 * pad_x).min(620.0).max(120.0);
    let cheat = Rect::new(
        rect.x + (rect.w - cheat_w) / 2.0,
        rect.bottom() - 22.0 - 24.0,
        cheat_w,
        24.0,
    );

    Layout { hero, workspace_chip, engine_badge, search, tiles, cheat }
}

pub fn draw(c: &Canvas<'_>, rect: Rect, state: &ChromeState, theme: &Theme) {
    c.fill_rect(rect, theme.bg1);
    let l = layout(rect, &state.snap.workspace, state.snap.engine_label);

    c.text(c.fonts.hero, "GODRI", l.hero, theme.text, Align::Center);

    let ws = workspace_label(&state.snap.workspace);
    c.round_rect(l.workspace_chip, 13.0, theme.bg2, Some(theme.line));
    c.text(c.fonts.small, &ws, l.workspace_chip, theme.text2, Align::Center);

    let eng = engine_label(state.snap.engine_label);
    c.round_rect(l.engine_badge, 13.0, theme.bg2, Some(theme.line));
    c.text(c.fonts.small, &eng, l.engine_badge, theme.text2, Align::Center);

    let search_hover = state.hovered == HitTarget::StartSearch;
    let search_fill = if search_hover { theme.bg3 } else { theme.bg2 };
    let search_stroke = if search_hover { theme.accent } else { theme.line };
    c.round_rect(l.search, 12.0, search_fill, Some(search_stroke));
    let search_inner = Rect::new(l.search.x + 16.0, l.search.y, (l.search.w - 32.0).max(0.0), l.search.h);
    c.text(c.fonts.ui, "Pesquisar na web ou digitar endereço...", search_inner, theme.text3, Align::Left);

    for (i, (title, url, domain)) in TILES.iter().enumerate() {
        let t = l.tiles[i];
        let hovered = state.hovered == HitTarget::SpeedDial((*url).to_string());
        let fill = if hovered { theme.bg3 } else { theme.bg2 };
        let stroke = if hovered { theme.accent } else { theme.line };
        c.round_rect(t, 10.0, fill, Some(stroke));

        let badge_size = 44.0;
        let badge = Rect::new(t.x + (t.w - badge_size) / 2.0, t.y + 12.0, badge_size, badge_size);
        c.round_rect(badge, 12.0, theme.accent, None);
        let monogram: String = title.chars().next().map(|ch| ch.to_ascii_uppercase()).unwrap_or('?').to_string();
        c.text(c.fonts.bold, &monogram, badge, theme.text, Align::Center);

        let title_r = Rect::new(t.x + 6.0, t.y + 62.0, (t.w - 12.0).max(0.0), 20.0);
        c.text(c.fonts.bold, title, title_r, theme.text, Align::Center);
        let domain_r = Rect::new(t.x + 6.0, t.y + 82.0, (t.w - 12.0).max(0.0), 18.0);
        c.text(c.fonts.small, domain, domain_r, theme.text3, Align::Center);
    }

    c.round_rect(l.cheat, 8.0, theme.bg2, Some(theme.line));
    c.text(
        c.fonts.small,
        "Ctrl+T Nova aba • Ctrl+L Endereço • Ctrl+W Fechar • Ctrl+Tab Alternar",
        l.cheat,
        theme.text3,
        Align::Center,
    );
}

pub fn hit_test(rect: Rect, state: &ChromeState, _theme: &Theme, x: f64, y: f64) -> HitTarget {
    let l = layout(rect, &state.snap.workspace, state.snap.engine_label);
    if l.search.contains(x, y) {
        return HitTarget::StartSearch;
    }
    for (i, (_, url, _)) in TILES.iter().enumerate() {
        if l.tiles[i].contains(x, y) {
            return HitTarget::SpeedDial((*url).to_string());
        }
    }
    HitTarget::None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::native_ui::theme::Theme;

    #[test]
    fn layout_stays_within_rect_and_is_responsive() {
        for (w, expected_cols) in [(1100.0, 4usize), (700.0, 3usize)] {
            let rect = Rect::new(40.0, 82.0, w, 680.0);
            let l = layout(rect, "Geral", "Nativo");
            assert_eq!(l.tiles.len(), 8);
            let cols = expected_cols;
            let rows = 8 / cols;
            assert!(l.hero.x >= rect.x && l.hero.right() <= rect.right());
            assert!(l.search.x >= rect.x && l.search.right() <= rect.right());
            assert!(l.search.y > l.hero.bottom());
            assert!(l.search.bottom() < l.tiles[0].y);
            assert!(l.cheat.bottom() <= rect.bottom());
            for r in [l.hero, l.workspace_chip, l.engine_badge, l.search, l.cheat] {
                assert!(r.x >= rect.x && r.right() <= rect.right(), "horizontal bounds {r:?}");
                assert!(r.y >= rect.y && r.bottom() <= rect.bottom(), "vertical bounds {r:?}");
            }
            for (i, t) in l.tiles.iter().enumerate() {
                assert!(t.x >= rect.x && t.right() <= rect.right(), "tile x {i}: {t:?}");
                assert!(t.y >= rect.y && t.bottom() <= rect.bottom(), "tile y {i}: {t:?}");
                assert!(t.w > 40.0 && t.h > 40.0);
                let col = i % cols;
                let row = i / cols;
                if col > 0 {
                    assert!(l.tiles[i - 1].right() < t.x);
                }
                if row > 0 {
                    assert!(l.tiles[i - cols].bottom() < t.y);
                }
            }
            assert_eq!(rows, 2);
            // Tiles must not overlap the cheat sheet on these sizes.
            assert!(l.tiles.iter().all(|t| t.bottom() < l.cheat.y));
        }
    }

    #[test]
    fn hit_test_maps_search_and_speed_dial_tiles() {
        let theme = Theme::vivaldi_dark();
        let state = ChromeState::default();
        let rect = Rect::new(40.0, 82.0, 1100.0, 680.0);
        let l = layout(rect, &state.snap.workspace, state.snap.engine_label);

        let s = l.search;
        assert_eq!(hit_test(rect, &state, &theme, s.x + s.w / 2.0, s.y + s.h / 2.0), HitTarget::StartSearch);
        assert_eq!(hit_test(rect, &state, &theme, rect.x + 2.0, rect.y + 2.0), HitTarget::None);

        for (i, (_, url, _)) in TILES.iter().enumerate() {
            let t = l.tiles[i];
            let hit = hit_test(rect, &state, &theme, t.x + t.w / 2.0, t.y + t.h / 2.0);
            assert_eq!(hit, HitTarget::SpeedDial((*url).to_string()), "tile {i}");
        }
        // Narrow layout also resolves tile centers.
        let narrow = Rect::new(40.0, 82.0, 700.0, 680.0);
        let ln = layout(narrow, &state.snap.workspace, state.snap.engine_label);
        let last = ln.tiles[7];
        assert_eq!(
            hit_test(narrow, &state, &theme, last.x + last.w / 2.0, last.y + last.h / 2.0),
            HitTarget::SpeedDial(TILES[7].1.to_string())
        );
    }
}
