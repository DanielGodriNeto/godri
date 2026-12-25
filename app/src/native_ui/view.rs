//! Window side of the native chrome: damage, pointer, clock and painting.

use super::*;
use std::time::Instant;

impl NativeChrome {
    pub fn new(window: &Window, settings: &crate::settings::Settings) -> Result<Self, String> {
        let RawWindowHandle::Win32(handle) = window.window_handle().map_err(|e| e.to_string())?.as_raw() else {
            return Err("non-Win32 window".into());
        };
        let hwnd = windows::Win32::Foundation::HWND(handle.hwnd.get() as *mut c_void);
        let size = window.inner_size();
        let scale = window.scale_factor();
        let mut damage = Damage::default();
        damage.mark_full();
        Ok(Self {
            hwnd,
            px_size: (size.width, size.height),
            scale,
            cursor_xy: (0.0, 0.0),
            modifiers: ModifiersState::empty(),
            theme: theme::from_settings(settings),
            state: ChromeState {
                scale,
                shell: shell_v4::from_env(std::env::var("GODRI_UI_V4").ok().as_deref()),
                ..ChromeState::default()
            },
            fonts: Fonts::create(scale),
            backbuffer: None,
            cache: RefCell::new(GdiCache::default()),
            damage,
            floating: None,
        })
    }

    pub fn logical_size(&self) -> (f64, f64) {
        (self.px_size.0 as f64 / self.scale, self.px_size.1 as f64 / self.scale)
    }

    pub fn scale_factor(&self) -> f64 {
        self.scale
    }

    /// Moves the Win32 keyboard focus from the page child to this window.
    pub fn focus_keyboard(&self) {
        // SAFETY: our own window, on its thread.
        let _ = unsafe { windows::Win32::UI::Input::KeyboardAndMouse::SetFocus(Some(self.hwnd)) };
    }

    pub fn content_bounds(&self) -> Bounds {
        let (w, h) = self.logical_size();
        self.state.content_bounds(w, h, &self.theme)
    }

    pub fn invalidate_full(&mut self) {
        self.state.parts.mark_stale();
        self.damage.mark_full();
    }

    /// Shows the number of matches the page reported in the find bar.
    pub fn set_find_count(&mut self, total: u32) {
        super::findbar::set_count(&mut self.state, total);
        self.invalidate_full();
    }

    /// Shows a notice in the find bar when the search could not start.
    pub fn set_find_notice(&mut self, notice: super::findbar::Notice) {
        super::findbar::set_notice(&mut self.state, notice);
        self.invalidate_full();
    }

    /// Deadline of the pending debounced find search, if any.
    pub fn next_search_due(&self) -> Option<Instant> {
        super::findbar::next_due(&self.state.parts.findbar.own)
    }

    /// Fires the pending debounced find search if its deadline has passed.
    pub fn take_search_due(&mut self, now: Instant) -> Option<NativeAction> {
        super::findbar::take_due(&mut self.state.parts.findbar.own, now)
    }

    /// Drops the find bar's pending search and count when the tab or its address changed.
    /// Syncs the find bar with the active tab and address. Returns the tab that was left while
    /// the bar was open, when a tab change closed it.
    pub fn sync_find_scope(&mut self, tab: Option<u32>, url: &str) -> Option<u32> {
        let change = super::findbar::scope_changed(&mut self.state.parts.findbar.own, tab, url);
        if change.changed {
            self.invalidate_full();
        }
        change.left
    }

    /// Closes the command palette when the page takes the focus. True if it was open.
    pub fn dismiss_palette(&mut self, now: Instant) -> bool {
        let closed = super::palette::dismiss(&mut self.state, now);
        if closed {
            self.invalidate_full();
        }
        closed
    }

    pub fn invalidate_rect(&mut self, r: Rect) {
        self.damage.add(r);
    }

    /// The v4 memory number on screen. `None` in the Classic shell or when it is not drawn.
    pub fn memory_area(&self) -> Option<Rect> {
        if self.state.shell != layout::Shell::V4 {
            return None;
        }
        let (w, h) = self.logical_size();
        statusbar::memory_rect(self.state.regions(w, h, &self.theme).statusbar, &self.state)
    }

    /// The number the status bar shows: v4 counts Godri and its child processes once a sample
    /// exists (`tree_mb` is 0 before that); Classic keeps the app process.
    pub fn memory_label_mb(&self, tree_mb: u64, app_mb: u64) -> u64 {
        if self.state.shell == layout::Shell::V4 && tree_mb > 0 { tree_mb } else { app_mb }
    }

    /// Takes a new tree sample, damaging only its number. False when nothing needs repainting.
    pub fn set_memory_mb(&mut self, mb: u64) -> bool {
        let Some(area) = self.memory_area() else { return false };
        if self.state.snap.memory_mb == mb {
            return false;
        }
        self.state.snap.memory_mb = mb;
        self.damage.add(area);
        true
    }

    pub fn has_damage(&self) -> bool {
        self.damage.has_damage()
    }

    pub fn refresh_panel_scroll(&mut self) {
        let (w, h) = self.logical_size();
        self.state.update_scroll_bounds(w, h, &self.theme);
    }

    /// True when `px_w` x `px_h` brings a minimized (empty) window back.
    pub fn restores(&self, px_w: u32, px_h: u32) -> bool {
        (self.px_size.0 == 0 || self.px_size.1 == 0) && px_w > 0 && px_h > 0
    }

    /// Applies a new physical size/scale. False when neither changed (repeated Resized events),
    /// so callers do not invalidate and redraw the whole window for nothing.
    pub fn resize(&mut self, px_w: u32, px_h: u32, scale: f64) -> bool {
        let scale_changed = (self.scale - scale).abs() > 0.01;
        let changed = self.px_size != (px_w, px_h) || scale_changed;
        if !changed {
            return false;
        }
        self.px_size = (px_w, px_h);
        if scale_changed {
            self.scale = scale;
            self.state.scale = scale;
            self.fonts.destroy();
            self.fonts = Fonts::create(scale);
            self.cache.borrow_mut().clear();
        }
        self.state.parts.mark_stale();
        self.damage.mark_full();
        true
    }

    pub(super) fn dirty_for_target(&self, target: &HitTarget) -> Rect {
        let (w, h) = self.logical_size();
        let tb_h = self.theme.tabbar_h();
        let nav_h = self.theme.toolbar_h();
        let own_path = matches!(target, HitTarget::None | HitTarget::Part(..) | HitTarget::MenuItem(_));
        if self.state.shell == layout::Shell::V4 && !own_path {
            let at = self.state.regions(w, h, &self.theme);
            return shell_v4::hover_rect(&self.state, &at, &self.theme, target).unwrap_or(Rect::new(0.0, 0.0, w, h));
        }
        match target {
            HitTarget::WinMin | HitTarget::WinMax | HitTarget::WinClose | HitTarget::LogoMenu
            | HitTarget::WorkspaceBtn | HitTarget::Tab(_) | HitTarget::TabClose(_) | HitTarget::NewTab
            | HitTarget::TabListBtn | HitTarget::DragStrip | HitTarget::GroupNote(_) => {
                Rect::new(0.0, 0.0, w, tb_h)
            }
            HitTarget::Back | HitTarget::Forward | HitTarget::Reload | HitTarget::Omnibox
            | HitTarget::SuggestItem(_) | HitTarget::BlockerShield | HitTarget::SwapEngine
            | HitTarget::SiteActions => toolbar::dirty_rect(Rect::new(0.0, tb_h, w, nav_h), &self.state, &self.theme),
            HitTarget::ZoomMinus | HitTarget::ZoomReset | HitTarget::ZoomPlus | HitTarget::TileToggle => {
                Rect::new(0.0, (h - self.theme.statusbar_h()).max(0.0), w, self.theme.statusbar_h())
            }
            HitTarget::RailToggle(_) | HitTarget::PanelClose | HitTarget::PanelItem(_) => {
                self.state.sidebar_rect(w, h, &self.theme)
            }
            HitTarget::StartSearch | HitTarget::SpeedDial(_) => {
                let cb = self.state.content_bounds(w, h, &self.theme);
                Rect::new(cb.x, cb.y, cb.width, cb.height)
            }
            HitTarget::MenuItem(_) => {
                if let Some(menu) = &self.state.open_menu {
                    Rect::new(menu.rect.x - 8.0, menu.rect.y - 8.0, menu.rect.w + 16.0, menu.rect.h + 16.0)
                } else {
                    Rect::new(0.0, 0.0, w, h)
                }
            }
            HitTarget::Part(..) => self.state.parts.rect_of(target).unwrap_or(Rect::new(0.0, 0.0, w, h)),
            HitTarget::None => Rect::default(),
        }
    }

    /// A left press in the Servo child window. Its point is child-local physical px. The child sits on the page
    /// rectangle, so the main-window point is that point plus the page origin. True when no menu or suggestion covers it.
    pub fn servo_press_on_page(&mut self, local_px: (f64, f64)) -> bool {
        let (w, h) = self.logical_size();
        let page = self.state.content_bounds(w, h, &self.theme);
        let x = local_px.0 / self.scale + page.x;
        let y = local_px.1 / self.scale + page.y;
        self.state.pointer_on_page(w, h, &self.theme, x, y)
    }

    pub fn set_cursor(&mut self, px_x: f64, px_y: f64) -> bool {
        let (x, y) = (px_x / self.scale, px_y / self.scale);
        self.cursor_xy = (x, y);
        let (w, h) = self.logical_size();
        let old = self.state.hovered.clone();
        let changed = self.state.on_cursor_move(w, h, &self.theme, x, y);
        if changed {
            let new = self.state.hovered.clone();
            self.damage_hover(&old);
            self.damage_hover(&new);
        }
        changed
    }

    /// The pointer left the window: nothing stays hovered. V4 only.
    pub fn cursor_left(&mut self) -> bool {
        if self.state.shell != layout::Shell::V4 || self.state.hovered == HitTarget::None {
            return false;
        }
        let old = std::mem::replace(&mut self.state.hovered, HitTarget::None);
        self.damage_hover(&old);
        true
    }

    fn damage_hover(&mut self, target: &HitTarget) {
        let r = self.dirty_for_target(target);
        self.damage.add(r);
        // Zoom reset has two homes in V4: the status bar and the address bar.
        if self.state.shell == layout::Shell::V4 && *target == HitTarget::ZoomReset {
            let (w, h) = self.logical_size();
            let at = self.state.regions(w, h, &self.theme);
            if let Some(chip) = shell_v4::zoom_chip(&self.state, &at, &self.theme) {
                self.damage.add(chip);
            }
        }
    }

    pub fn mouse_button(&mut self, button: MouseButton, state: ElementState) -> NativeAction {
        if state == ElementState::Pressed && self.layer_press(button) {
            self.damage.mark_full();
            return NativeAction::Redraw;
        }
        let (w, h) = self.logical_size();
        let hit = self.state.hit_test(w, h, &self.theme, self.cursor_xy.0, self.cursor_xy.1);
        let in_page = self.state.pointer_on_page(w, h, &self.theme, self.cursor_xy.0, self.cursor_xy.1);
        self.state.pointer_pressed(in_page, button, state == ElementState::Pressed);
        let omni_click = button == MouseButton::Left
            && state == ElementState::Pressed
            && self.state.omnibox.focused
            && self.state.hit_test(w, h, &self.theme, self.cursor_xy.0, self.cursor_xy.1) == HitTarget::Omnibox;
        let act = if omni_click {
            let dc = unsafe { windows::Win32::Graphics::Gdi::GetDC(Some(self.hwnd)) };
            if !dc.is_invalid() {
                let act = {
                    let c = canvas::Canvas { dc, fonts: &self.fonts, scale: self.scale, cache: &self.cache };
                    let measure = |s: &str| c.text_width(c.fonts.ui, s);
                    self.state.on_mouse_button_with(
                        w, h, &self.theme, self.cursor_xy.0, self.cursor_xy.1, button, state, &measure,
                    )
                };
                unsafe { let _ = windows::Win32::Graphics::Gdi::ReleaseDC(Some(self.hwnd), dc); }
                act
            } else {
                self.state.on_mouse_button(w, h, &self.theme, self.cursor_xy.0, self.cursor_xy.1, button, state)
            }
        } else {
            self.state.on_mouse_button(w, h, &self.theme, self.cursor_xy.0, self.cursor_xy.1, button, state)
        };
        self.refresh_omnibox_scroll();
        if state == ElementState::Pressed {
            self.damage.mark_full();
            self.refresh_panel_scroll();
        }
        act
    }

    /// Native mouse wheel: only scrolls when the pointer is over an open side panel.
    pub fn on_wheel(&mut self, line_delta: f64, pixel_delta: f64) -> bool {
        if self.state.active_panel.is_none() {
            return false;
        }
        let (w, h) = self.logical_size();
        let side = self.state.sidebar_rect(w, h, &self.theme);
        let panel_x = side.x + self.theme.rail_w();
        let (cx, cy) = self.cursor_xy;
        if cx < panel_x || cx >= side.x + side.w || cy < side.y || cy >= side.bottom() {
            return false;
        }
        self.state.update_scroll_bounds(w, h, &self.theme);
        let dy = if line_delta.abs() > 0.001 {
            line_delta * sidebar::ROW_H
        } else {
            pixel_delta / self.scale
        };
        let before = self.state.panel_scroll.offset;
        self.state.panel_scroll.scroll_by(-dy);
        if (self.state.panel_scroll.offset - before).abs() > 0.001 {
            self.invalidate_rect(Rect::new(panel_x, side.y, (side.w - panel_x).max(0.0), side.h));
            true
        } else {
            false
        }
    }

    /// Updates the model's horizontal scroll offset using real font metrics so
    /// the caret stays visible without pinning to the right edge while moving.
    pub fn refresh_omnibox_scroll(&mut self) {
        if !self.state.omnibox.focused {
            return;
        }
        let (w, h) = self.logical_size();
        let rect = self.state.omnibox_text_rect(w, h, &self.theme);
        let dc = unsafe { windows::Win32::Graphics::Gdi::GetDC(Some(self.hwnd)) };
        if dc.is_invalid() {
            return;
        }
        {
            let c = canvas::Canvas { dc, fonts: &self.fonts, scale: self.scale, cache: &self.cache };
            let measure = |s: &str| c.text_width(c.fonts.ui, s);
            self.state.omnibox.ensure_cursor_visible(&measure, rect.w);
        }
        unsafe { let _ = windows::Win32::Graphics::Gdi::ReleaseDC(Some(self.hwnd), dc); }
    }

    pub fn invalidate_omnibox(&mut self) {
        let (w, h) = self.logical_size();
        if self.state.shell == layout::Shell::V4 {
            self.damage.add(shell_v4::omnibox_dirty(&self.state, w, h, &self.theme));
            return;
        }
        let tb_h = self.theme.tabbar_h();
        let nav_r = Rect::new(0.0, tb_h, w, self.theme.toolbar_h());
        self.damage.add(toolbar::dirty_rect(nav_r, &self.state, &self.theme));
    }

    pub fn invalidate_suggestions(&mut self) {
        let (w, h) = self.logical_size();
        if self.state.shell == layout::Shell::V4 {
            self.damage.add(shell_v4::omnibox_dirty(&self.state, w, h, &self.theme));
            return;
        }
        let nav_r = Rect::new(0.0, self.theme.tabbar_h(), w, self.theme.toolbar_h());
        if let Some(dd) = toolbar::suggest_rect(nav_r, &self.state, &self.theme) {
            self.damage.add(dd);
        }
    }

    /// Repaints only the start-page clock card when its text changed. False when nothing
    /// needed repainting (clock not visible, unchanged, or no backbuffer yet).
    pub fn refresh_clock(&mut self, hm: &str, date: &str) -> bool {
        if self.state.snap.clock_hm == hm && self.state.snap.clock_date == date {
            return false;
        }
        self.state.snap.clock_hm.clear();
        self.state.snap.clock_hm.push_str(hm);
        self.state.snap.clock_date.clear();
        self.state.snap.clock_date.push_str(date);
        if !self.state.snap.active_url.starts_with("godri://") {
            return false;
        }
        if self.state.open_menu.is_some() {
            // A menu may overlap the card; let the next full paint redraw both.
            return false;
        }
        let (lw, lh) = self.logical_size();
        let cb = self.state.content_bounds(lw, lh, &self.theme);
        let cr = Rect::new(cb.x, cb.y, cb.width, cb.height);
        let Some(region) = startpage::clock_refresh_region(cr, &self.state) else { return false };
        let px = (self.px_size.0.max(1) as i32, self.px_size.1.max(1) as i32);
        let (fonts, theme, state, backbuffer, cache) = (&self.fonts, &self.theme, &self.state, &mut self.backbuffer, &self.cache);
        canvas::redraw_region(self.hwnd, px, self.scale, fonts, backbuffer, cache, region, |c| {
            startpage::refresh_clock_text(c, cr, state, theme);
        })
    }

    /// True while the koi lake is on screen and animating.
    pub fn koi_active(&self) -> bool {
        self.state.snap.active_url.starts_with("godri://")
    }

    /// Advances the koi lake and marks the content area damaged. False if nothing to repaint.
    pub fn tick_koi(&mut self, dt: f64) -> bool {
        if !self.koi_active() {
            return false;
        }
        let (lw, lh) = self.logical_size();
        let cb = self.state.content_bounds(lw, lh, &self.theme);
        let cr = Rect::new(cb.x, cb.y, cb.width, cb.height);
        let (cols, rows) = startpage::koi_grid(cr);
        if cols == 0 || rows == 0 {
            return false;
        }
        self.state.koi.resize(cols, rows);
        self.state.koi.step(dt);
        self.damage.add(cr);
        true
    }

    pub fn paint(&mut self) {
        let px_w = self.px_size.0.max(1) as i32;
        let px_h = self.px_size.1.max(1) as i32;
        let (lw, lh) = self.logical_size();
        self.state.update_scroll_bounds(lw, lh, &self.theme);
        slices::relayout(&mut self.state, lw, lh, &self.theme);
        let mut dmg = std::mem::take(&mut self.damage);
        if !dmg.has_damage() {
            if canvas::present_cached(self.hwnd, px_w, px_h, &self.backbuffer) {
                crate::metrics::frame();
                return;
            }
            dmg.mark_full();
        }
        let theme = &self.theme;
        let state = &self.state;
        let layered = state.shell == layout::Shell::V4 && self.floating.is_some();
        // Animation frames only damage the page area: skip repainting the chrome around it.
        let cb0 = state.content_bounds(lw, lh, theme);
        let content_only = !dmg.full
            && !dmg.rects.is_empty()
            && state.open_menu.is_none()
            && dmg.rects.iter().all(|r| r.x >= cb0.x && r.y >= cb0.y && r.right() <= cb0.x + cb0.width && r.bottom() <= cb0.y + cb0.height);
        begin_frame(
            self.hwnd,
            px_w,
            px_h,
            self.scale,
            &self.fonts,
            &mut self.backbuffer,
            &self.cache,
            &dmg,
            |c| {
                let regions = state.regions(lw, lh, theme);
                let (tb_r, nav_r, sb_r, cr) = (regions.titlebar, regions.toolbar, regions.statusbar, regions.content);
                let v4 = state.shell == layout::Shell::V4;
                let cr = if v4 { shell_v4::page(&regions) } else { cr };
                if !content_only && !v4 {
                    c.fill_rect(Rect::new(0.0, 0.0, lw, lh), theme.bg0);
                    tabbar::draw(c, tb_r, state, theme);
                    toolbar::draw(c, nav_r, state, theme);
                    let side_r = regions.sidebar();
                    sidebar::draw(c, side_r, state, theme);
                }
                if !content_only && v4 {
                    c.fill_rect(Rect::new(0.0, 0.0, lw, lh), theme.bg0);
                }
                if state.snap.active_url.starts_with("godri://") {
                    startpage::draw(c, cr, state, theme);
                } else {
                    c.fill_rect(cr, theme.bg1);
                }
                if !content_only && !v4 {
                    statusbar::draw(c, sb_r, state, theme);
                }
                if !content_only && v4 {
                    shell_v4::draw(c, state, &regions, theme);
                }
                slices::draw(c, state, theme);
                if v4 {
                    shell_v4::draw_suggestions(c, state, &regions, theme);
                } else {
                    toolbar::draw_suggestions(c, nav_r, state, theme);
                }
                // With layers (V4) the menu is painted on its own window.
                if let Some(menu) = state.open_menu.as_ref().filter(|_| !layered) {
                    let hot = |i| state.hovered == HitTarget::MenuItem(i) || state.menu_selected == Some(i);
                    menus::draw(c, menu, hot, theme);
                }
            },
        );
        crate::metrics::frame();
    }
}
