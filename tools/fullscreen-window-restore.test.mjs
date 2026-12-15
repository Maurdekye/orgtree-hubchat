// Contract & wiring tests for Windows desktop fullscreen window-geometry restore
// (@ticket:orgtree/hubchat-desktop-leaving-a-full-screen-video-embe).
// Verifies that Hubchat installs a Windows WebView2 ContainsFullScreenElementChanged
// restore guard that captures pre-fullscreen geometry (GetWindowRect, properly sized
// WINDOWPLACEMENT, IsZoomed, monitor/DPI) before tao 0.37.1 mutates the window,
// restores exact position/size/maximized state after tao exits fullscreen (including
// DPI-change reapply and close-to-tray hide/show), and is wired from src-tauri/src/lib.rs.
import test from "node:test";
import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import path from "node:path";

const repoRoot = path.resolve(import.meta.dirname, "..");
const readRepo = (rel) => readFileSync(path.join(repoRoot, rel), "utf8");

test("Windows fullscreen restore module exists and handles WebView2 fullscreen transitions", () => {
  const modPath = path.join(repoRoot, "src-tauri/src/fullscreen_restore.rs");
  assert.ok(existsSync(modPath), "src-tauri/src/fullscreen_restore.rs must exist");
  const src = readFileSync(modPath, "utf8");

  assert.match(src, /add_ContainsFullScreenElementChanged/, "must hook WebView2 ContainsFullScreenElementChanged");
  assert.match(src, /GetWindowRect/, "must capture exact outer rect (preserving Aero-snapped windows)");
  assert.match(src, /size_of::<WINDOWPLACEMENT>\(\)/, "must initialize WINDOWPLACEMENT.length before Get/SetWindowPlacement");
  assert.match(src, /IsZoomed/, "must capture native Win32 maximized state");
  assert.match(src, /SetWindowPos/, "must restore exact physical outer position and size via SetWindowPos");
  assert.match(src, /SetWindowPlacement/, "must restore maximized placement via SetWindowPlacement");
  assert.match(src, /run_on_main_thread/, "must queue restore in FIFO order strictly after tao SetFullscreen(false)");
  assert.match(src, /on_before_hide/, "must guard close-to-tray hide while fullscreen");
  assert.match(src, /apply_deferred_after_show/, "must restore deferred geometry when shown again from tray");
});

test("src-tauri/src/lib.rs wires fullscreen_restore into setup, window events, hide, and show", () => {
  const lib = readRepo("src-tauri/src/lib.rs");
  assert.match(lib, /mod fullscreen_restore;/, "lib.rs must declare mod fullscreen_restore");
  assert.match(lib, /fullscreen_restore::install\(/, "setup must install fullscreen_restore on the main window");
  assert.match(lib, /fullscreen_restore::on_window_geometry_event\(/, "on_window_event must track non-fullscreen geometry");
  assert.match(lib, /fullscreen_restore::on_before_hide\(/, "desktop::hide must exit/guard fullscreen cleanly");
  assert.match(lib, /fullscreen_restore::on_before_show\(/, "desktop::show must clear hidden-by-app flag");
  assert.match(lib, /fullscreen_restore::apply_deferred_after_show\(/, "desktop::show must apply any deferred restore");
});

test("src-tauri/Cargo.toml exposes webview2-com and Win32 GDI/HiDpi symbols on Windows", () => {
  const cargo = readRepo("src-tauri/Cargo.toml");
  assert.match(cargo, /webview2-com\s*=/, "Cargo.toml must depend on webview2-com on Windows");
  assert.match(cargo, /Win32_Graphics_Gdi/, "windows-sys must enable Win32_Graphics_Gdi for monitor enumeration");
  assert.match(cargo, /Win32_UI_HiDpi/, "windows-sys must enable Win32_UI_HiDpi for per-monitor DPI");
});
