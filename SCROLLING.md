# GlazeWM Scrolling

A fork of [GlazeWM](https://github.com/glzr-io/glazewm) that adds a PaperWM-style scrolling layout. Workspaces hold a horizontal strip of columns that scrolls to keep the focused column in view, so new windows open side-by-side instead of being squeezed to fit.

Everything else (workspaces, monitors, window rules, Zebar) behaves as in upstream GlazeWM.

## Side-by-side with upstream GlazeWM

GlazeWM Scrolling installs and stores its files separately, so both can be installed on one machine:

| | GlazeWM | GlazeWM Scrolling |
| --- | --- | --- |
| Install path | `C:\Program Files\glzr.io\GlazeWM\` | `C:\Program Files\glzr.io\GlazeWM Scrolling\` |
| CLI | `glazewm` | `glazewm-scrolling` |
| Config | `~/.glzr/glazewm/config.yaml` | `~/.glzr/glazewm-scrolling/config.yaml` |
| Config path env var | `GLAZEWM_CONFIG_PATH` | `GLAZEWM_SCROLLING_CONFIG_PATH` |

Only one of them can run at a time (they share the single-instance lock). They also share IPC port 6123, so Zebar works with either one. To switch, exit one from its tray icon, then start the other.

## Layouts

Each workspace has a layout, set with `layout` in its workspace config and changeable at runtime:

- `scrolling` (default): columns in a horizontally scrolling strip.
- `tiling`: upstream GlazeWM's layout, where all windows fit on screen.

```yaml
workspaces:
  - name: '1'
  - name: '2'
    layout: 'tiling'
```

Switching a workspace between layouts keeps its windows and their order.

## How the scrolling layout works

- **Columns.** Each window opens in a new column to the right of the focused one. The column takes `default_column_width` (50% by default) of the workspace width. Columns may extend past the screen.
- **Scrolling follows focus.** The view scrolls just far enough to show the focused column in full. A lone column narrower than the screen is centered, as in PaperWM (`center_single_column`). `focus --direction left|right` moves between columns; at either end of the strip it continues to the adjacent monitor, as in upstream GlazeWM.
- **Stacks.** A column can hold several windows stacked vertically. `consume-into-column` stacks the focused window into the neighbouring column, and `expel-from-column` moves it out into its own column. As in PaperWM, `consume-into-column --from right` (`win+i`) instead pulls the neighbouring window into the focused column, and `expel-from-column --direction right --last` (`win+o`) pushes the column's bottom window out. `focus --direction up|down` moves within a stack, and `move --direction up|down` reorders it.
- **Moving columns.** `move --direction left|right` swaps the whole focused column with its neighbour.
- **Widths.** `cycle-column-width` steps the focused column through `column_width_presets`. `resize --width` and `size --width` work on whole columns, relative to the workspace width.
- **Off-screen columns** are hidden from the screen but stay in the taskbar. Focusing one (for example from the taskbar) scrolls to it. If GlazeWM Scrolling exits or crashes, all windows are restored.
- **Dialogs.** Windows that belong to another window (for example an app's settings window) open floating instead of in their own column. They're hidden while their app's column is off-screen, and focusing one scrolls to that column. `focus --direction` moves from a dialog to the columns next to its app's column. Windows enforces the former, so tiling a dialog is not recommended. In workspaces with the `tiling` layout, they're tiled as in upstream GlazeWM.
- **Peeking columns.** A column partly outside the screen is shown according to `peek_mode`:
  - `auto` (default): the real window extends past the screen edge. At an edge shared with another monitor, a live preview of the visible part is shown instead, so the window doesn't spill onto the other monitor. Clicking a preview focuses its window.
  - `preview`: live previews at every screen edge.
  - `hide`: peeking columns are hidden.

  Previews are Windows-only; on macOS peeking windows are always shown.
- **Animation.** When the view scrolls, the strip slides to its new position (Windows-only). During the slide, the windows are briefly replaced by live previews that the compositor moves, since moving real windows every frame is too slow for most apps. The real windows reappear at their new positions when the slide ends.

## Config

```yaml
general:
  scrolling:
    # Width of newly opened columns.
    default_column_width: '50%'

    # Widths cycled through by the `cycle-column-width` command.
    column_width_presets: ['33%', '50%', '67%', '100%']

    # How partially visible columns are shown: 'auto', 'preview' or 'hide'.
    peek_mode: 'auto'

    # Whether a lone window is centered rather than aligned to the left.
    center_single_column: true

    # Animation of the strip when it scrolls.
    animation:
      enabled: true
      duration_ms: 200
      # 'ease_out_cubic', 'ease_in_out_cubic' or 'linear'.
      easing: 'ease_out_cubic'
```

Percentages are relative to the workspace width (the monitor width minus outer gaps). Pixel values such as `'800px'` also work.

### Preventing focus steal

Upstream GlazeWM switches to a window's workspace whenever that window takes focus, even when the app grabbed focus on its own. In this fork, windows listed in `window_behavior.prevent_focus_steal` can't do that while they're off-screen, on a hidden workspace or in a column scrolled out of view. Focus goes back to the window you were using. Matching works like `window_rules`. While off-screen, matched windows also can't be focused from the taskbar or with Alt+Tab. Switch to their workspace instead.

```yaml
window_behavior:
  prevent_focus_steal:
    # Steam Big Picture grabs focus whenever its screensaver closes.
    - window_process: { equals: 'steamwebhelper' }
      window_title: { regex: '^Steam Big Picture' }
```

## Commands

The default keybindings mostly follow PaperWM's, with the Windows key (`win`) as the modifier. They replace some Windows shortcuts, e.g. `win+r` (Run) and `win+i` (Settings). Workspaces 1-9 are on `alt+1` to `alt+9`, and `win+ctrl+1` to `win+ctrl+9` move the focused window there. On macOS, `win` is the Cmd key, so change the modifier there to keep app shortcuts like Cmd+C.

| Command | Default binding | Description |
| --- | --- | --- |
| `toggle-layout` | `win+shift+\` | Toggle the focused workspace between scrolling and tiling. |
| `set-layout --layout scrolling\|tiling` | | Set the focused workspace's layout. |
| `consume-into-column --direction left\|right` | `win+[` / `win+]` | Stack the focused window into the column to the left/right. |
| `expel-from-column --direction left\|right` | `win+shift+[` / `win+shift+o` | Move the focused window out of its column, into a new column to the left/right. |
| `consume-into-column --from left\|right` | `win+i` (right) | Pull the top window of the column to the left/right into the bottom of the focused column. Focus stays put. |
| `expel-from-column --direction left\|right --last` | `win+o` (right) | Move the bottom window of the focused column out into a new column to the left/right. Focus stays put. |
| `cycle-column-width` | `win+r` | Cycle the focused column's width through `column_width_presets`. |
| `toggle-column-full-width` | `win+f` | Toggle the focused column between full width and its previous width. |
| `center-column` | `win+c` | Scroll to center the focused column. It stays centered until focus moves to a column outside the view. Columns near either end of the strip can only be centered as far as the strip allows. |
| `focus --column first\|last` | `win+home` / `win+end` | Focus the first/last column. |
| `move --column first\|last` | `win+shift+home` / `win+shift+end` | Move the focused column to the start/end of the strip. |
| `scroll --direction left\|right` | | Focus the adjacent column without leaving the workspace or moving the cursor. Meant for bars (mouse wheel). |
| `shell-exec [--elevated] [--hide-window] <program>` | | Launch a program. Unlike in upstream GlazeWM, it runs without administrator rights even if GlazeWM Scrolling runs as administrator. `--elevated` launches it as administrator (Windows-only), with a UAC prompt if GlazeWM Scrolling isn't. Flags go before the program. |

Commands can also be run from the CLI, e.g. `glazewm-scrolling command toggle-layout`.

## Command palette

`win+/` opens a search box listing commands along with their keybindings, for when you forget one. Type to search, pick a command with the arrow keys and Enter (or by clicking it), or press Escape to close the palette. Windows-only.

It lists every command bound in your config, followed by common commands without a keybinding, including focusing and moving windows to each workspace. Commands that you picked since GlazeWM Scrolling started come first. A search can also be the initials of a command ("ccw" finds "Cycle column width") or part of its name in the config ("consume").

To find out what a keybinding does, search for its keys, e.g. `win+r` or `win r`. The command with exactly that keybinding comes first, followed by ones with additional keys.

To change a keybinding, select the command and press `F2`, press the new keys, then Enter to save:

- `F2` replaces all keybindings of the command. `Shift+F2` adds another one instead.
- Delete (after `F2`) removes the command's keybindings. Escape cancels.
- If another command already has the keys, saving takes them from that command.
- Most keys need Win, Ctrl or Alt. `Win+L` and `Ctrl+Alt+Delete` are reserved by Windows.

The change is saved to the config file and works right away. Only the command's `bindings` are changed, so comments and formatting elsewhere are kept, and the previous version of the file is saved as `config.yaml.bak`. If the file was edited since it was loaded, reload the config first.

Configs created before the command palette was added need the keybinding to open it:

```yaml
keybindings:
  - commands: ['wm-open-command-palette']
    bindings: ['win+oem_question']
```

## Zebar bar with scrollbar

`resources/zebar/glazewm-scrolling` is a Zebar widget pack, based on the starter bar, that turns the bar into a scroll bar for the workspace:

- A thin strip along the bottom of the bar shows the workspace's columns. The lighter band is the part on screen, and the highlighted segment is the focused column.
- The mouse wheel anywhere over the bar scrolls one column at a time.
- Clicking the strip focuses the column under the cursor.
- A button toggles the workspace's layout.

See its [README](resources/zebar/glazewm-scrolling/README.md) for installation.

## IPC

`query workspaces` and `query monitors` include each workspace's `layout`, and for scrolling workspaces a `scrolling` object:

```json
{
  "scrollOffset": 640,
  "stripWidth": 3800,
  "focusedColumnId": "…",
  "columns": [{ "id": "…", "start": 0, "width": 1250 }]
}
```

Positions are in pixels along the strip. The viewport is the workspace's `width`, starting at `scrollOffset`. A `workspace_updated` event is emitted whenever the layout or scroll state changes.

## Building an installer

Releases are built and signed by CI (`.github/workflows/package.yaml`). To build an x64 installer locally, run the following in PowerShell from the repo root. It needs [Rust](https://rustup.rs) and the [.NET SDK](https://dotnet.microsoft.com/download).

```powershell
# Build release executables. Without the `ui_access` feature, since
# UIAccess executables only launch when signed.
$env:VERSION_NUMBER = "0.1.0"
cargo build --locked --release --target x86_64-pc-windows-msvc -p wm -p wm-cli -p wm-watcher
New-Item -ItemType Directory -Force out/x64
Copy-Item target/x86_64-pc-windows-msvc/release/glazewm*.exe out/x64/

# Install WiX 5 and its extensions, then build the MSI.
dotnet tool install --global wix --version 5.0.0
wix extension add -g WixToolset.UI.wixext/5 WixToolset.Util.wixext/5
wix build -arch x64 -ext WixToolset.UI.wixext -ext WixToolset.Util.wixext `
  -out out/installer-x64.msi resources/wix/standalone.wxs resources/wix/standalone-ui.wxs `
  -d VERSION_NUMBER="0.1.0" -d EXE_DIR="out/x64"
```

`out/installer-x64.msi` installs to `C:\Program Files\glzr.io\GlazeWM Scrolling\`, next to an existing GlazeWM install. Without UIAccess, GlazeWM Scrolling can't move or focus windows of apps running as administrator.

## Development

See [CLAUDE.md](CLAUDE.md) for the architecture of the scrolling layout, and [CONTRIBUTING.md](CONTRIBUTING.md) for general development.
