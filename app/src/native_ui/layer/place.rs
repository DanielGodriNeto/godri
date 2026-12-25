//! Kinds, stacking order and placement. Pure: no Win32.

use godri_chrome::Rect;

/// Largest layer, in physical pixels: bounds every backbuffer (about 37 MB).
pub const MAX_PX: (i32, i32) = (4096, 2304);

/// No submenu kind: the menus of the v4 mockup are flat.
/// One window per kind. Declaration order is stacking order, bottom first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Find,
    /// Floating drawer: over the page, without resizing it.
    Drawer,
    Mesa,
    /// Revealed tab strip: hover only, so the page keeps the keyboard.
    TabStrip,
    TabCard,
    Popover,
    /// Address suggestions: a list under the bar. Clicks reach it, the keyboard stays in the bar.
    Suggest,
    Palette,
    Menu,
    Toast,
    /// Content starts with "Block" selected. Enter, Space, Tab, arrows and clicks are
    /// ignored until 500 ms after it is painted, and again after it moves or the app
    /// is activated; Esc blocks. A new request is a new `open`, not `update`.
    Permission,
    /// Agent indicator: always on top so "Parar IA" stays reachable.
    Agent,
}

impl Kind {
    pub const ALL: [Kind; 12] = [
        Kind::Find,
        Kind::Drawer,
        Kind::Mesa,
        Kind::TabStrip,
        Kind::TabCard,
        Kind::Popover,
        Kind::Suggest,
        Kind::Palette,
        Kind::Menu,
        Kind::Toast,
        Kind::Permission,
        Kind::Agent,
    ];

    /// The others never take focus (`WS_EX_NOACTIVATE`); they still receive clicks.
    pub fn takes_keyboard(self) -> bool {
        !matches!(self, Kind::TabStrip | Kind::TabCard | Kind::Toast | Kind::Agent | Kind::Palette | Kind::Suggest)
    }

    /// A permission request can arrive while the user types: it takes the keyboard
    /// only on a click or [`super::LayerHost::focus`].
    pub fn takes_focus_on_open(self) -> bool {
        self.takes_keyboard() && self != Kind::Permission
    }

    pub fn closes_on_esc(self) -> bool {
        self.takes_keyboard()
    }

    pub fn closes_on_outside(self) -> bool {
        matches!(self, Kind::Popover | Kind::Palette | Kind::Menu)
    }
}

/// Where a layer goes, in logical px of the main window's client area.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Place {
    At(f64, f64),
    /// Under the anchor, or above it when there is no room.
    Below(Rect),
    /// Centred, `y` from the top.
    TopCenter(f64),
    /// Centred, margin from the bottom.
    BottomCenter(f64),
    /// Margin from the top and right edges.
    TopRight(f64),
}

/// Fits `size` at `place` inside `area` (the visible part of the client area).
pub(super) fn place(area: Rect, place: Place, size: (f64, f64)) -> Rect {
    let (w, h) = (size.0.min(area.w).max(0.0), size.1.min(area.h).max(0.0));
    let centre = area.x + (area.w - w) / 2.0;
    let (x, y) = match place {
        Place::At(x, y) => (x, y),
        Place::Below(a) if a.bottom() + h > area.bottom() && a.y - h >= area.y => (a.x, a.y - h),
        Place::Below(a) => (a.x, a.bottom()),
        Place::TopCenter(y) => (centre, area.y + y),
        Place::BottomCenter(m) => (centre, area.bottom() - h - m),
        Place::TopRight(m) => (area.right() - w - m, area.y + m),
    };
    Rect::new(
        x.min(area.right() - w).max(area.x),
        y.min(area.bottom() - h).max(area.y),
        w,
        h,
    )
}

/// Screen rectangle `(x, y, w, h)` for a client-logical rectangle.
pub(super) fn physical(r: Rect, origin: (i32, i32), scale: f64) -> (i32, i32, i32, i32) {
    let px = |v: f64| (v * scale).round() as i32;
    (origin.0 + px(r.x), origin.1 + px(r.y), px(r.w).min(MAX_PX.0), px(r.h).min(MAX_PX.1))
}

/// Damage rounded outward to `(left, top, right, bottom)` px.
pub(super) fn dirty_px(r: Rect, scale: f64) -> (i32, i32, i32, i32) {
    (
        (r.x * scale).floor() as i32,
        (r.y * scale).floor() as i32,
        (r.right() * scale).ceil() as i32,
        (r.bottom() * scale).ceil() as i32,
    )
}

pub(super) fn dismiss_on_deactivate(kind: Kind, activated: Option<Kind>) -> bool {
    kind.closes_on_outside() && !activated.is_some_and(|other| other >= kind)
}

pub(super) fn owner_shows(visible: bool, minimized: bool) -> bool {
    visible && !minimized
}
