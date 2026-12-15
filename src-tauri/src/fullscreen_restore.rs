//! Preserve and restore the Windows desktop window's exact position, size, and
//! maximized state across WebView2 HTML5 fullscreen transitions (e.g. inline
//! `<video>` embeds in `AttMedia.tsx`).
//!
//! Why this is needed (`tao 0.37.1`, `tauri-runtime-wry 2.12.1`):
//! 1. `tauri-runtime-wry` handles `ICoreWebView2::ContainsFullScreenElementChanged`
//!    by posting `WindowMessage::SetFullscreen(bool)` to the Tao event loop.
//! 2. On Windows, `tao::Window::set_fullscreen` mutates `GWL_STYLE` and calls
//!    `ShowWindow(SW_SHOW)` before capturing `WINDOWPLACEMENT::default()` (with
//!    uninitialized `length = 0`) and restores via `SetWindowPlacement`.
//! 3. `SetWindowPlacement` restores `rcNormalPosition` rather than the window's
//!    live screen rect — so an Aero-snapped window jumps back to its initial
//!    centered default position — and `WM_SIZE(SIZE_RESTORED)` during borderless
//!    fullscreen clears `tao`'s `WindowFlags::MAXIMIZED`, dropping maximized
//!    windows out of maximized state or back to `rcNormalPosition`.
//! 4. On close-to-tray hide while fullscreen, `tao`'s `SetWindowPlacement` can
//!    also re-show a hidden window via `SW_SHOWNORMAL` / `SW_SHOWMAXIMIZED`.
//!
//! Because we register our `ContainsFullScreenElementChanged` handler on the
//! same `ICoreWebView2` after `tauri-runtime-wry`, both handlers execute in
//! deterministic FIFO order on the UI thread:
//! - On enter (`true`): `tauri-runtime-wry` has only posted `SetFullscreen(true)`
//!   via `EventLoopProxy::send_event`, so the HWND still holds its untouched
//!   pre-fullscreen geometry (`GetWindowRect`, properly sized
//!   `GetWindowPlacement`, `IsZoomed`, monitor, and DPI).
//! - On exit (`false`): `tauri-runtime-wry` posts `WindowMessage::SetFullscreen(false)`
//!   asynchronously via `EventLoopProxy::send_event`, whereas calling
//!   `app.run_on_main_thread` directly from the main thread executes
//!   synchronously inline (`send_user_message`). We therefore enqueue
//!   `app.run_on_main_thread` from a worker task (`tauri::async_runtime::spawn`)
//!   with a bounded `!window.is_fullscreen()` check so our restore always runs
//!   strictly after `tao::set_fullscreen(None)` finishes restoring window styles,
//!   with a DPI-crossing readback reapply guard.

/// Physical screen-space or workspace-space rectangle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Rect {
    pub const fn new(left: i32, top: i32, right: i32, bottom: i32) -> Self {
        Self { left, top, right, bottom }
    }

    pub const fn from_xywh(x: i32, y: i32, w: i32, h: i32) -> Self {
        Self { left: x, top: y, right: x + w, bottom: y + h }
    }

    pub const fn width(self) -> i32 {
        let w = self.right - self.left;
        if w > 0 { w } else { 0 }
    }

    pub const fn height(self) -> i32 {
        let h = self.bottom - self.top;
        if h > 0 { h } else { 0 }
    }

    pub const fn is_empty(self) -> bool {
        self.right <= self.left || self.bottom <= self.top
    }

    pub const fn offset(self, dx: i32, dy: i32) -> Self {
        Self {
            left: self.left + dx,
            top: self.top + dy,
            right: self.right + dx,
            bottom: self.bottom + dy,
        }
    }

    pub fn intersection_area(self, other: Self) -> i64 {
        let x = (self.right.min(other.right) - self.left.max(other.left)).max(0) as i64;
        let y = (self.bottom.min(other.bottom) - self.top.max(other.top)).max(0) as i64;
        x * y
    }

    pub fn center(self) -> (i64, i64) {
        (
            (self.left as i64 + self.right as i64) / 2,
            (self.top as i64 + self.bottom as i64) / 2,
        )
    }

    pub fn contains_point(self, x: i64, y: i64) -> bool {
        x >= self.left as i64 && x < self.right as i64 && y >= self.top as i64 && y < self.bottom as i64
    }
}

/// Monitor geometry and DPI at capture or restore time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MonitorRect {
    /// Full monitor rectangle (`MONITORINFO::rcMonitor`), physical pixels.
    pub bounds: Rect,
    /// Work area excluding taskbar (`MONITORINFO::rcWork`), physical pixels.
    pub work: Rect,
    /// Effective monitor DPI (96 = 100%, 144 = 150%, 192 = 200%).
    pub dpi: u32,
    /// True for the primary display (`MONITORINFOF_PRIMARY`).
    pub primary: bool,
}

/// Pre-fullscreen window geometry captured before entering fullscreen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowSnapshot {
    /// Exact physical outer window rect (`GetWindowRect`). For Aero-snapped
    /// windows this holds the snapped rect rather than the stale `rcNormalPosition`.
    pub outer: Rect,
    /// Saved `WINDOWPLACEMENT::rcNormalPosition` (Win32 workspace coordinates),
    /// preserved for unmaximizing after leaving fullscreen from a maximized window.
    pub normal_workspace: Option<Rect>,
    /// True when the window was maximized (`IsZoomed(hwnd) != 0`).
    pub maximized: bool,
    /// Monitor hosting the window at capture time.
    pub monitor: Option<MonitorRect>,
    /// Window DPI (`GetDpiForWindow(hwnd)`) at capture time.
    pub dpi: u32,
}

/// What the platform layer should apply after `tao::set_fullscreen(None)` finishes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RestorePlan {
    /// Restore an unmaximized (including Aero-snapped) window to exact physical `rect`.
    Normal {
        rect: Rect,
        target_dpi: u32,
    },
    /// Restore a maximized window onto `monitor_bounds` / `monitor_work`, preserving
    /// a valid `normal_workspace` (`WINDOWPLACEMENT::rcNormalPosition`) on that monitor.
    Maximized {
        normal_workspace: Rect,
        monitor_bounds: Rect,
        monitor_work: Rect,
        target_dpi: u32,
    },
}

/// Decision emitted when exiting fullscreen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExitDirective {
    pub generation: u64,
    pub saved: WindowSnapshot,
    pub stay_hidden: bool,
}

/// Pure fullscreen window-state tracker (unit-tested across all platforms).
#[derive(Default, Debug)]
pub struct FullscreenRestoreState {
    last_normal: Option<WindowSnapshot>,
    saved: Option<WindowSnapshot>,
    in_fullscreen: bool,
    restoring: bool,
    hidden_by_app: bool,
    deferred_until_show: Option<WindowSnapshot>,
    generation: u64,
}

/// Win32 positions minimized windows near `(-32000, -32000)`.
pub fn is_valid_window_rect(rect: Rect) -> bool {
    !rect.is_empty() && rect.left > -30_000 && rect.top > -30_000
}

/// Offset from Win32 workspace coordinates (`WINDOWPLACEMENT::rcNormalPosition`)
/// to screen coordinates (`GetWindowRect`): equal to the primary monitor's
/// `(work.left - bounds.left, work.top - bounds.top)` (non-zero for top/left taskbars).
pub fn primary_work_offset(monitors: &[MonitorRect]) -> (i32, i32) {
    monitors
        .iter()
        .find(|m| m.primary)
        .or_else(|| monitors.first())
        .map(|m| (m.work.left - m.bounds.left, m.work.top - m.bounds.top))
        .unwrap_or((0, 0))
}

pub fn workspace_to_screen(rect: Rect, primary_offset: (i32, i32)) -> Rect {
    rect.offset(primary_offset.0, primary_offset.1)
}

pub fn screen_to_workspace(rect: Rect, primary_offset: (i32, i32)) -> Rect {
    rect.offset(-primary_offset.0, -primary_offset.1)
}

/// Minimum visible titlebar grab band required to consider a saved rect on-screen.
const TITLEBAR_BAND_PX: i32 = 32;
const MIN_VISIBLE_GRAB_W: i32 = 64;
const MIN_VISIBLE_GRAB_H: i32 = 16;

fn titlebar_on_monitor(rect: Rect, monitor: MonitorRect) -> bool {
    let band = Rect::new(
        rect.left,
        rect.top,
        rect.right,
        rect.bottom.min(rect.top.saturating_add(TITLEBAR_BAND_PX)),
    );
    let overlap_w = (band.right.min(monitor.work.right) - band.left.max(monitor.work.left)).max(0);
    let overlap_h = (band.bottom.min(monitor.work.bottom) - band.top.max(monitor.work.top)).max(0);
    overlap_w >= MIN_VISIBLE_GRAB_W.min(rect.width()) && overlap_h >= MIN_VISIBLE_GRAB_H.min(rect.height())
}

fn find_matching_monitor(saved: WindowSnapshot, monitors: &[MonitorRect]) -> Option<MonitorRect> {
    if monitors.is_empty() {
        return None;
    }
    if let Some(prev) = saved.monitor {
        if let Some(exact) = monitors.iter().find(|m| m.bounds == prev.bounds) {
            return Some(*exact);
        }
    }
    let best_overlap = monitors
        .iter()
        .copied()
        .max_by_key(|m| saved.outer.intersection_area(m.bounds));
    if let Some(m) = best_overlap.filter(|m| saved.outer.intersection_area(m.bounds) > 0) {
        return Some(m);
    }
    let (cx, cy) = saved.outer.center();
    monitors
        .iter()
        .copied()
        .min_by_key(|m| {
            let (mx, my) = m.work.center();
            let dx = cx - mx;
            let dy = cy - my;
            dx.saturating_mul(dx).saturating_add(dy.saturating_mul(dy))
        })
}

fn scale_dimension(px: i32, from_dpi: u32, to_dpi: u32) -> i32 {
    if from_dpi == 0 || to_dpi == 0 || from_dpi == to_dpi {
        return px;
    }
    (((px as i64) * (to_dpi as i64) + (from_dpi as i64) / 2) / (from_dpi as i64)) as i32
}

fn clamp_rect_to_work(rect: Rect, work: Rect, from_dpi: u32, to_dpi: u32) -> Rect {
    let w = scale_dimension(rect.width(), from_dpi, to_dpi)
        .min(work.width())
        .max(1);
    let h = scale_dimension(rect.height(), from_dpi, to_dpi)
        .min(work.height())
        .max(1);
    let max_x = (work.right - w).max(work.left);
    let max_y = (work.bottom - h).max(work.top);
    let left = rect.left.clamp(work.left, max_x);
    let top = rect.top.clamp(work.top, max_y);
    Rect::from_xywh(left, top, w, h)
}

fn center_in_work(width: i32, height: i32, work: Rect) -> Rect {
    let w = width.min(work.width()).max(1);
    let h = height.min(work.height()).max(1);
    let left = work.left + (work.width() - w) / 2;
    let top = work.top + (work.height() - h) / 2;
    Rect::from_xywh(left, top, w, h)
}

/// Compute the exact target geometry to restore after leaving fullscreen.
///
/// - For unmaximized windows (including Aero-snapped windows whose 7px shadow
///   margins extend slightly outside `rcWork`), if the saved `outer` titlebar
///   still overlaps any live monitor, `saved.outer` is preserved pixel-for-pixel.
/// - If the saved monitor disappeared while in fullscreen, the window is
///   DPI-scaled and clamped onto the nearest surviving monitor's work area.
/// - For maximized windows, the target monitor is preserved and `normal_workspace`
///   is kept if it sits on that monitor (or centered inside that monitor's work
///   area otherwise) so `SetWindowPlacement(SW_SHOWMAXIMIZED)` maximizes onto
///   the exact pre-fullscreen monitor.
pub fn plan_restore(saved: WindowSnapshot, monitors: &[MonitorRect]) -> RestorePlan {
    let offset = primary_work_offset(monitors);
    let fallback_dpi = if saved.dpi > 0 { saved.dpi } else { 96 };

    if saved.maximized {
        let target_mon = find_matching_monitor(saved, monitors).or(saved.monitor);
        let (monitor_bounds, monitor_work, target_dpi) = match target_mon {
            Some(m) => (m.bounds, m.work, if m.dpi > 0 { m.dpi } else { fallback_dpi }),
            None => (saved.outer, saved.outer, fallback_dpi),
        };
        let saved_normal_valid = saved.normal_workspace.filter(|r| is_valid_window_rect(*r));
        let normal_workspace = match saved_normal_valid {
            Some(ws) => {
                let scr = workspace_to_screen(ws, offset);
                let (cx, cy) = scr.center();
                if monitor_bounds.contains_point(cx, cy) && !scr.is_empty() {
                    ws
                } else {
                    let scaled_w = scale_dimension(scr.width(), fallback_dpi, target_dpi);
                    let scaled_h = scale_dimension(scr.height(), fallback_dpi, target_dpi);
                    screen_to_workspace(center_in_work(scaled_w, scaled_h, monitor_work), offset)
                }
            }
            None => {
                let default_w = (monitor_work.width() * 3 / 4).max(1);
                let default_h = (monitor_work.height() * 3 / 4).max(1);
                screen_to_workspace(center_in_work(default_w, default_h, monitor_work), offset)
            }
        };
        return RestorePlan::Maximized {
            normal_workspace,
            monitor_bounds,
            monitor_work,
            target_dpi,
        };
    }

    // Unmaximized (including Aero-snapped): never clamp or move if still reachable on a live monitor.
    if monitors.is_empty() {
        return RestorePlan::Normal { rect: saved.outer, target_dpi: fallback_dpi };
    }
    if let Some(hosting) = monitors
        .iter()
        .copied()
        .filter(|m| titlebar_on_monitor(saved.outer, *m))
        .max_by_key(|m| saved.outer.intersection_area(m.work))
    {
        return RestorePlan::Normal {
            rect: saved.outer,
            target_dpi: if hosting.dpi > 0 { hosting.dpi } else { fallback_dpi },
        };
    }

    // Saved monitor disappeared or work area shrank away from the window: clamp onto nearest monitor.
    let target_mon = find_matching_monitor(saved, monitors).unwrap_or(monitors[0]);
    let target_dpi = if target_mon.dpi > 0 { target_mon.dpi } else { fallback_dpi };
    let rect = clamp_rect_to_work(saved.outer, target_mon.work, fallback_dpi, target_dpi);
    RestorePlan::Normal { rect, target_dpi }
}

/// True when a post-`SetWindowPos` readback does not match the intended physical rect
/// (for instance, because moving across monitors fired `WM_DPICHANGED` and `tao`
/// rescaled/shifted the window inside `WM_DPICHANGED`).
pub fn needs_reapply_after_set_window_pos(actual: Rect, desired: Rect) -> bool {
    actual != desired
}

impl FullscreenRestoreState {
    pub fn is_in_fullscreen(&self) -> bool {
        self.in_fullscreen
    }

    pub fn is_hidden_by_app(&self) -> bool {
        self.hidden_by_app
    }

    pub fn is_restoring(&self) -> bool {
        self.restoring
    }

    pub fn set_restoring(&mut self, restoring: bool) {
        self.restoring = restoring;
    }

    /// Record a normal (non-fullscreen, non-minimized, visible) window geometry snapshot.
    /// Ignored during fullscreen or active restore so fullscreen bounds never overwrite saved state.
    pub fn note_observed(
        &mut self,
        snapshot: WindowSnapshot,
        is_fullscreen: bool,
        is_minimized: bool,
        is_visible: bool,
    ) {
        if self.in_fullscreen
            || self.restoring
            || is_fullscreen
            || is_minimized
            || !is_visible
            || !is_valid_window_rect(snapshot.outer)
        {
            return;
        }
        self.last_normal = Some(snapshot);
    }

    /// Capture pre-fullscreen geometry when entering embed fullscreen.
    /// Returns `false` if already in fullscreen (never clobbering the saved pre-fullscreen state).
    pub fn on_enter_fullscreen(
        &mut self,
        live_snapshot: Option<WindowSnapshot>,
        window_already_fullscreen: bool,
    ) -> bool {
        if self.in_fullscreen {
            return false;
        }
        let chosen = if !window_already_fullscreen && !self.restoring {
            live_snapshot
                .filter(|s| is_valid_window_rect(s.outer))
                .or(self.last_normal)
        } else {
            self.last_normal
        };
        if let Some(snap) = chosen {
            self.last_normal = Some(snap);
        }
        self.in_fullscreen = true;
        self.restoring = false;
        self.generation = self.generation.wrapping_add(1);
        self.saved = chosen;
        self.deferred_until_show = None;
        true
    }

    /// Transition out of fullscreen and produce the restore directive for the FIFO main-thread task.
    pub fn on_exit_fullscreen(&mut self, visible_now: bool) -> Option<ExitDirective> {
        if !self.in_fullscreen {
            return None;
        }
        self.in_fullscreen = false;
        let saved = self.saved.take()?;
        let stay_hidden = self.hidden_by_app || !visible_now;
        if stay_hidden {
            self.deferred_until_show = Some(saved);
        }
        // Block transient `tao` `SetWindowPlacement` Moved/Resized events until our queued restore runs.
        self.restoring = true;
        Some(ExitDirective {
            generation: self.generation,
            saved,
            stay_hidden,
        })
    }

    /// True if a queued restore task from `generation` is still current and should apply.
    pub fn should_apply_queued_restore(&self, generation: u64) -> bool {
        !self.in_fullscreen && self.generation == generation
    }

    /// Called when the app hides the main window to the tray (`desktop::hide` / `CloseRequested`).
    /// If currently in fullscreen, ends tracking and returns an `ExitDirective` with `stay_hidden = true`.
    pub fn on_before_hide(&mut self) -> Option<ExitDirective> {
        self.hidden_by_app = true;
        self.on_exit_fullscreen(false)
    }

    /// Called before `desktop::show` unhides the main window.
    /// Advances `generation` so any stale queued `stay_hidden` restore task is cancelled.
    pub fn on_before_show(&mut self) {
        self.hidden_by_app = false;
        self.restoring = false;
        self.generation = self.generation.wrapping_add(1);
    }

    /// Take any deferred restore captured when fullscreen exited while hidden in the tray.
    pub fn take_deferred_restore_on_show(&mut self) -> Option<WindowSnapshot> {
        if self.in_fullscreen {
            return None;
        }
        self.deferred_until_show.take()
    }

    /// Record the restored snapshot as `last_normal` once restore finishes on a visible window.
    pub fn note_restored(&mut self, snapshot: WindowSnapshot) {
        if !self.in_fullscreen && is_valid_window_rect(snapshot.outer) {
            self.last_normal = Some(snapshot);
        }
    }
}

#[cfg(windows)]
mod win {
    use super::*;
    use std::{error::Error, mem, ptr, sync::Mutex};
    use tauri::{AppHandle, Manager, WebviewWindow, Window};
    use webview2_com::ContainsFullScreenElementChangedEventHandler;
    use windows_sys::{
        core::BOOL,
        Win32::{
            Foundation::{HWND, LPARAM, POINT, RECT},
        Graphics::Gdi::{
            EnumDisplayMonitors, GetMonitorInfoW, InvalidateRgn, MonitorFromWindow, HDC, HMONITOR,
            MONITORINFO, MONITOR_DEFAULTTONEAREST,
        },
        UI::{
            HiDpi::{GetDpiForMonitor, GetDpiForWindow, MDT_EFFECTIVE_DPI},
            WindowsAndMessaging::{
                GetWindowLongW, GetWindowPlacement, GetWindowRect, IsIconic, IsZoomed,
                SetWindowPlacement, SetWindowPos, ShowWindow, GWL_STYLE, SWP_FRAMECHANGED,
                SWP_NOACTIVATE, SWP_NOZORDER, SW_HIDE, SW_MAXIMIZE, SW_RESTORE, SW_SHOWNORMAL,
                WINDOWPLACEMENT, WS_VISIBLE,
            },
        },
    }};

    const MONITORINFOF_PRIMARY: u32 = 1;

    pub struct FullscreenRestore(Mutex<FullscreenRestoreState>);

    impl Default for FullscreenRestore {
        fn default() -> Self {
            Self(Mutex::new(FullscreenRestoreState::default()))
        }
    }

    struct RestoreGuard<'a>(&'a Mutex<FullscreenRestoreState>);

    impl Drop for RestoreGuard<'_> {
        fn drop(&mut self) {
            if let Ok(mut guard) = self.0.lock() {
                guard.set_restoring(false);
            }
        }
    }

    /// Check the window's own `WS_VISIBLE` style rather than `IsWindowVisible`,
    /// which returns `false` on non-interactive desktops (Session 0, private desktops,
    /// or a locked workstation) because `GetDesktopWindow()` lacks `WS_VISIBLE`.
    unsafe fn has_visible_style(hwnd: HWND) -> bool {
        !hwnd.is_null() && ((GetWindowLongW(hwnd, GWL_STYLE) as u32) & WS_VISIBLE) != 0
    }

    fn from_win_rect(r: RECT) -> Rect {
        Rect::new(r.left, r.top, r.right, r.bottom)
    }

    fn to_win_rect(r: Rect) -> RECT {
        RECT { left: r.left, top: r.top, right: r.right, bottom: r.bottom }
    }

    unsafe fn monitor_dpi(hmon: HMONITOR) -> u32 {
        let mut dpix = 0u32;
        let mut dpiy = 0u32;
        if GetDpiForMonitor(hmon, MDT_EFFECTIVE_DPI, &mut dpix, &mut dpiy) == 0 && dpix > 0 {
            dpix
        } else {
            96
        }
    }

    unsafe fn monitor_info(hmon: HMONITOR) -> Option<MonitorRect> {
        if hmon.is_null() {
            return None;
        }
        let mut mi: MONITORINFO = mem::zeroed();
        mi.cbSize = mem::size_of::<MONITORINFO>() as u32;
        if GetMonitorInfoW(hmon, &mut mi) == 0 {
            return None;
        }
        Some(MonitorRect {
            bounds: from_win_rect(mi.rcMonitor),
            work: from_win_rect(mi.rcWork),
            dpi: monitor_dpi(hmon),
            primary: (mi.dwFlags & MONITORINFOF_PRIMARY) != 0,
        })
    }

    unsafe fn enumerate_monitors() -> Vec<MonitorRect> {
        unsafe extern "system" fn callback(
            hmon: HMONITOR,
            _hdc: HDC,
            _rect: *mut RECT,
            data: LPARAM,
        ) -> BOOL {
            let out = &mut *(data as *mut Vec<MonitorRect>);
            if let Some(info) = monitor_info(hmon) {
                out.push(info);
            }
            1
        }
        let mut monitors = Vec::new();
        let _ = EnumDisplayMonitors(
            ptr::null_mut(),
            ptr::null(),
            Some(callback),
            (&mut monitors as *mut Vec<MonitorRect>) as LPARAM,
        );
        monitors
    }

    unsafe fn capture_snapshot(hwnd: HWND) -> Option<WindowSnapshot> {
        if hwnd.is_null() || IsIconic(hwnd) != 0 {
            return None;
        }
        let mut rect: RECT = mem::zeroed();
        if GetWindowRect(hwnd, &mut rect) == 0 {
            return None;
        }
        let outer = from_win_rect(rect);
        if !is_valid_window_rect(outer) {
            return None;
        }
        let mut wp: WINDOWPLACEMENT = mem::zeroed();
        wp.length = mem::size_of::<WINDOWPLACEMENT>() as u32;
        let normal_workspace = if GetWindowPlacement(hwnd, &mut wp) != 0 {
            let nr = from_win_rect(wp.rcNormalPosition);
            is_valid_window_rect(nr).then_some(nr)
        } else {
            None
        };
        let maximized = IsZoomed(hwnd) != 0;
        let hmon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        let monitor = monitor_info(hmon);
        let dpi = {
            let d = GetDpiForWindow(hwnd);
            if d > 0 {
                d
            } else {
                monitor.map_or(96, |m| m.dpi)
            }
        };
        Some(WindowSnapshot {
            outer,
            normal_workspace,
            maximized,
            monitor,
            dpi,
        })
    }

    fn apply_restore(
        app: &AppHandle,
        window: &WebviewWindow,
        saved: WindowSnapshot,
        stay_hidden: bool,
    ) {
        let Ok(raw_hwnd) = window.hwnd() else {
            return;
        };
        let hwnd = raw_hwnd.0 as HWND;
        let Some(state) = app.try_state::<FullscreenRestore>() else {
            return;
        };
        {
            let Ok(mut guard) = state.0.lock() else {
                return;
            };
            guard.set_restoring(true);
        }
        let _restore_guard = RestoreGuard(&state.0);

        let monitors = unsafe { enumerate_monitors() };
        let plan = plan_restore(saved, &monitors);

        match plan {
            RestorePlan::Normal { rect, .. } => {
                // Ensure both Win32 and tao clear maximized state synchronously before applying exact bounds.
                unsafe {
                    if IsZoomed(hwnd) != 0 {
                        let _ = ShowWindow(hwnd, SW_RESTORE);
                    }
                }
                if window.is_maximized().unwrap_or(false) {
                    let _ = window.unmaximize();
                }
                unsafe {
                    if stay_hidden {
                        let _ = ShowWindow(hwnd, SW_HIDE);
                    }
                    let flags = SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED;
                    let _ = SetWindowPos(
                        hwnd,
                        ptr::null_mut(),
                        rect.left,
                        rect.top,
                        rect.width(),
                        rect.height(),
                        flags,
                    );
                    // If moving back across monitors triggered WM_DPICHANGED and tao rescaled
                    // the window, re-apply exact physical bounds now that the window DPI matches.
                    let mut actual: RECT = mem::zeroed();
                    if GetWindowRect(hwnd, &mut actual) != 0
                        && needs_reapply_after_set_window_pos(from_win_rect(actual), rect)
                    {
                        let _ = SetWindowPos(
                            hwnd,
                            ptr::null_mut(),
                            rect.left,
                            rect.top,
                            rect.width(),
                            rect.height(),
                            flags,
                        );
                    }
                    let _ = InvalidateRgn(hwnd, ptr::null_mut(), 0);
                    if stay_hidden {
                        let _ = ShowWindow(hwnd, SW_HIDE);
                        let _ = window.as_ref().hide();
                    }
                }
            }
            RestorePlan::Maximized {
                normal_workspace,
                monitor_bounds,
                monitor_work,
                ..
            } => {
                unsafe {
                    if !stay_hidden {
                        // tao 0.37.1 can leave WS_MAXIMIZE set while holding borderless fullscreen
                        // bounds (covering the taskbar). Unmaximizing to `SW_SHOWNORMAL` with the
                        // saved `rcNormalPosition` first forces Windows to recalculate the exact
                        // maximized work-area bounds on the target monitor when re-maximized.
                        let mut wp: WINDOWPLACEMENT = mem::zeroed();
                        wp.length = mem::size_of::<WINDOWPLACEMENT>() as u32;
                        wp.flags = 0;
                        wp.showCmd = SW_SHOWNORMAL as u32;
                        wp.ptMinPosition = POINT { x: -1, y: -1 };
                        wp.ptMaxPosition = POINT { x: -1, y: -1 };
                        wp.rcNormalPosition = to_win_rect(normal_workspace);
                        let _ = SetWindowPlacement(hwnd, &wp);

                        // Ensure the window is on the exact target monitor before maximizing.
                        let current_mon = monitor_info(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST));
                        if current_mon.is_some_and(|m| m.bounds != monitor_bounds) {
                            let _ = SetWindowPos(
                                hwnd,
                                ptr::null_mut(),
                                monitor_work.left,
                                monitor_work.top,
                                monitor_work.width(),
                                monitor_work.height(),
                                SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
                            );
                        }
                        let _ = ShowWindow(hwnd, SW_MAXIMIZE);
                        if !window.is_maximized().unwrap_or(false) {
                            let _ = window.maximize();
                        }
                        let _ = InvalidateRgn(hwnd, ptr::null_mut(), 0);
                    } else {
                        let mut wp: WINDOWPLACEMENT = mem::zeroed();
                        wp.length = mem::size_of::<WINDOWPLACEMENT>() as u32;
                        wp.flags = 0;
                        wp.showCmd = SW_HIDE as u32;
                        wp.ptMinPosition = POINT { x: -1, y: -1 };
                        wp.ptMaxPosition = POINT { x: -1, y: -1 };
                        wp.rcNormalPosition = to_win_rect(normal_workspace);
                        let _ = SetWindowPlacement(hwnd, &wp);
                        let _ = ShowWindow(hwnd, SW_HIDE);
                        let _ = window.as_ref().hide();
                    }
                }
            }
        }

        if !stay_hidden {
            if let Some(after) = unsafe { capture_snapshot(hwnd) } {
                if let Ok(mut guard) = state.0.lock() {
                    guard.note_restored(after);
                }
            }
        }
    }

    fn queue_restore(app: &AppHandle, directive: ExitDirective) {
        queue_restore_attempt(app, directive, 0);
    }

    fn queue_restore_attempt(app: &AppHandle, directive: ExitDirective, attempt: u8) {
        let app_clone = app.clone();
        // Hop off the UI thread so `app.run_on_main_thread` posts `Message::Task` through
        // `EventLoopProxy::send_event` strictly AFTER `tauri-runtime-wry`'s queued
        // `WindowMessage::SetFullscreen(false)` instead of running synchronously inline.
        tauri::async_runtime::spawn(async move {
            if attempt > 0 {
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
            let app_inner = app_clone.clone();
            let res = app_clone.run_on_main_thread(move || {
                let Some(state) = app_inner.try_state::<FullscreenRestore>() else {
                    return;
                };
                let (should_apply, stay_hidden) = {
                    let Ok(guard) = state.0.lock() else {
                        return;
                    };
                    (
                        guard.should_apply_queued_restore(directive.generation),
                        directive.stay_hidden || guard.is_hidden_by_app(),
                    )
                };
                if !should_apply {
                    return;
                }
                let Some(window) = app_inner.get_webview_window("main") else {
                    if let Ok(mut guard) = state.0.lock() {
                        guard.set_restoring(false);
                    }
                    return;
                };
                if !stay_hidden && window.is_fullscreen().unwrap_or(false) && attempt < 5 {
                    queue_restore_attempt(&app_inner, directive, attempt + 1);
                    return;
                }
                apply_restore(&app_inner, &window, directive.saved, stay_hidden);
            });
            if res.is_err() {
                if let Some(state) = app_clone.try_state::<FullscreenRestore>() {
                    if let Ok(mut guard) = state.0.lock() {
                        guard.set_restoring(false);
                    }
                }
            }
        });
    }

    pub fn install(window: &WebviewWindow) -> Result<(), Box<dyn Error>> {
        let app = window.app_handle().clone();
        app.manage(FullscreenRestore::default());

        // Seed initial non-fullscreen geometry right away.
        if let Ok(raw_hwnd) = window.hwnd() {
            let hwnd = raw_hwnd.0 as HWND;
            let visible = unsafe { has_visible_style(hwnd) };
            let minimized = unsafe { IsIconic(hwnd) != 0 };
            let is_fs = window.is_fullscreen().unwrap_or(false);
            if let Some(snap) = unsafe { capture_snapshot(hwnd) } {
                if let Some(state) = app.try_state::<FullscreenRestore>() {
                    if let Ok(mut guard) = state.0.lock() {
                        guard.note_observed(snap, is_fs, minimized, visible);
                    }
                }
            }
        }

        let app_for_hook = app.clone();
        window.with_webview(move |webview| {
            let controller = webview.controller();
            let Ok(core_webview) = (unsafe { controller.CoreWebView2() }) else {
                tracing::warn!("could not read CoreWebView2 for fullscreen window restore");
                return;
            };
            let mut token = 0i64;
            let app_cb = app_for_hook.clone();
            let handler = ContainsFullScreenElementChangedEventHandler::create(Box::new(
                move |sender, _| {
                    let mut contains = windows::core::BOOL::default();
                    unsafe {
                        sender
                            .ok_or_else(windows::core::Error::empty)?
                            .ContainsFullScreenElement(&mut contains)?;
                    }
                    handle_webview_fullscreen_change(&app_cb, contains.as_bool());
                    Ok(())
                },
            ));
            if unsafe { core_webview.add_ContainsFullScreenElementChanged(&handler, &mut token) }.is_err() {
                tracing::warn!("could not attach WebView2 fullscreen window-restore listener");
            }
        })?;
        Ok(())
    }

    fn handle_webview_fullscreen_change(app: &AppHandle, entering: bool) {
        let Some(window) = app.get_webview_window("main") else {
            return;
        };
        let Some(state) = app.try_state::<FullscreenRestore>() else {
            return;
        };
        if entering {
            let already_fs = window.is_fullscreen().unwrap_or(false);
            let live = window
                .hwnd()
                .ok()
                .and_then(|h| unsafe { capture_snapshot(h.0 as HWND) });
            if let Ok(mut guard) = state.0.lock() {
                guard.on_enter_fullscreen(live, already_fs);
            }
        } else {
            let visible_now = window
                .hwnd()
                .ok()
                .is_some_and(|h| unsafe { has_visible_style(h.0 as HWND) });
            let directive = state
                .0
                .lock()
                .ok()
                .and_then(|mut guard| guard.on_exit_fullscreen(visible_now));
            if let Some(dir) = directive {
                queue_restore(app, dir);
            }
        }
    }

    pub fn on_window_geometry_event(window: &Window) {
        let app = window.app_handle();
        let Some(state) = app.try_state::<FullscreenRestore>() else {
            return;
        };
        {
            let Ok(guard) = state.0.lock() else {
                return;
            };
            if guard.is_in_fullscreen() || guard.is_restoring() {
                return;
            }
        }
        let Ok(raw_hwnd) = window.hwnd() else {
            return;
        };
        let hwnd = raw_hwnd.0 as HWND;
        let visible = unsafe { has_visible_style(hwnd) };
        let minimized = unsafe { IsIconic(hwnd) != 0 };
        let is_fs = window.is_fullscreen().unwrap_or(false);
        if !visible || minimized || is_fs {
            return;
        }
        if let Some(snap) = unsafe { capture_snapshot(hwnd) } {
            if let Ok(mut guard) = state.0.lock() {
                guard.note_observed(snap, is_fs, minimized, visible);
            }
        }
    }

    pub fn on_before_hide(app: &AppHandle, window: &WebviewWindow) {
        let Some(state) = app.try_state::<FullscreenRestore>() else {
            return;
        };
        let directive = state
            .0
            .lock()
            .ok()
            .and_then(|mut guard| guard.on_before_hide());
        if let Some(dir) = directive {
            let _ = window.eval(
                "if (document.fullscreenElement || document.webkitFullscreenElement) { \
                   const fn = document.exitFullscreen || document.webkitExitFullscreen; \
                   if (typeof fn === 'function') { try { Promise.resolve(fn.call(document)).catch(() => {}); } catch {} } \
                 }",
            );
            let _ = window.set_fullscreen(false);
            queue_restore(app, dir);
        } else if window.is_fullscreen().unwrap_or(false) {
            let _ = window.set_fullscreen(false);
        }
    }

    pub fn on_before_show(app: &AppHandle) {
        if let Some(state) = app.try_state::<FullscreenRestore>() {
            if let Ok(mut guard) = state.0.lock() {
                guard.on_before_show();
            }
        }
    }

    pub fn apply_deferred_after_show(app: &AppHandle, window: &WebviewWindow) {
        let Some(state) = app.try_state::<FullscreenRestore>() else {
            return;
        };
        let deferred = state
            .0
            .lock()
            .ok()
            .and_then(|mut guard| guard.take_deferred_restore_on_show());
        if let Some(saved) = deferred {
            apply_restore(app, window, saved, false);
        }
    }
}

#[cfg(windows)]
pub use win::{
    apply_deferred_after_show, install, on_before_hide, on_before_show, on_window_geometry_event,
};

#[cfg(test)]
mod tests {
    use super::*;

    fn mon(x: i32, y: i32, w: i32, h: i32, work_bottom_inset: i32, dpi: u32, primary: bool) -> MonitorRect {
        MonitorRect {
            bounds: Rect::from_xywh(x, y, w, h),
            work: Rect::new(x, y, x + w, y + h - work_bottom_inset),
            dpi,
            primary,
        }
    }

    fn snap(
        outer: Rect,
        normal_workspace: Option<Rect>,
        maximized: bool,
        monitor: MonitorRect,
    ) -> WindowSnapshot {
        WindowSnapshot {
            outer,
            normal_workspace,
            maximized,
            monitor: Some(monitor),
            dpi: monitor.dpi,
        }
    }

    #[test]
    fn restores_exact_position_and_size_for_moved_normal_window() {
        let m1 = mon(0, 0, 1920, 1080, 40, 96, true);
        let default_centered = Rect::from_xywh(370, 160, 1180, 760);
        let moved = Rect::from_xywh(120, 75, 1020, 680);

        let mut st = FullscreenRestoreState::default();
        st.note_observed(snap(default_centered, Some(default_centered), false, m1), false, false, true);
        assert!(st.on_enter_fullscreen(Some(snap(moved, Some(moved), false, m1)), false));
        // Fullscreen geometry events while fullscreen must never overwrite saved state.
        st.note_observed(snap(m1.bounds, Some(default_centered), false, m1), true, false, true);

        let dir = st.on_exit_fullscreen(true).expect("exit directive");
        assert!(!dir.stay_hidden);
        assert!(st.should_apply_queued_restore(dir.generation));
        assert_eq!(
            plan_restore(dir.saved, &[m1]),
            RestorePlan::Normal { rect: moved, target_dpi: 96 }
        );
    }

    #[test]
    fn aero_snapped_window_restores_snapped_outer_rect_not_default_rc_normal_position() {
        let m1 = mon(0, 0, 1920, 1080, 40, 96, true);
        let stale_default = Rect::from_xywh(370, 160, 1180, 760);
        // Windows 11 left-half Aero Snap with 7px invisible resize frame offset.
        let snapped_left = Rect::new(-7, 0, 967, 1047);

        let mut st = FullscreenRestoreState::default();
        let before = snap(snapped_left, Some(stale_default), false, m1);
        assert!(st.on_enter_fullscreen(Some(before), false));
        let dir = st.on_exit_fullscreen(true).expect("exit directive");

        // Must restore the snapped outer rect pixel-for-pixel, NOT stale_default and NOT clamped +7px.
        assert_eq!(
            plan_restore(dir.saved, &[m1]),
            RestorePlan::Normal { rect: snapped_left, target_dpi: 96 }
        );
    }

    #[test]
    fn maximized_window_on_primary_monitor_restores_maximized_and_normal_rect() {
        let m1 = mon(0, 0, 1920, 1080, 40, 144, true);
        let normal_ws = Rect::from_xywh(200, 100, 1180, 760);
        let maxed_outer = Rect::new(-8, -8, 1928, 1048);

        let mut st = FullscreenRestoreState::default();
        assert!(st.on_enter_fullscreen(Some(snap(maxed_outer, Some(normal_ws), true, m1)), false));
        let dir = st.on_exit_fullscreen(true).expect("exit directive");

        assert_eq!(
            plan_restore(dir.saved, &[m1]),
            RestorePlan::Maximized {
                normal_workspace: normal_ws,
                monitor_bounds: m1.bounds,
                monitor_work: m1.work,
                target_dpi: 144,
            }
        );
    }

    #[test]
    fn maximized_window_on_secondary_monitor_stays_on_secondary_even_when_rc_normal_was_on_primary() {
        let m1 = mon(0, 0, 2560, 1440, 48, 144, true);
        let m2 = mon(2560, 0, 1920, 1080, 40, 96, false);
        let stale_primary_normal = Rect::from_xywh(300, 150, 1180, 760);
        let maxed_on_m2 = Rect::new(2552, -8, 4488, 1048);

        let plan = plan_restore(snap(maxed_on_m2, Some(stale_primary_normal), true, m2), &[m1, m2]);
        match plan {
            RestorePlan::Maximized {
                normal_workspace,
                monitor_bounds,
                monitor_work,
                target_dpi,
            } => {
                assert_eq!(monitor_bounds, m2.bounds);
                assert_eq!(monitor_work, m2.work);
                assert_eq!(target_dpi, 96);
                let (cx, cy) = normal_workspace.center();
                assert!(m2.bounds.contains_point(cx, cy), "rcNormalPosition must lie on m2 so SetWindowPlacement maximizes on m2");
            }
            other => panic!("expected Maximized on m2, got {other:?}"),
        }
    }

    #[test]
    fn mixed_dpi_multi_monitor_unmaximized_window_preserves_exact_secondary_coords_and_dpi() {
        let m1 = mon(0, 0, 2560, 1440, 48, 144, true);
        let m2_left = mon(-1920, 0, 1920, 1080, 40, 96, false);
        let on_left_monitor = Rect::from_xywh(-1600, 120, 1180, 760);

        let plan = plan_restore(snap(on_left_monitor, Some(on_left_monitor), false, m2_left), &[m1, m2_left]);
        assert_eq!(
            plan,
            RestorePlan::Normal { rect: on_left_monitor, target_dpi: 96 }
        );
        // Simulate tao WM_DPICHANGED rescaling after moving back from 150% m1 to 100% m2_left:
        let dpi_drifted = Rect::from_xywh(-1600, 120, 787, 507);
        assert!(needs_reapply_after_set_window_pos(dpi_drifted, on_left_monitor));
        assert!(!needs_reapply_after_set_window_pos(on_left_monitor, on_left_monitor));
    }

    #[test]
    fn top_docked_taskbar_converts_workspace_and_screen_coordinates_accurately() {
        let m1 = MonitorRect {
            bounds: Rect::from_xywh(0, 0, 1920, 1080),
            work: Rect::new(0, 40, 1920, 1080),
            dpi: 96,
            primary: true,
        };
        let offset = primary_work_offset(&[m1]);
        assert_eq!(offset, (0, 40));
        let screen_r = Rect::from_xywh(100, 140, 1180, 760);
        let ws_r = screen_to_workspace(screen_r, offset);
        assert_eq!(ws_r, Rect::from_xywh(100, 100, 1180, 760));
        assert_eq!(workspace_to_screen(ws_r, offset), screen_r);
    }

    #[test]
    fn disconnected_monitor_clamps_and_scales_onto_surviving_monitor() {
        let m1 = mon(0, 0, 1920, 1080, 40, 96, true);
        let m2_gone = mon(1920, 0, 2560, 1440, 48, 144, false);
        let was_on_m2 = Rect::from_xywh(2200, 200, 1500, 900);

        let plan = plan_restore(snap(was_on_m2, Some(was_on_m2), false, m2_gone), &[m1]);
        match plan {
            RestorePlan::Normal { rect, target_dpi } => {
                assert_eq!(target_dpi, 96);
                assert_eq!(rect.width(), 1000); // 1500 * 96 / 144
                assert_eq!(rect.height(), 600); // 900 * 96 / 144
                assert!(rect.left >= m1.work.left && rect.right <= m1.work.right);
                assert!(rect.top >= m1.work.top && rect.bottom <= m1.work.bottom);
            }
            other => panic!("expected Normal clamped to m1, got {other:?}"),
        }
    }

    #[test]
    fn duplicate_enter_fullscreen_does_not_overwrite_saved_bounds_with_fullscreen_rect() {
        let m1 = mon(0, 0, 1920, 1080, 40, 96, true);
        let pre = Rect::from_xywh(210, 90, 1100, 700);
        let mut st = FullscreenRestoreState::default();

        assert!(st.on_enter_fullscreen(Some(snap(pre, Some(pre), false, m1)), false));
        // Second enter while already fullscreen carries fullscreen bounds — must be ignored.
        assert!(!st.on_enter_fullscreen(Some(snap(m1.bounds, Some(pre), false, m1)), true));

        let dir = st.on_exit_fullscreen(true).expect("exit directive");
        assert_eq!(dir.saved.outer, pre);
    }

    #[test]
    fn enter_after_window_already_fullscreen_falls_back_to_last_normal() {
        let m1 = mon(0, 0, 1920, 1080, 40, 96, true);
        let pre = Rect::from_xywh(310, 140, 1000, 650);
        let mut st = FullscreenRestoreState::default();
        st.note_observed(snap(pre, Some(pre), false, m1), false, false, true);

        // Even if live capture sees the fullscreen rect because tao already transitioned,
        // `window_already_fullscreen = true` refuses it and uses `last_normal`.
        assert!(st.on_enter_fullscreen(Some(snap(m1.bounds, Some(pre), false, m1)), true));
        let dir = st.on_exit_fullscreen(true).expect("exit directive");
        assert_eq!(dir.saved.outer, pre);
    }

    #[test]
    fn minimized_and_hidden_events_never_corrupt_last_normal() {
        let m1 = mon(0, 0, 1920, 1080, 40, 96, true);
        let good = Rect::from_xywh(150, 120, 1050, 700);
        let minimized_sentinel = Rect::from_xywh(-32000, -32000, 160, 28);
        let zero = Rect::from_xywh(0, 0, 0, 0);

        let mut st = FullscreenRestoreState::default();
        st.note_observed(snap(good, Some(good), false, m1), false, false, true);
        st.note_observed(snap(minimized_sentinel, Some(good), false, m1), false, true, true);
        st.note_observed(snap(minimized_sentinel, Some(good), false, m1), false, false, true);
        st.note_observed(snap(zero, Some(good), false, m1), false, false, false);

        assert!(st.on_enter_fullscreen(None, false));
        let dir = st.on_exit_fullscreen(true).expect("exit directive");
        assert_eq!(dir.saved.outer, good);
    }

    #[test]
    fn rapid_reenter_cancels_stale_queued_exit_restore() {
        let m1 = mon(0, 0, 1920, 1080, 40, 96, true);
        let pre = Rect::from_xywh(180, 95, 1120, 720);
        let mut st = FullscreenRestoreState::default();

        assert!(st.on_enter_fullscreen(Some(snap(pre, Some(pre), false, m1)), false));
        let exit1 = st.on_exit_fullscreen(true).expect("exit 1");
        assert!(st.should_apply_queued_restore(exit1.generation));

        // User rapidly re-enters fullscreen before the queued task runs.
        assert!(st.on_enter_fullscreen(Some(snap(pre, Some(pre), false, m1)), false));
        assert!(!st.should_apply_queued_restore(exit1.generation));

        let exit2 = st.on_exit_fullscreen(true).expect("exit 2");
        assert_ne!(exit1.generation, exit2.generation);
        assert!(st.should_apply_queued_restore(exit2.generation));
        assert!(!st.should_apply_queued_restore(exit1.generation));
    }

    #[test]
    fn close_to_tray_hide_while_fullscreen_stays_hidden_and_restores_on_next_show() {
        let m1 = mon(0, 0, 1920, 1080, 40, 96, true);
        let pre = Rect::from_xywh(85, 65, 980, 640);
        let mut st = FullscreenRestoreState::default();

        assert!(st.on_enter_fullscreen(Some(snap(pre, Some(pre), false, m1)), false));
        let hide_dir = st.on_before_hide().expect("hide exits fullscreen");
        assert!(hide_dir.stay_hidden);
        assert_eq!(hide_dir.saved.outer, pre);
        assert!(st.is_hidden_by_app());
        // Late WebView2 ContainsFullScreenElementChanged(false) is a no-op once hide already ended tracking.
        assert!(st.on_exit_fullscreen(false).is_none());

        // Later user opens Hubchat from tray: deferred restore applies exact pre-fullscreen snapshot.
        st.on_before_show();
        assert!(!st.is_hidden_by_app());
        let deferred = st.take_deferred_restore_on_show().expect("deferred restore");
        assert_eq!(deferred.outer, pre);
        assert!(st.take_deferred_restore_on_show().is_none());
    }

    #[test]
    fn sequential_fullscreen_sessions_track_new_window_position() {
        let m1 = mon(0, 0, 1920, 1080, 40, 96, true);
        let pos1 = Rect::from_xywh(100, 100, 900, 600);
        let pos2 = Rect::from_xywh(600, 220, 1100, 720);
        let mut st = FullscreenRestoreState::default();

        assert!(st.on_enter_fullscreen(Some(snap(pos1, Some(pos1), false, m1)), false));
        let d1 = st.on_exit_fullscreen(true).expect("exit 1");
        assert_eq!(d1.saved.outer, pos1);
        st.set_restoring(false);

        // User drags window to pos2, then fullscreens another video.
        st.note_observed(snap(pos2, Some(pos2), false, m1), false, false, true);
        assert!(st.on_enter_fullscreen(Some(snap(pos2, Some(pos2), false, m1)), false));
        let d2 = st.on_exit_fullscreen(true).expect("exit 2");
        assert_eq!(d2.saved.outer, pos2);
    }

    #[test]
    fn exit_sets_restoring_and_blocks_stale_tao_events_until_restore_completes() {
        let m1 = mon(0, 0, 1920, 1080, 40, 96, true);
        let pre = Rect::from_xywh(160, 120, 980, 620);
        let tao_stale_default = Rect::from_xywh(370, 160, 1180, 760);
        let mut st = FullscreenRestoreState::default();

        assert!(st.on_enter_fullscreen(Some(snap(pre, Some(pre), false, m1)), false));
        let d1 = st.on_exit_fullscreen(true).expect("exit 1");
        assert!(st.is_restoring());
        assert_eq!(d1.saved.outer, pre);

        // Before our async-queued main-thread restore task runs, tao's SetWindowPlacement
        // emits Moved/Resized with the stale default rect — must be ignored.
        st.note_observed(snap(tao_stale_default, Some(tao_stale_default), false, m1), false, false, true);

        // Rapid re-enter while still restoring must keep original `pre`, not tao's transient rect.
        assert!(st.on_enter_fullscreen(Some(snap(tao_stale_default, Some(tao_stale_default), false, m1)), false));
        assert!(!st.should_apply_queued_restore(d1.generation));
        let d2 = st.on_exit_fullscreen(true).expect("exit 2");
        assert_eq!(d2.saved.outer, pre);
    }

    #[test]
    fn show_after_hide_invalidates_stale_queued_stay_hidden_restore() {
        let m1 = mon(0, 0, 1920, 1080, 40, 96, true);
        let pre = Rect::from_xywh(90, 70, 960, 600);
        let mut st = FullscreenRestoreState::default();

        assert!(st.on_enter_fullscreen(Some(snap(pre, Some(pre), false, m1)), false));
        let hide_dir = st.on_before_hide().expect("hide exits fullscreen");
        assert!(hide_dir.stay_hidden);
        assert!(st.should_apply_queued_restore(hide_dir.generation));

        // Reopening before the queued stay_hidden task fires cancels that task while preserving
        // the deferred restore snapshot for `apply_deferred_after_show`.
        st.on_before_show();
        assert!(!st.should_apply_queued_restore(hide_dir.generation));
        assert!(!st.is_restoring());
        let deferred = st.take_deferred_restore_on_show().expect("deferred snapshot");
        assert_eq!(deferred.outer, pre);
    }

    #[test]
    fn restoring_guard_blocks_transient_geometry_events() {
        let m1 = mon(0, 0, 1920, 1080, 40, 96, true);
        let good = Rect::from_xywh(220, 130, 1020, 680);
        let bogus_default = Rect::from_xywh(370, 160, 1180, 760);
        let mut st = FullscreenRestoreState::default();

        st.note_observed(snap(good, Some(good), false, m1), false, false, true);
        st.set_restoring(true);
        st.note_observed(snap(bogus_default, Some(bogus_default), false, m1), false, false, true);
        st.set_restoring(false);

        assert!(st.on_enter_fullscreen(None, false));
        let dir = st.on_exit_fullscreen(true).expect("exit");
        assert_eq!(dir.saved.outer, good);
    }
}
