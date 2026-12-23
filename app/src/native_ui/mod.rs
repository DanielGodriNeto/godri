//! Native Rust UI foundation (`--native-ui` / `GODRI_NATIVE_UI=1` opt-in).
//! Keeps default WebView2 UI untouched until visual & feature parity is complete.

pub mod canvas;
mod drafts;
mod ask;
mod floating;
pub mod koi;
pub mod layer;
#[allow(dead_code)]
mod layout;
pub use layout::TabsPosition;
pub mod menus;
mod profiles;
pub mod settings;
pub mod sidebar;
pub mod startpage;
pub mod statusbar;
pub mod theme;
pub mod widgets;
mod state;
mod input;
mod keys;
mod view;
mod slices;
mod shell_v4;
#[allow(dead_code)]
mod palette;
#[allow(dead_code)]
mod findbar;
#[allow(dead_code)]
mod drawer;
#[allow(dead_code)]
mod notes;
#[allow(dead_code)]
mod feeds;
#[allow(dead_code)]
mod firstrun;
#[allow(dead_code)]
mod reader;
#[allow(dead_code)]
mod errorpage;
#[allow(dead_code)]
mod permission;
#[allow(dead_code)]
mod sitepanel;
#[allow(dead_code)]
mod private;
#[allow(dead_code)]
mod notice;
#[allow(dead_code)]
mod agent_mesa;
#[allow(dead_code)]
mod agent_bar;

pub use godri_chrome::{icons, tabbar, toolbar};
pub use godri_chrome::{ChromeSnapshot, ChromeTab, HitTarget, PanelKind};
pub use state::{local_clock_strings, snapshot_from_tabs, ChromeState, NativeAction};

use std::cell::RefCell;
use std::ffi::c_void;
use std::ops::{Deref, DerefMut};

use winit::event::{ElementState, MouseButton};
use winit::keyboard::{Key, KeyCode, ModifiersState, NamedKey, PhysicalKey};
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::Window;

use crate::engine::Bounds;
use crate::shortcut_keys::KeyPress;
use crate::state::TabView;
use canvas::{begin_frame, Damage, Fonts, GdiBackbuffer, GdiCache, Rect};
use theme::Theme;
use widgets::ScrollState;

pub struct NativeChrome {
    hwnd: windows::Win32::Foundation::HWND,
    px_size: (u32, u32),
    scale: f64,
    cursor_xy: (f64, f64),
    pub modifiers: ModifiersState,
    pub theme: Theme,
    pub state: ChromeState,
    fonts: Fonts,
    backbuffer: Option<GdiBackbuffer>,
    cache: RefCell<GdiCache>,
    damage: Damage,
    /// K14 layers, attached only in V4.
    floating: Option<floating::Floating>,
}

impl Drop for NativeChrome {
    fn drop(&mut self) {
        self.backbuffer = None;
        self.cache.borrow_mut().clear();
        self.fonts.destroy();
    }
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod v4_capture_tests;
