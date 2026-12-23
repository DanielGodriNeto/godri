//! Single source of the native UI geometry. Values are logical pixels with every
//! edge snapped once to the physical grid of `LayoutKey::scale`, so GDI paint
//! and the page window (positioned in logical pixels) round to the same pixel.

use std::cell::Cell;

use super::canvas::Rect;
use super::theme::Theme;

mod v4;

/// Width of one window control; mirrors the private `WIN_W` of `tabbar`.
const WIN_W: f64 = 46.0;
/// The tab list menu opens this far from the right edge, never left of `MENU_MIN_X`.
const TABS_MENU_FROM_RIGHT: f64 = 250.0;
const MENU_MIN_X: f64 = 8.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TabsPosition {
    #[default]
    Top,
    Left,
    Bottom,
    Right,
    Off,
}

impl TabsPosition {
    pub fn from_setting(text: Option<&str>) -> Self {
        match text {
            Some("bottom") => Self::Bottom,
            Some("left") => Self::Left,
            Some("right") => Self::Right,
            // "off" is intentionally mapped to Top until the web UI exposes it.
            _ => Self::Top,
        }
    }

    pub fn from_settings(settings: &crate::settings::Settings) -> Self {
        Self::from_setting(settings.value().get("tabPosition").and_then(|s| s.as_str()))
    }
}

/// Which window the geometry describes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Shell {
    /// The window painted today: tabs on top, rail and side panel on the left.
    /// `tabs`, `vtabs_w`, `mesa_open`, `mesa_push_w` and `foot_h` do not apply.
    #[default]
    Classic,
    /// The v4 mockup. Becomes the only one when the strip and tab row are drawn.
    V4,
}

/// Everything the geometry depends on. Equal keys give equal layouts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LayoutKey {
    pub width: f64,
    pub height: f64,
    pub scale: f64,
    pub compact: bool,
    pub shell: Shell,
    pub tabs: TabsPosition,
    /// Requested width of side tabs: 232, or 48 when collapsed.
    pub vtabs_w: f64,
    pub fullscreen: bool,
    /// Width of the open drawer (the classic side panel); zero while closed.
    pub drawer_w: f64,
    pub mesa_open: bool,
    /// Zero (default): the Mesa floats over the page. Above zero it pushes it.
    pub mesa_push_w: f64,
    /// Height taken from the top of the page (find bar, permission prompt).
    pub inset_top: f64,
    /// Height of the agent footer under the page; zero while hidden.
    pub foot_h: f64,
}

impl Default for LayoutKey {
    fn default() -> Self {
        Self {
            width: 0.0,
            height: 0.0,
            scale: 1.0,
            compact: false,
            shell: Shell::Classic,
            tabs: TabsPosition::Top,
            vtabs_w: 232.0,
            fullscreen: false,
            drawer_w: 0.0,
            mesa_open: false,
            mesa_push_w: 0.0,
            inset_top: 0.0,
            foot_h: 0.0,
        }
    }
}

/// One rectangle per region; a hidden region is empty.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Layout {
    /// First row, present in every tab position: it holds the window controls.
    pub titlebar: Rect,
    /// Title bar minus the window controls. With tabs on top the strip lies
    /// over it and `tabbar` decides what is left to drag.
    pub drag: Rect,
    pub win_min: Rect,
    pub win_max: Rect,
    pub win_close: Rect,
    /// Tab strip; empty when off. On top it is the whole title bar row.
    pub tabs: Rect,
    pub toolbar: Rect,
    /// Icon rail.
    pub rail: Rect,
    /// Drawer; in the classic shell, the side panel right of the rail.
    pub drawer: Rect,
    /// Mesa; empty while closed.
    pub mesa: Rect,
    /// Agent footer.
    pub foot: Rect,
    /// Page area (a child HWND, so GDI paint under it is hidden).
    pub content: Rect,
    /// Band reserved over the page (`inset_top`): find bar, permission, warnings.
    pub banner: Rect,
    /// Tabs off: window-edge strip that reveals them; the page gives it up.
    pub edge: Rect,
    /// Tabs off: where the revealed tabs float, over the page (their own window).
    pub tabs_reveal: Rect,
    pub statusbar: Rect,
    pub tabs_menu_x: f64,
}

impl Layout {
    /// Classic sidebar: the rail and the side panel next to it.
    pub fn sidebar(&self) -> Rect {
        let right = self.rail.right().max(self.drawer.right());
        Rect::new(self.rail.x, self.rail.y, right - self.rail.x, self.rail.h)
    }

    fn map(self, f: impl Fn(Rect) -> Rect) -> Self {
        Self {
            titlebar: f(self.titlebar),
            drag: f(self.drag),
            win_min: f(self.win_min),
            win_max: f(self.win_max),
            win_close: f(self.win_close),
            tabs: f(self.tabs),
            toolbar: f(self.toolbar),
            rail: f(self.rail),
            drawer: f(self.drawer),
            mesa: f(self.mesa),
            foot: f(self.foot),
            content: f(self.content),
            banner: f(self.banner),
            edge: f(self.edge),
            tabs_reveal: f(self.tabs_reveal),
            statusbar: f(self.statusbar),
            tabs_menu_x: self.tabs_menu_x,
        }
    }
}

/// Rounds both edges to physical pixels, so neighbours stay adjacent.
fn snap(r: Rect, scale: f64) -> Rect {
    let edge = |v: f64| (v * scale).round() / scale;
    let (x, y) = (edge(r.x), edge(r.y));
    Rect::new(x, y, edge(r.right()) - x, edge(r.bottom()) - y)
}

/// Last layout computed, so hit test, damage and paint share one computation.
#[derive(Debug, Default)]
pub struct Cache {
    slot: Cell<Option<(LayoutKey, Layout)>>,
    #[cfg(test)]
    pub computed: Cell<u32>,
}

impl Cache {
    pub fn get(&self, key: LayoutKey) -> Layout {
        match self.slot.get() {
            Some((cached, layout)) if cached == key => layout,
            _ => {
                let layout = compute(key);
                self.slot.set(Some((key, layout)));
                #[cfg(test)]
                self.computed.set(self.computed.get() + 1);
                layout
            }
        }
    }
}

pub fn compute(key: LayoutKey) -> Layout {
    let tabs_menu_x = (key.width - TABS_MENU_FROM_RIGHT).max(MENU_MIN_X);
    let layout = if key.fullscreen {
        fullscreen(key)
    } else {
        match key.shell {
            Shell::Classic => classic(key),
            Shell::V4 => v4::compute(key),
        }
    };
    Layout { tabs_menu_x, ..layout }.map(|r| snap(r, key.scale))
}

/// Only the page, plus what must stay visible: the reserved band and the agent footer.
fn fullscreen(key: LayoutKey) -> Layout {
    let (w, h) = (key.width.max(1.0), key.height.max(1.0));
    let inset = key.inset_top.min(h).max(0.0);
    let foot_h = key.foot_h.min(h - inset).max(0.0);
    Layout {
        banner: Rect::new(0.0, 0.0, w, inset),
        content: Rect::new(0.0, inset, w, h - inset - foot_h),
        foot: Rect::new(0.0, h - foot_h, w, foot_h),
        ..Layout::default()
    }
}

fn classic(key: LayoutKey) -> Layout {
    let theme = Theme { compact: key.compact, ..Theme::vivaldi_dark() };
    let LayoutKey { width, height, .. } = key;
    let (title_h, rail_w, status_h) = (theme.tabbar_h(), theme.rail_w(), theme.statusbar_h());

    let titlebar = Rect::new(0.0, 0.0, width, title_h);
    let win_x = width - WIN_W * 3.0;
    let win_button = |i: f64| Rect::new(win_x + WIN_W * i, 0.0, WIN_W, title_h);

    let top = title_h + theme.toolbar_h();
    let status_top = (height - status_h).max(top);
    // The body keeps at least 1 px even when the window is shorter than the bars.
    let bottom = (height - status_h).max(top + 1.0);
    let side_w = (rail_w + key.drawer_w).min(width.max(0.0));
    let left = rail_w + key.drawer_w;

    Layout {
        titlebar,
        drag: Rect::new(0.0, 0.0, win_x.max(0.0), title_h),
        win_min: win_button(0.0),
        win_max: win_button(1.0),
        win_close: win_button(2.0),
        tabs: titlebar,
        toolbar: Rect::new(0.0, title_h, width, theme.toolbar_h()),
        rail: Rect::new(0.0, top, rail_w.min(side_w), bottom - top),
        drawer: Rect::new(rail_w, top, (side_w - rail_w).max(0.0), bottom - top),
        content: Rect::new(
            left,
            top + key.inset_top,
            (width - left).max(1.0),
            (bottom - top - key.inset_top).max(1.0),
        ),
        statusbar: Rect::new(0.0, status_top, width, status_h),
        banner: Rect::new(left, top, (width - left).max(1.0), key.inset_top),
        ..Layout::default()
    }
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod v4_tests;
