//! Native browser chrome (tab strip, toolbar and address bar), decoupled from
//! the Win32 host so it compiles alone and can render headless.

pub mod contract;
pub mod headless;
pub mod icons;
pub mod state;
pub mod surface;
pub mod tabbar;
pub mod theme;
pub mod toolbar;

pub use icons::Icon;
pub use state::{
    ChromeSnapshot, ChromeState, ChromeTab, HitTarget, PanelKind, ScrollState, TextInput,
};
pub use surface::{Align, Color, Font, Rect, Surface};
pub use theme::Theme;
