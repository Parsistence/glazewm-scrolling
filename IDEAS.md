# Ideas (not merged)

Each idea lives on its own `idea/*` branch, based on `feat/scrolling-layout`. None are merged; keep, adapt, or delete them.

| Branch | What | Status |
| --- | --- | --- |
| `idea/center-column` | `center-column` command (default `alt+c`), like PaperWM's "center window horizontally". The column stays centered until focus moves to a column that isn't fully visible. | Unit tested; live-tested via CLI. |
| `idea/focus-sync-new-windows` | Fixes an upstream bug: after a new window opens, `focus_follows_cursor` does nothing until focus changes manually. The OS focuses the window before it's managed, so the WM marks focus as unsynced and never gets another focus event. | A/B live-tested with Explorer windows: without the fix 0/3 runs worked, with it 2/3. Also worth reporting upstream. |
| `idea/bar-focused-title` | Zebar bar shows the focused window's title next to the workspaces, as PaperWM's top bar does. Only the bar on the focused workspace's monitor shows it. | Node unit tests; checked live in a screenshot (with upstream GlazeWM). The title only refreshes on focus and workspace events, not when a window renames itself. |
| `idea/center-focused-column` | Builds on `idea/center-column`. Adds the `general.scrolling.center_focused_column` setting, `never` (default) \| `always` \| `on_overflow`, similar to niri's option. `on_overflow` centers a column you focus only when it isn't fully visible. | Unit tested; `on_overflow` live-tested via CLI focus commands. |
| `idea/focus-modal-dialog` | Fixes focus flickering between an app's main window and its modal dialog. The main window is disabled, so its app hands focus on to the dialog; the WM now focuses the dialog directly (most recently focused enabled one, same workspace). Also stops `focus_follows_cursor` from refocusing on every mouse move over such a window. | Unit tested with real, invisible windows; not live-tested. |
| `idea/preview-shadows` | Fixes shadows being drawn twice (real + preview) around the start and end of a slide, and off-screen columns' shadows darkening the gap at the screen's edge. Adds a tool to compare real shadows with the model. | Unit tested; the look is not checked. |
| `idea/fix-column-rounding` | Fixes columns that sum to 100% being 1px too wide in total (e.g. 25% + 75%), which scrolled the view by 1px on focus changes. | Unit tested (failed before the fix). |
| `idea/fix-column-size-percent` | `size --width 50%` gives the same width as a 50% preset, so two such columns fit next to each other. | Unit tested (failed before the fix). |
| `idea/fix-min-size-siblings` | Fixes broken (NaN or negative) heights after enlarging one of 3+ stacked windows as far as possible, then closing or shrinking it. Also affects upstream. | Unit tested (failed before the fix). |

## For future exploration

- **Preview shadow darkness.** `idea/preview-shadows` fixes the doubled shadows found by analysis. Not known: whether the model itself (`platform_impl/windows/window_shadow.rs`, fitted to one Explorer window at 150% scale) also fits other apps and unfocused windows. Next step: measure them with the tool on that branch (steps in `HANDOFF.md`). Known remaining difference: real shadows fall on neighbouring windows, while preview shadows sit beneath all windows.

- **Clicks on something covering a peek preview.** With `peek_mode: 'preview'` or an adjacent monitor, releasing the left button within a preview's area focuses its window, even if another window covers the preview there or a drag ends there (`WindowPreviews::window_at_point` only checks the area). Found by reading the code, not reproduced. Possible fix: also require the preview's overlay to be the window at that point (`Dispatcher::window_from_point`).

- **Rounded corners on slide previews.** Mostly resolved: corners looked square largely because thumbnails drew the invisible resize borders as an opaque band; with previews cropped to the visible frame they look right. If corners ever need exact parity: previews are DWM thumbnails, which may not get the rounding DWM applies when composing the real window. One overlay window per preview with `DWMWA_WINDOW_CORNER_PREFERENCE` set to round was too slow (~20 ms per frame vs ~12 ms for the single overlay, at 90 Hz). The remaining route is DirectComposition: one visual per window with a rounded `IDCompositionRectangleClip`, hosting the window's thumbnail via the undocumented `DwmpCreateSharedThumbnailVisual`. Being undocumented, it may break with Windows updates, so it would need a fallback to the current square previews.

## Considered, not implemented

- **Modifier + mouse wheel anywhere scrolls the workspace.** Raw input (used for focus-follows-cursor) can't swallow wheel events, so this needs a low-level mouse hook. That hook would see every mouse move on the WM's event-loop thread, so any stall there would lag the cursor system-wide. Also, after a swallowed wheel event, releasing Alt opens app menus and releasing Win opens Start, which needs key-injection workarounds. Scrolling over the bar covers this without those risks.
