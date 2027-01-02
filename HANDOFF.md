# Handoff

State of unmerged work, for picking it up in a later session. `IDEAS.md` describes all ideas; this file covers the sessions of 2026-12-28 and 2027-01-02.

## State

The two open bugs from `IDEAS.md` (focus flicker with modal dialogs, dark preview shadows) and three bugs found by reviewing the layout code are fixed, each on its own local branch based on `feat/scrolling-layout`. None are merged into `feat/scrolling-layout`, which itself only got documentation changes, and none are pushed.

All five are merged into the local branch `try/five-fixes`, built as 0.1.19 and installed on 2026-12-29 for the user to try. Formatting, clippy and all tests pass on the merged code. The fixes haven't been checked on a live desktop yet. To go back, uninstall 0.1.19 and install `out/glazewm-scrolling-0.1.18-x64.msi`. 0.1.20 (built 2026-12-30 from the same branch) adds the fix for the focus border missing after closing a window, which is already on `feat/scrolling-layout`. 0.1.21 (built 2026-12-31 from the same branch) adds the fix for Photos and other WinUI apps leaving fullscreen right after F11, also already on `feat/scrolling-layout`.

| Branch | Commits | What |
| --- | --- | --- |
| `idea/focus-modal-dialog` | `6c741537` | Before focusing, a window disabled by a modal dialog is replaced with its enabled dialog (`enabled_focus_target`). |
| `idea/preview-shadows` | `391a810f`, `64e0ab20` | Draws a preview's shadow only while the real window is hidden, and fades it where the real window has none at the start or end. The second commit is a measuring tool. |
| `idea/fix-column-rounding` | `c0b44c8e` | Column widths round down, so columns summing to 100% never exceed the viewport by 1px. |
| `idea/fix-column-size-percent` | `76f0a79d` | `size --width N%` accounts for gaps, like the width presets. |
| `idea/fix-min-size-siblings` | `2a0628c9` | Sizes stay valid when siblings at the minimum size are resized (previously NaN or negative). |
| `idea/fix-covered-preview-click` | `00dde9a5` | Added 2027-01-02, local only, not in `try/five-fixes` or any installed build. A click only counts for a peek preview if the button is both pressed and released on its overlay, with no window above it. |

On each branch, `cargo fmt --check`, clippy (as in CI) and all tests pass. The tests of the last three were seen failing without the fix. The five branches merge with each other pairwise without conflicts, and `idea/fix-covered-preview-click` merges cleanly with each of them and with `try/five-fixes`. `idea/center-focused-column` (older) no longer merges cleanly into `feat/scrolling-layout`.

## Findings and decisions

- **Focus flicker.** Confirmed from code: the app's handover to its dialog arrives as a focus event that `should_override_focus` reverts for 100 ms after a window is closed. The original log is gone, but later logs show the handover itself: focus set to a window, then taken by another window of the same app 3-15 ms later. Only managed dialogs on the same workspace are considered: focusing unmanaged popups (e.g. tooltips) would be worse than a flicker, and other workspaces would cause an unexpected switch. Apps that disable windows other than the dialog's owner can still bounce once.
- **Shadows.** Real windows are hidden one by one after the previews appear, and shown one by one before they're removed. Both shadows were visible meanwhile. By the model, that raises the opacity at the middle of a window's side edge from 0.36 to 0.59. Shadows of columns that end up off-screen also reached into the gap at the screen's edge until the slide ended. The model's constants are unchanged, since adjusting them needs measurements.
- **Clicks on covered previews.** The overlay isn't click-through, so `WindowFromPoint` finds it. Checking only the release isn't enough: a click that closes the covering window can do so before the WM handles the release. So the WM now also listens for left presses. As a side effect, `PressedButtons` finally has the left button, and `focus_follows_cursor` ignores mouse moves during drags (the check existed, but presses were never listened for).

## Open problems

- Whether the shadow model fits other apps and unfocused windows is not known.
- Peek previews next to another monitor have no shadow, so a slide ending in one still loses it at the end.

## For the user to check

The installed 0.1.19 has all five fixes, so checks 1, 2 and 4 need no build. Check 5 needs a build of its branch. Merge the `idea/*` branches that work into `feat/scrolling-layout` and push, then delete `try/five-fixes`.

1. **Dialog focus** (`idea/focus-modal-dialog`): in Dolphin, open Settings, then a controller's Configure window. Open and close a browser window on the same workspace. The Configure window should get focus without a flicker, and the log should have one "Focus target is disabled, focusing its dialog." line instead of several "Setting focus to window" lines. Then move focus away and back with the keyboard; it should land on the dialog directly.
2. **Shadows** (`idea/preview-shadows`): with three or more columns, scroll back and forth. Shadows shouldn't darken when a slide starts or ends, including at the screen's left and right edges.
3. **Shadow measurements**, if shadows still look different mid-slide. On `idea/preview-shadows`:
   1. Set the desktop background to solid white. Turn off night light and HDR.
   2. On an empty workspace, open one app, make it floating (`win+ctrl+escape` by default) and small enough to have at least 100 white pixels on all sides.
   3. In a terminal on another workspace or monitor, run the following, then switch to the app and keep the cursor over it. It measures 5 seconds after the test starts, so run it once beforehand to have it built.

      ```powershell
      $env:MEASURE_WINDOW_SHADOW = 1
      cargo test -p wm-platform --features test_utils measure_shadow_under_cursor
      ```

   4. Note the "Best factor for the model's opacity" and the table. Results with an `INVALID` line for a side don't count.
   5. Repeat with the app unfocused (click the desktop first), and with a few other apps. `focused=` in the output shows which case was measured.

   Factors near 1.00 mean that the model fits. If focused and unfocused windows differ, the model needs separate constants for each.
4. **Column widths** (`idea/fix-column-size-percent`): `glazewm-scrolling command size --width 50%` on two neighbouring columns; both should fit on screen.
5. **Clicks on peek previews** (`idea/fix-covered-preview-click`), with `peek_mode: 'preview'` and a column peeking at a screen edge:
   1. Click the peeking part: its column should scroll into view, as before.
   2. Put a floating window over the peeking part and click the floating window there: focus should stay on it.
   3. Select text in a window and release the button over the peeking part: nothing should scroll.
   4. With `focus_follows_cursor: true`, drag a text selection out over another window: focus should stay. After releasing, it should follow the cursor again.

## How to resume

1. `git branch --list 'idea/*'`, then `git log --oneline feat/scrolling-layout..<branch>`.
2. Before committing on a branch: `cargo fmt --check`, `cargo clippy --all-targets --all-features -- -D warnings`, `cargo test --workspace`. Don't run tests with `--all-features`: `ui_access` makes the test executable require elevation.
3. The `wm-platform` test harness runs `#[ignore]`d tests too, so gate manual tests differently (see `window_shadow/measure.rs`).
