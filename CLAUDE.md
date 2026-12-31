# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

Unmerged work, open problems and how to resume: `HANDOFF.md`.

<fork_purpose>

This repo is a fork of GlazeWM whose goal is adding PaperWM-style scrolling layouts. See `scrolling_design.md` for the design intent. Summary:

- Each workspace gets a horizontally scrolling strip of windows (like PaperWM).
- Scrolling along the top bar (zebar) scrolls left/right through windows.
- New windows open side-by-side instead of being squeezed to fit; overflow scrolls off-screen.
- Vertical stacking/unstacking of windows within a column should behave like PaperWM.
- Workspace/desktop and zebar behavior otherwise stays as in upstream GlazeWM.
- Must install side-by-side with upstream GlazeWM (separate install path) so both can be compared on one machine.

Side-by-side identity ("GlazeWM Scrolling"). Never reintroduce upstream identifiers:

- Runtime constants in `wm-common/src/app_identity.rs`: `APP_NAME`, `CLI_BIN_NAME` (`glazewm-scrolling`), `APP_DATA_DIR` (`~/.glzr/glazewm-scrolling/`, config + logs), `CONFIG_PATH_ENV_VAR` (`GLAZEWM_SCROLLING_CONFIG_PATH`). Use these instead of string literals.
- Windows installer (`resources/wix/`): own `UpgradeCode`s/component GUIDs, installs to `C:\Program Files\glzr.io\GlazeWM Scrolling\`, CLI installed as `cli\glazewm-scrolling.exe`, registry `HKLM\SOFTWARE\glzr.io\GlazeWM Scrolling`.
- macOS: bundle ID `io.glzr.glazewm-scrolling` (`resources/Info.plist`), app `GlazeWMScrolling.app`.
- Cargo bin names (`glazewm`, `glazewm-cli`, `glazewm-watcher`) unchanged; only installed names differ.
- Intentionally shared with upstream: single-instance lock (`wm-platform/src/platform_impl/*/single_instance.rs`; prevents both WMs running at once) and `DEFAULT_IPC_PORT` 6123 (`wm-common/src/ipc.rs`; zebar connects to it).

</fork_purpose>

<project_overview>
GlazeWM is a window manager for macOS and Windows, written in Rust.

Crate structure (`packages/*`):

- **wm** (bin): Main application, which implements the core window management logic. Install path on Windows: `C:\Program Files\glzr.io\GlazeWM Scrolling\glazewm.exe` (upstream: `glzr.io\GlazeWM\`)
- **wm-cli** (bin, lib): CLI for interacting with the main application. Added to `$PATH` by default. Install path on Windows: `C:\Program Files\glzr.io\GlazeWM Scrolling\cli\glazewm-scrolling.exe`
- **wm-common** (lib): Shared types, utilities, and constants used across other crates (incl. `InvokeCommand`/`AppCommand` clap definitions in `app_command.rs`, config types in `parsed_config.rs`, IPC DTOs).
- **wm-ipc-client** (lib): WebSocket client library for IPC with the main application.
- **wm-macros** (lib): Proc macros (`SubEnum`, `EnumFromInner`) used to define container enum subtypes.
- **wm-platform** (lib): Wrappers over platform-specific APIs; other crates do not call Windows/macOS APIs directly. Platform code lives in `src/platform_impl/{windows,macos}`.
- **wm-watcher** (Windows-only) (bin): Watchdog process ensuring proper cleanup when the main application exits. Install path on Windows: `C:\Program Files\glzr.io\GlazeWM Scrolling\glazewm-watcher.exe`

</project_overview>

<commands>

Toolchain is nightly (`rust-toolchain.toml`). CI (`.github/workflows/lint-check.yaml`) runs:

```sh
cargo fmt --check
cargo clippy --all-targets --all-features -- -D warnings   # clippy pedantic enabled workspace-wide
```

Other:

```sh
cargo build                          # default members: wm, wm-cli
cargo build -p wm-watcher            # once; `cargo run` doesn't build it, and without it crashed sessions leave windows hidden
cargo run -- start --verbose         # runs the wm (debug logs); stop a hung instance with `Stop-Process -Name glazewm -Force`
                                     # logs also go to ~/.glzr/glazewm-scrolling/logs/glazewm.YYYY-MM-DD.log (same level, last 7 days)
cargo test                           # all tests
cargo test -p wm                     # one crate
cargo test -p wm <test_name_substr>  # single test
```

- Config path: `~/.glzr/glazewm-scrolling/config.yaml`, override with `GLAZEWM_SCROLLING_CONFIG_PATH` env var or `--config` arg. Default config: `resources/assets/sample-config.yaml` (embedded via `include_str!`).
- `VERSION_NUMBER` env (set in `.cargo/config.toml`, default `0.0.0`) controls displayed version.
- Formatting: 2-space indent, `max_width = 75`, crate-granular imports grouped std/external/crate (`rustfmt.toml`).
- Local installer: follow `SCROLLING.md` "Building an installer", not `package.ps1` (its `ui_access` feature makes unsigned exes fail to start: "A referral was returned from the server"). Keep `-p wm-watcher`, or a stale watcher gets packaged. Always bump `VERSION_NUMBER` (a same-version MSI leaves old files). Install: `glazewm-scrolling command wm-exit`, elevated `msiexec /i <msi> /qn` (UAC prompt), then `Start-ScheduledTask -TaskName 'Launch GlazeWM Scrolling'` (runs it elevated; starting the exe directly doesn't).

</commands>

<architecture>

**Command-event loop.** All WM state lives in `WmState` (`packages/wm/src/wm_state.rs`). `start_wm` in `main.rs` runs a `tokio::select!` loop over platform events, keybindings, and IPC messages, dispatching to `WindowManager` (`wm.rs`):

- Platform events → handlers in `packages/wm/src/events/` (window shown/destroyed/focused/moved, display changes, mouse move).
- Commands (keybindings, IPC, CLI) → `WindowManager::run_command` matches on `InvokeCommand` (defined in `wm-common/src/app_command.rs`) and calls functions in `packages/wm/src/commands/{container,window,workspace,monitor,general}`. Commands also call each other.
- Adding a user-facing command = add variant to `InvokeCommand` + match arm in `wm.rs` + implementation under `commands/`.

**Deferred sync.** Commands/events mutate the container tree only; they never move native windows directly. They queue work on `state.pending_sync` (`pending_sync.rs`: `queue_container_to_redraw`, `queue_focus_change`, `queue_workspace_to_reorder`, etc.). After each event/command batch, `platform_sync` (`commands/general/platform_sync.rs`) computes rects and applies positions, focus, z-order, window effects, and show/hide to native windows.

**Container tree.** `Root → Monitor → Workspace → (SplitContainer | TilingWindow | NonTilingWindow)`. Split containers only hold tiling windows/splits and must have ≥1 child. Non-tiling windows (floating/minimized/maximized/fullscreen) are direct workspace children. Containers are `Rc<RefCell<..>>` wrappers in `packages/wm/src/models/`; the `Container` enum and subtypes (`TilingContainer`, `WindowContainer`, `DirectionContainer`, ...) are generated via `wm-macros` + `enum_as_inner` + `ambassador` delegation.

**Traits** (`packages/wm/src/traits/`) supply tree navigation (`CommonGetters`: parent, children, siblings, descendants, focus order), `TilingDirectionGetters`, `TilingSizeGetters`, `PositionGetters`, `WindowGetters`. Often implemented via `macro_rules!` (e.g. `impl_position_getters_as_resizable!`).

**Layout math (key for scrolling work).** No separate layout engine: a tiling container's rect is computed recursively in `PositionGetters::to_rect` (`traits/position_getters.rs`) from its parent's rect, the parent's `TilingDirection` (`Horizontal`/`Vertical`, `wm-common/src/tiling_direction.rs`), its fractional `tiling_size` (siblings sum to 1.0), gaps, and previous siblings' rects. In the tiling layout, all tiling children therefore fit within the workspace rect (see scrolling layout below for the exception). Resizing/insertion logic that maintains `tiling_size` lives in `commands/container/` (`attach_container`, `resize_tiling_container`, `flatten_*`, `wrap_in_split_container`, `move_container_within_tree`).

**Scrolling layout.** `Workspace` has a `layout` (`WorkspaceLayout::{Scrolling, Tiling}`, initial value from `WorkspaceConfig.layout`, changed at runtime via `set-layout`/`toggle-layout`), a `scroll_offset` (px), and `ScrollingConfig` (`general.scrolling`). Key rules:

- Direct tiling children of a scrolling workspace are *columns*. For columns only, `tiling_size` means "fraction of viewport width" and does NOT sum to 1; inside a column, normal proportional semantics apply. Check with `CommonGetters::scrolling_parent()` / `scrolling_workspace()`.
- Every size/tree helper branches on this: `attach_container` (default width), `detach_container` (no redistribution), `resize_tiling_container` (independent clamp), `flatten_split_container`/`wrap_in_split_container` (preserve column width), `flatten_child_split_containers` (never inverts a scrolling workspace's direction), `container_to_resize`. New code touching sizes must respect this.
- Pure geometry (spans, reveal, clamp, visibility, presets) lives in `packages/wm/src/scrolling.rs`; column rects come from `traits::scrolling_column_rect`.
- `platform_sync` calls `update_scroll_offsets` before redrawing: viewport minimally scrolls to the workspace's most recently focused column (view is derived from focus). Use `Workspace::tiling_insertion_point` to insert tiling windows (column-level in scrolling workspaces).
- Columns fully outside the viewport are cloaked (Windows; any `hide_method`) and parked *within* the viewport (`Workspace::parked_column_rect`), stay in the taskbar, and drive `DisplayState` like hidden workspaces. Never leave them off-screen: DWM thumbnails of off-screen windows freeze (verified), peek previews (planned) depend on live thumbnails, and off-screen windows are unreachable if the WM dies. Shutdown (`WmState::drop`) and `wm-watcher` uncloak windows.
- Windows cloaks owned windows (dialogs, `GW_OWNER`) with their owner, and they can't be uncloaked separately (verified). Hence in scrolling workspaces, windows owned by a managed window open floating (`manage_window`), focusing one reveals its owner's column (`Workspace::focused_column`), and their `DisplayState` follows the owner (`is_scrolled_out`/`outdated_dialogs` in `platform_sync`). Otherwise the cloak is mistaken for a close, causing an unmanage/manage loop.
- Scrolling commands: `commands/scrolling/` (`scroll`, `consume-into-column [--from]`, `expel-from-column [--last]`, `cycle-column-width`, `toggle-column-full-width`, `center-column`, `focus/move --column first|last`, `set-layout`, `toggle-layout`). `move left/right` swaps whole columns. `center-column` queues `pending_sync.queue_workspace_to_center`; `update_scroll_offsets` then uses `RevealMode::Centered` once (later minimal reveals keep it).

**Hiding windows.** Windows on non-displayed workspaces are hidden by `reposition_window` in `platform_sync.rs` — moved to a monitor "hide corner" (`HideCorner`, leaving a `VISIBLE_SLIVER`) or cloaked (Windows), per `HideMethod` config. `DisplayState` (Shown/Showing/Hiding/Hidden) tracks transitions so resulting platform events can be ignored.

- The WM only shows windows it hid itself: never set `WS_VISIBLE` on a `DisplayState::Shown` window (`set_visibility`, shutdown cleanup) or as a side effect (`set_z_order` has no `SWP_SHOWWINDOW`). Otherwise windows their app hides right after creating them (e.g. Google Drive's log console) are re-shown, and their hide event looks stale.
- The WM removes `WS_VISIBLE` only with `HideMethod::Hide`. With other hide methods, a hidden event for a window without `WS_VISIBLE` means its app hid it: `handle_window_hidden` unmanages it in any `DisplayState`.

**Async moves vs. app fullscreen (Windows).** The WM's moves are async and move events carry no position (handlers read the current frame), so a WM move can undo an app's own fullscreen before it's seen (e.g. Steam Big Picture opening next to a column). `pending_window_moves.rs` covers: outdated moves (`MoveEcho::Stale`), unhandled fullscreen before a move (`has_unhandled_fullscreen`, move skipped), and fullscreen overridden by a move in flight (`take_overridden_fullscreen`: window lost its frame since the request).

**WinUI fullscreen (Windows).** WinUI apps (e.g. Photos) enter fullscreen by moving their window to the exact monitor rect, and only then remove its frame. They exit fullscreen if the window is moved to any other rect (even 1px), so `reposition_window` doesn't add shadow borders to a fullscreen window already covering the monitor exactly (`covers_monitor_exactly`).

**Minimized windows (Windows).** `WindowState::Minimized` is only set once a window is natively minimized, so `platform_sync` never minimizes windows. A `Minimized` window that isn't natively minimized was just restored and its event is still queued; minimizing it would undo the restore (fullscreen games change the display mode when refocused, which redraws everything before that event: Stardew Valley minimize loop).

**Command palette (Windows).** `wm/src/command_palette.rs` builds the entries (config keybindings + `COMMON_COMMANDS`) and searches them; titles come from `InvokeCommand::title` (`wm-common/src/command_title.rs`). The window is `wm_platform::CommandPalette`, on the event loop thread.

- It takes OS focus, but the WM gets no events for its own process' windows, so WM focus and `is_focus_synced` don't change.
- After a pick it stays visible and focused until the WM has run the commands and focused a window. Don't hide it or restore focus earlier: the resulting focus event would arrive after the command's and undo it (e.g. bounce back to the previous workspace).
- Never call Win32 functions that send messages to its windows while its `STATE` is borrowed.
- Rebinding (F2): `PaletteRecording` (pure state machine) gets keys from the keyboard hook (`record_key`), which bypasses keybindings. `PaletteEvent::Rebind` -> `rebind_command` -> `UserConfig::edit_keybindings`. `wm/src/config_editor.rs` splices the config text (never reserialize the config: loses comments) and verifies that the result parses to the expected config.

**Tests.** Mock builders for models live in `packages/wm/src/test_utils.rs` (uses `bon` builders, mock monitor 1680x1050) and `packages/wm-platform/src/test_utils.rs` (incl. `TestNativeWindow`: a real, invisible window; Windows only).

</architecture>

<output_guidelines>

- Be extremely concise. Sacrifice grammar for the sake of conciseness.
- Do not leave partial or simplified implementations.
- The required quality standard is high. Low quality code will be rejected.
- Do not proceed with solutions that are hacky. Solutions must be robust, maintainable, and extendable. Ask guiding questions if uncertain about a solution.

</output_guidelines>

<code_style_guidelines>

- Avoid `.unwrap()` wherever possible.
- For error handling:
  - Use `crate::Error` and `crate::Result` within the `wm-platform` crate.
  - Use `anyhow` in all other crates.
- For logging, use `tracing` macros (e.g. `tracing::info!("...")`).

</code_style_guidelines>

<code_comment_guidelines>

- Functions should always be documented.
- Use punctuation mark at the end of all comments.
- If using unsafe features, include a "SAFETY: ..." comment.
- Wrap type names in backticks (e.g. `NativeMonitor`).

Comment structure:

```rs
/// <Concise summary of the function or type>
///
/// (optional) <Notable caveats for usage (kept brief)>
///
/// (optional) <Describe return value if ambiguous (e.g. "Returns a vector of `NativeMonitor`, sorted by their position from left-to-right.")>
///
/// (optional) # Example usage
///
/// <Code block with example usage>
///
/// (optional) # Platform-specific
///
/// <Bullet-point list of behavioral differences on macOS vs Windows>
pub fn my_function() { ... }
```

</code_comment_guidelines>

<test_guidelines>

- Use `#[cfg(test)]` for test modules.
- Write unit tests for core functionality.

</test_guidelines>
