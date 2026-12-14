use tokio::sync::mpsc;

use crate::{platform_impl, Dispatcher, Keybinding, Rect};

/// An entry that can be picked in a [`CommandPalette`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PaletteItem {
  pub title: String,

  /// Keyboard shortcuts of the item, each as a list of key labels (e.g.
  /// `["Win", "Shift", "F"]`).
  pub shortcuts: Vec<Vec<String>>,

  /// Whether the user can change the item's keybindings.
  pub is_rebindable: bool,
}

/// An item that matches the current search query.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PaletteMatch {
  /// Index of the item in [`PaletteRequest::items`].
  pub item_index: usize,

  /// Indices of the title's characters to highlight, in ascending order.
  pub highlighted_chars: Vec<usize>,

  /// Indices of the shortcuts in [`PaletteItem::shortcuts`] to highlight.
  pub highlighted_shortcuts: Vec<usize>,
}

/// Finds the items matching a search query, best match first.
pub type PaletteFilter = Box<dyn Fn(&str) -> Vec<PaletteMatch> + Send>;

/// Whether a keybinding can be assigned to an item.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum KeybindingCheck {
  Available,

  /// Another item has the keybinding, given by its title. It can be
  /// reassigned.
  UsedBy(String),

  /// The keybinding can't be used, for the given reason.
  Invalid(String),
}

/// Checks whether a keybinding can be assigned to the item at an index.
pub type KeybindingChecker =
  Box<dyn Fn(usize, &Keybinding) -> KeybindingCheck + Send>;

/// Items of a [`CommandPalette`].
///
/// The functions are called on the event loop thread in response to key
/// presses, so they must be fast.
pub struct PaletteContent {
  pub items: Vec<PaletteItem>,
  pub filter: PaletteFilter,
  pub check_keybinding: KeybindingChecker,
}

/// Request to open a [`CommandPalette`].
pub struct PaletteRequest {
  pub content: PaletteContent,

  /// Text shown while the query is empty.
  pub placeholder: String,

  /// Area of the display to open the palette on.
  pub display_rect: Rect,

  /// DPI scale factor of the display (e.g. `1.5` at 150%).
  pub scale_factor: f32,
}

/// A change that the user made to the keybindings of an item.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RebindAction {
  /// Replace all keybindings with this one.
  Replace(Keybinding),

  /// Add this keybinding to the existing ones.
  Add(Keybinding),

  /// Remove all keybindings.
  Remove,
}

/// Notification from a [`CommandPalette`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PaletteEvent {
  /// The palette was closed.
  Closed {
    /// Index of the item that was picked, or `None` if the palette was
    /// dismissed.
    picked_item: Option<usize>,
  },

  /// The keybindings of an item should be changed. The palette stays
  /// open, and waits for a call to [`CommandPalette::update`].
  Rebind {
    item_index: usize,
    action: RebindAction,
  },
}

/// A search box with a list of items to pick from, shown on top of all
/// other windows.
///
/// The palette takes focus when it opens:
/// - When dismissed (e.g. with Escape), it returns focus to the previously
///   focused window. If it's dismissed because another window took focus,
///   focus is left as is.
/// - When an item is picked, it stays visible and focused until another
///   window is focused or [`CommandPalette::hide`] is called. This lets
///   the caller decide what to focus, without focus first going elsewhere.
///
/// The user can record a new keybinding for an item. Key presses then
/// don't trigger the keybindings of a `KeybindingListener`, nor shortcuts
/// of the OS.
///
/// # Platform-specific
///
/// - **macOS**: Not supported; [`CommandPalette::new`] returns an error.
pub struct CommandPalette {
  inner: platform_impl::CommandPalette,
}

impl CommandPalette {
  /// Creates a hidden palette and the receiver of its notifications. Every
  /// call to [`CommandPalette::show`] that succeeds is followed by exactly
  /// one [`PaletteEvent::Closed`].
  ///
  /// Only one palette can exist at a time.
  pub fn new(
    dispatcher: &Dispatcher,
  ) -> crate::Result<(Self, mpsc::UnboundedReceiver<PaletteEvent>)> {
    let (event_tx, event_rx) = mpsc::unbounded_channel();

    Ok((
      Self {
        inner: platform_impl::CommandPalette::new(event_tx, dispatcher)?,
      },
      event_rx,
    ))
  }

  /// Opens the palette and focuses it.
  ///
  /// Must not be called while the palette is open, i.e. before the
  /// [`PaletteEvent::Closed`] notification of the previous call is
  /// received.
  pub fn show(&self, request: PaletteRequest) -> crate::Result<()> {
    self.inner.show(request)
  }

  /// Updates the items after a [`PaletteEvent::Rebind`], without changing
  /// their order. Has no effect if the palette has been closed since.
  ///
  /// `message` is shown to the user, and describes either success or why
  /// the change failed.
  pub fn update(
    &self,
    content: PaletteContent,
    message: Result<String, String>,
  ) -> crate::Result<()> {
    self.inner.update(content, message)
  }

  /// Hides the palette after an item was picked. Has no effect if the
  /// palette is open.
  pub fn hide(&self) -> crate::Result<()> {
    self.inner.hide()
  }
}

/// Selection and scroll position within a list that shows a limited number
/// of rows (platform-independent).
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct PaletteList {
  /// Total number of rows.
  len: usize,

  /// Maximum number of rows shown at once.
  max_visible: usize,

  selected: usize,

  /// Index of the first visible row.
  first_visible: usize,
}

// LINT: Only used by the Windows implementation.
#[cfg_attr(target_os = "macos", allow(dead_code))]
impl PaletteList {
  /// Creates a list with the first row selected.
  pub fn new(len: usize, max_visible: usize) -> Self {
    Self {
      len,
      max_visible: max_visible.max(1),
      ..Self::default()
    }
  }

  /// Changes the number of rows, keeping the selection and scroll position
  /// where possible.
  pub fn resize(&mut self, len: usize) {
    self.len = len;
    self.first_visible =
      self.first_visible.min(len.saturating_sub(self.max_visible));
    self.select(self.selected.min(len.saturating_sub(1)));
  }

  /// Total number of rows.
  pub fn len(&self) -> usize {
    self.len
  }

  /// Index of the selected row, or `None` if the list is empty.
  pub fn selected(&self) -> Option<usize> {
    (self.len > 0).then_some(self.selected)
  }

  /// Indices of the rows that are currently visible.
  pub fn visible(&self) -> std::ops::Range<usize> {
    self.first_visible
      ..(self.first_visible + self.max_visible).min(self.len)
  }

  /// Selects a row, scrolling it into view. Ignored if out of range.
  pub fn select(&mut self, index: usize) {
    if index >= self.len {
      return;
    }

    self.selected = index;
    self.first_visible = self
      .first_visible
      .clamp((index + 1).saturating_sub(self.max_visible), index);
  }

  /// Selects the next row, or the first row if at the end.
  pub fn select_next(&mut self) {
    self.select(if self.selected + 1 < self.len {
      self.selected + 1
    } else {
      0
    });
  }

  /// Selects the previous row, or the last row if at the start.
  pub fn select_previous(&mut self) {
    self.select(
      self
        .selected
        .checked_sub(1)
        .unwrap_or(self.len.saturating_sub(1)),
    );
  }

  /// Moves the selection one page down, stopping at the last row.
  pub fn select_next_page(&mut self) {
    self.select(
      (self.selected + self.max_visible).min(self.len.saturating_sub(1)),
    );
  }

  /// Moves the selection one page up, stopping at the first row.
  pub fn select_previous_page(&mut self) {
    self.select(self.selected.saturating_sub(self.max_visible));
  }

  /// Scrolls by a number of rows (negative is up), without changing the
  /// selection.
  pub fn scroll(&mut self, rows: i32) {
    let distance = rows.unsigned_abs() as usize;

    self.first_visible = if rows < 0 {
      self.first_visible.saturating_sub(distance)
    } else {
      (self.first_visible + distance)
        .min(self.len.saturating_sub(self.max_visible))
    };
  }
}

/// Finds the start of the word before the cursor, for deleting it with
/// Ctrl+Backspace. `cursor` is an index into `text`.
// LINT: Only used by the Windows implementation.
#[cfg_attr(target_os = "macos", allow(dead_code))]
pub(crate) fn previous_word_start(text: &[u16], cursor: usize) -> usize {
  let is_space = |unit: &u16| *unit == u16::from(b' ');
  let before_cursor = &text[..cursor.min(text.len())];

  let word_end = before_cursor
    .iter()
    .rposition(|unit| !is_space(unit))
    .map_or(0, |index| index + 1);

  before_cursor[..word_end]
    .iter()
    .rposition(is_space)
    .map_or(0, |index| index + 1)
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn selection_wraps_around_and_scrolls_into_view() {
    let mut list = PaletteList::new(5, 3);
    assert_eq!(list.selected(), Some(0));

    list.select_previous();
    assert_eq!(list.selected(), Some(4));
    assert_eq!(list.visible(), 2..5);

    list.select_next();
    assert_eq!(list.selected(), Some(0));
    assert_eq!(list.visible(), 0..3);
  }

  #[test]
  fn paging_stops_at_ends() {
    let mut list = PaletteList::new(5, 3);

    list.select_next_page();
    assert_eq!(list.selected(), Some(3));
    list.select_next_page();
    assert_eq!(list.selected(), Some(4));
    list.select_previous_page();
    list.select_previous_page();
    assert_eq!(list.selected(), Some(0));
  }

  #[test]
  fn scrolling_keeps_selection_and_stays_in_range() {
    let mut list = PaletteList::new(5, 3);

    list.scroll(10);
    assert_eq!(list.visible(), 2..5);
    assert_eq!(list.selected(), Some(0));

    list.scroll(-10);
    assert_eq!(list.visible(), 0..3);
  }

  #[test]
  fn empty_list_has_no_selection() {
    let mut list = PaletteList::new(0, 3);

    list.select_next();
    list.select_previous();
    list.select_next_page();
    list.scroll(3);

    assert_eq!(list.selected(), None);
    assert_eq!(list.visible(), 0..0);
  }

  #[test]
  fn resizing_keeps_position_in_range() {
    let mut list = PaletteList::new(10, 3);
    list.select(6);
    let visible = list.visible();

    list.resize(9);
    assert_eq!((list.selected(), list.visible()), (Some(6), visible));

    list.resize(2);
    assert_eq!((list.selected(), list.visible()), (Some(1), 0..2));
  }

  #[test]
  fn previous_word_start_skips_trailing_spaces() {
    let text = "focus  left ".encode_utf16().collect::<Vec<_>>();

    assert_eq!(previous_word_start(&text, 12), 7);
    assert_eq!(previous_word_start(&text, 9), 7);
    assert_eq!(previous_word_start(&text, 7), 0);
    assert_eq!(previous_word_start(&text, 0), 0);
  }
}
