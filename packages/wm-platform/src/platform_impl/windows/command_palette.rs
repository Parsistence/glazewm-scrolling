use std::{cell::RefCell, sync::OnceLock};

use tokio::sync::mpsc;
use windows::{
  core::{w, PCWSTR},
  Win32::{
    Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
    Graphics::{
      Dwm::{
        DwmSetWindowAttribute, DWMWA_BORDER_COLOR,
        DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
      },
      Gdi::{
        BeginPaint, CreateFontW, CreateSolidBrush, DeleteObject, EndPaint,
        GetDC, InvalidateRect, ReleaseDC, SelectObject, SetBkColor,
        SetBkMode, SetTextColor, TextOutW, CLEARTYPE_QUALITY,
        CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET, DEFAULT_PITCH, FF_DONTCARE,
        FW_NORMAL, HDC, HGDIOBJ, OUT_DEFAULT_PRECIS, PAINTSTRUCT,
        TRANSPARENT,
      },
    },
    System::LibraryLoader::GetModuleHandleW,
    UI::{
      Controls::{EM_GETSEL, EM_REPLACESEL, EM_SETMARGINS, EM_SETSEL},
      Input::KeyboardAndMouse::{
        GetAsyncKeyState, GetKeyState, SetFocus, VIRTUAL_KEY, VK_A,
        VK_BACK, VK_CONTROL, VK_DOWN, VK_ESCAPE, VK_F2, VK_MENU, VK_NEXT,
        VK_PRIOR, VK_RETURN, VK_SHIFT, VK_UP,
      },
      WindowsAndMessaging::{
        CallWindowProcW, CreateWindowExW, DefWindowProcW, DestroyWindow,
        GetClientRect, GetCursorPos, GetForegroundWindow,
        GetWindowLongPtrW, GetWindowRect, GetWindowTextLengthW,
        GetWindowTextW, HideCaret, LoadCursorW, RegisterClassW,
        SendMessageW, SetForegroundWindow, SetWindowLongPtrW,
        SetWindowPos, SetWindowTextW, ShowCaret, ShowWindow,
        EC_LEFTMARGIN, EC_RIGHTMARGIN, EN_CHANGE, ES_AUTOHSCROLL,
        GWLP_WNDPROC, HWND_TOPMOST, IDC_ARROW, SC_KEYMENU, SWP_NOACTIVATE,
        SWP_NOMOVE, SWP_NOZORDER, SWP_SHOWWINDOW, SW_HIDE, WA_INACTIVE,
        WHEEL_DELTA, WINDOW_EX_STYLE, WINDOW_STYLE, WM_ACTIVATE, WM_CHAR,
        WM_CLOSE, WM_COMMAND, WM_CTLCOLOREDIT, WM_ERASEBKGND, WM_KEYDOWN,
        WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_PAINT, WM_SETFOCUS,
        WM_SETFONT, WM_SYSCOMMAND, WNDCLASSW, WNDPROC, WS_CHILD,
        WS_CLIPCHILDREN, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
        WS_VISIBLE,
      },
    },
  },
};

use super::{
  command_palette_renderer::{
    layout, PaletteRenderer, PaletteTheme, PaletteView,
  },
  KeyEvent, NativeWindow,
};
use crate::{
  previous_word_start, Color, Dispatcher, Key, PaletteContent,
  PaletteEvent, PaletteList, PaletteMatch, PaletteRecording,
  PaletteRequest, RecordingMode, RecordingOutcome, Rect,
};

/// Window class name of the palette window.
const PALETTE_CLASS_NAME: PCWSTR = w!("GlazeWMCommandPalette");

/// Number of rows scrolled per notch of the mouse wheel.
const ROWS_PER_WHEEL_NOTCH: i32 = 3;

thread_local! {
  /// State of the palette window, which lives on the event loop thread.
  ///
  /// Many Win32 calls synchronously send messages back to the window
  /// procedures in this file, which access this state. It must therefore
  /// not be borrowed while making such calls (see [`with_state`]).
  static STATE: RefCell<Option<PaletteState>> = const { RefCell::new(None) };
}

/// Platform-specific implementation of [`CommandPalette`].
pub(crate) struct CommandPalette {
  dispatcher: Dispatcher,
}

impl CommandPalette {
  /// Implements [`CommandPalette::new`].
  pub(crate) fn new(
    event_tx: mpsc::UnboundedSender<PaletteEvent>,
    dispatcher: &Dispatcher,
  ) -> crate::Result<Self> {
    // Windows must be created on the event loop thread, since that's the
    // thread that pumps their messages.
    dispatcher.dispatch_sync(move || create_palette(event_tx))??;

    Ok(Self {
      dispatcher: dispatcher.clone(),
    })
  }

  /// Implements [`CommandPalette::show`].
  pub(crate) fn show(&self, request: PaletteRequest) -> crate::Result<()> {
    self.dispatcher.dispatch_sync(move || show(request))?
  }

  /// Implements [`CommandPalette::update`].
  pub(crate) fn update(
    &self,
    content: PaletteContent,
    message: Result<String, String>,
  ) -> crate::Result<()> {
    self
      .dispatcher
      .dispatch_sync(move || update_content(content, message))
  }

  /// Implements [`CommandPalette::hide`].
  pub(crate) fn hide(&self) -> crate::Result<()> {
    self.dispatcher.dispatch_sync(|| {
      let window = with_state(|state| {
        state.session.is_none().then_some(state.window)
      })
      .flatten();

      if let Some(window) = window {
        // SAFETY: The window is owned by this thread.
        unsafe { ShowWindow(window, SW_HIDE) };
      }
    })
  }
}

impl Drop for CommandPalette {
  fn drop(&mut self) {
    // Dispatched asynchronously to avoid blocking (e.g. during shutdown).
    // If the event loop has already stopped, the window is destroyed with
    // the process.
    let _ = self.dispatcher.dispatch_async(|| {
      if let Some(window) = with_state(|state| state.window) {
        // SAFETY: The window was created on this thread.
        let _ = unsafe { DestroyWindow(window) };
      }

      // Dropped after destroying the window, which uses the state.
      drop(STATE.with(RefCell::take));
    });
  }
}

/// State of the palette window.
struct PaletteState {
  window: HWND,

  /// Child edit control for the search query.
  edit: HWND,

  /// Original window procedure of the edit control.
  edit_proc: WNDPROC,

  renderer: PaletteRenderer,
  appearance: Appearance,
  event_tx: mpsc::UnboundedSender<PaletteEvent>,

  /// Present while the palette is open. Absent while it's hidden, and
  /// after an item was picked.
  session: Option<Session>,

  /// Key that was handled by a recording and is still being held. Its
  /// repeated presses are ignored, so that e.g. the Enter that saves a
  /// keybinding doesn't go on to pick the item.
  held_key: Option<Key>,
}

/// Look of the palette, which depends on the display that it's opened on
/// and on the system theme.
struct Appearance {
  theme: PaletteTheme,
  scale_factor: f32,
  placeholder: Vec<u16>,

  /// Font of the search query.
  font: GdiObject,

  /// Brush for the background of the edit control.
  background_brush: GdiObject,
}

impl Appearance {
  /// Creates the look for a display with the given scale factor.
  fn new(scale_factor: f32, placeholder: &str) -> Self {
    let theme = PaletteTheme::from_system();

    // SAFETY: Has no preconditions. A negative height selects the font by
    // character height, as DirectWrite does.
    let font = unsafe {
      CreateFontW(
        -to_px(layout::QUERY_FONT_SIZE, scale_factor),
        0,
        0,
        0,
        FW_NORMAL.0.cast_signed(),
        0,
        0,
        0,
        u32::from(DEFAULT_CHARSET.0),
        u32::from(OUT_DEFAULT_PRECIS.0),
        u32::from(CLIP_DEFAULT_PRECIS.0),
        u32::from(CLEARTYPE_QUALITY.0),
        u32::from(DEFAULT_PITCH.0 | FF_DONTCARE.0),
        layout::FONT_FAMILY,
      )
    };

    // SAFETY: Has no preconditions.
    let background_brush =
      unsafe { CreateSolidBrush(to_colorref(&theme.background)) };

    Self {
      theme,
      scale_factor,
      placeholder: placeholder.encode_utf16().collect(),
      font: GdiObject(HGDIOBJ(font.0)),
      background_brush: GdiObject(HGDIOBJ(background_brush.0)),
    }
  }
}

/// A GDI object that's deleted on drop.
struct GdiObject(HGDIOBJ);

impl Drop for GdiObject {
  fn drop(&mut self) {
    // SAFETY: The object is owned by this instance.
    unsafe { DeleteObject(self.0) };
  }
}

/// State of the palette while it's open.
struct Session {
  content: PaletteContent,
  matches: Vec<PaletteMatch>,
  list: PaletteList,

  /// Maximum number of rows that fit on the display.
  max_rows: usize,

  /// Present while recording a new keybinding.
  recording: Option<PaletteRecording>,

  /// Result of the last change to keybindings.
  message: Option<Result<String, String>>,

  /// Window that had focus before the palette was opened.
  previous_window: HWND,

  /// Last known cursor position. Used to ignore the mouse move messages
  /// that are sent when the palette appears or changes below a cursor
  /// that doesn't move.
  cursor_position: POINT,

  /// Mouse wheel movement that hasn't amounted to a full row yet.
  wheel_remainder: i32,
}

impl Session {
  /// Gets the index of the item in the selected row.
  fn selected_item(&self) -> Option<usize> {
    let matched = self.matches.get(self.list.selected()?)?;
    Some(matched.item_index)
  }
}

/// Runs a function with the palette's state.
///
/// The function must not make Win32 calls that send messages to the
/// palette's windows, since handling those requires the state as well.
///
/// Returns `None` if there's no palette, or its state is already in use.
fn with_state<R>(f: impl FnOnce(&mut PaletteState) -> R) -> Option<R> {
  STATE.with(|state| state.try_borrow_mut().ok()?.as_mut().map(f))
}

/// Runs a function with the open palette's session, as with
/// [`with_state`].
///
/// Returns `None` if the palette isn't open.
fn with_session<R>(f: impl FnOnce(&mut Session) -> R) -> Option<R> {
  with_state(|state| state.session.as_mut().map(f)).flatten()
}

/// Converts device-independent pixels to physical pixels.
#[allow(clippy::cast_possible_truncation)]
fn to_px(dips: f32, scale_factor: f32) -> i32 {
  (dips * scale_factor).round() as i32
}

/// Converts physical pixels to device-independent pixels.
#[allow(clippy::cast_precision_loss)]
fn to_dips(px: i32, scale_factor: f32) -> f32 {
  px as f32 / scale_factor
}

/// Converts a color for use with GDI and DWM.
fn to_colorref(color: &Color) -> COLORREF {
  COLORREF(color.to_bgr())
}

/// Gets the low-order word of a message parameter.
#[allow(clippy::cast_possible_truncation)]
fn low_word(value: usize) -> u16 {
  value as u16
}

/// Gets the high-order word of a message parameter.
#[allow(clippy::cast_possible_truncation)]
fn high_word(value: usize) -> u16 {
  (value >> 16) as u16
}

/// Gets the point packed into the `LPARAM` of a mouse message.
fn point_from_lparam(lparam: LPARAM) -> POINT {
  let value = lparam.0.cast_unsigned();

  POINT {
    x: i32::from(low_word(value).cast_signed()),
    y: i32::from(high_word(value).cast_signed()),
  }
}

/// Gets the size of a value as a `u32`, as expected by Win32 functions.
#[allow(clippy::cast_possible_truncation)]
fn size_of_u32<T>(value: &T) -> u32 {
  std::mem::size_of_val(value) as u32
}

/// Creates the palette's windows and stores its state.
///
/// Must be called on the event loop thread.
fn create_palette(
  event_tx: mpsc::UnboundedSender<PaletteEvent>,
) -> crate::Result<()> {
  if STATE.with(|state| state.borrow().is_some()) {
    return Err(crate::Error::Platform(
      "Only one command palette can exist at a time.".to_string(),
    ));
  }

  register_palette_class()?;

  let renderer = PaletteRenderer::new()?;
  let (window, edit) = create_windows()?;

  // SAFETY: The edit control was created on this thread. Its original
  // window procedure is stored, and `edit_proc` forwards messages to it.
  let original_proc = unsafe {
    let original_proc = GetWindowLongPtrW(edit, GWLP_WNDPROC);
    std::mem::transmute::<isize, WNDPROC>(original_proc)
  };

  STATE.with(|state| {
    *state.borrow_mut() = Some(PaletteState {
      window,
      edit,
      edit_proc: original_proc,
      renderer,
      appearance: Appearance::new(1.0, ""),
      event_tx,
      session: None,
      held_key: None,
    });
  });

  // SAFETY: `edit_proc` is a valid window procedure.
  unsafe {
    SetWindowLongPtrW(edit, GWLP_WNDPROC, edit_proc as *const () as isize);
  }

  Ok(())
}

/// Registers the window class of the palette, once per process.
///
/// Must be called on the event loop thread.
fn register_palette_class() -> crate::Result<()> {
  static REGISTERED: OnceLock<bool> = OnceLock::new();

  let is_registered = *REGISTERED.get_or_init(|| {
    // SAFETY: Registers a class with a valid static window procedure.
    unsafe {
      let Ok(instance) = GetModuleHandleW(None) else {
        return false;
      };

      let class = WNDCLASSW {
        lpfnWndProc: Some(palette_proc),
        hInstance: instance.into(),
        lpszClassName: PALETTE_CLASS_NAME,
        hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
        ..Default::default()
      };

      RegisterClassW(&raw const class) != 0
    }
  });

  if is_registered {
    Ok(())
  } else {
    Err(crate::Error::Platform(
      "Failed to register command palette class.".to_string(),
    ))
  }
}

/// Creates the hidden palette window and its edit control.
///
/// Must be called on the event loop thread.
fn create_windows() -> crate::Result<(HWND, HWND)> {
  // SAFETY: The palette class is registered by `register_palette_class`,
  // and `EDIT` is predefined by the OS.
  unsafe {
    let instance = GetModuleHandleW(None)?;

    let window = CreateWindowExW(
      WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
      PALETTE_CLASS_NAME,
      w!("Command palette"),
      WS_POPUP | WS_CLIPCHILDREN,
      0,
      0,
      0,
      0,
      None,
      None,
      instance,
      None,
    );

    if window.0 == 0 {
      return Err(windows::core::Error::from_win32().into());
    }

    // Round the corners, which also gives the window a shadow. Not
    // supported on Windows 10, where the corners stay square.
    let _ = DwmSetWindowAttribute(
      window,
      DWMWA_WINDOW_CORNER_PREFERENCE,
      std::ptr::from_ref(&DWMWCP_ROUND).cast(),
      size_of_u32(&DWMWCP_ROUND),
    );

    let edit = CreateWindowExW(
      WINDOW_EX_STYLE::default(),
      w!("EDIT"),
      PCWSTR::null(),
      WS_CHILD | WS_VISIBLE | WINDOW_STYLE(ES_AUTOHSCROLL.cast_unsigned()),
      0,
      0,
      0,
      0,
      window,
      None,
      instance,
      None,
    );

    if edit.0 == 0 {
      let err = windows::core::Error::from_win32();
      let _ = DestroyWindow(window);
      return Err(err.into());
    }

    Ok((window, edit))
  }
}

/// Opens the palette.
///
/// Must be called on the event loop thread.
fn show(request: PaletteRequest) -> crate::Result<()> {
  let PaletteRequest {
    content,
    placeholder,
    display_rect,
    scale_factor,
  } = request;

  let appearance = Appearance::new(scale_factor, &placeholder);
  let font = appearance.font.0;
  let border_color = to_colorref(&appearance.theme.border);

  // Keep the previous appearance until the edit control stops using its
  // font.
  let (window, edit, previous_appearance) = with_state(|state| {
    (
      state.window,
      state.edit,
      std::mem::replace(&mut state.appearance, appearance),
    )
  })
  .ok_or_else(|| {
    crate::Error::Platform("Command palette doesn't exist.".to_string())
  })?;

  let window_rect = search_box_rect(&display_rect, scale_factor);
  let edit_rect = edit_rect(window_rect.width(), scale_factor);
  let max_rows = layout::max_rows(to_dips(
    display_rect.bottom - window_rect.top,
    scale_factor,
  ));

  // Prepare the windows while there's no session, so that resetting the
  // query isn't treated as a change by the user.
  //
  // SAFETY: Both windows are owned by this thread, and the attribute value
  // is a valid `COLORREF`.
  let (previous_window, cursor_position) = unsafe {
    SendMessageW(
      edit,
      WM_SETFONT,
      WPARAM(font.0.cast_unsigned()),
      LPARAM(1),
    );
    drop(previous_appearance);

    // Remove the margins that the edit control adds when its font is set,
    // so that the query is aligned with the titles in the list.
    SendMessageW(
      edit,
      EM_SETMARGINS,
      WPARAM((EC_LEFTMARGIN | EC_RIGHTMARGIN) as usize),
      LPARAM(0),
    );

    SetWindowTextW(edit, PCWSTR::null())?;
    SetWindowPos(
      edit,
      None,
      edit_rect.x(),
      edit_rect.y(),
      edit_rect.width(),
      edit_rect.height(),
      SWP_NOACTIVATE | SWP_NOZORDER,
    )?;

    // Not supported on Windows 10.
    let _ = DwmSetWindowAttribute(
      window,
      DWMWA_BORDER_COLOR,
      std::ptr::from_ref(&border_color).cast(),
      size_of_u32(&border_color),
    );

    let mut cursor_position = POINT::default();
    let _ = GetCursorPos(&raw mut cursor_position);
    (GetForegroundWindow(), cursor_position)
  };

  let matches = (content.filter)("");
  let list = PaletteList::new(matches.len(), max_rows);
  let height = window_height(&list, scale_factor);

  with_state(|state| {
    state.session = Some(Session {
      content,
      matches,
      list,
      max_rows,
      recording: None,
      message: None,
      previous_window,
      cursor_position,
      wheel_remainder: 0,
    });
  });

  // SAFETY: The window is owned by this thread.
  let result = unsafe {
    InvalidateRect(window, None, false);
    SetWindowPos(
      window,
      HWND_TOPMOST,
      window_rect.x(),
      window_rect.y(),
      window_rect.width(),
      height,
      SWP_NOACTIVATE | SWP_SHOWWINDOW,
    )
  }
  .map_err(crate::Error::from)
  .and_then(|()| NativeWindow::new(window.0).focus());

  // Without focus, the palette can't be used nor dismissed by the user.
  if result.is_err() {
    with_state(|state| state.session = None);

    // SAFETY: The window is owned by this thread.
    unsafe { ShowWindow(window, SW_HIDE) };
  }

  result
}

/// Gets the position of the search box (i.e. the palette without its list)
/// on a display, in screen coordinates.
fn search_box_rect(display_rect: &Rect, scale_factor: f32) -> Rect {
  let width = to_px(layout::WIDTH, scale_factor)
    .min(display_rect.width() - 2 * to_px(layout::MARGIN, scale_factor))
    .max(0);

  Rect::from_xy(
    display_rect.x() + (display_rect.width() - width) / 2,
    display_rect.y() + display_rect.height() / layout::TOP_DIVISOR,
    width,
    to_px(layout::QUERY_HEIGHT, scale_factor),
  )
}

/// Gets the position of the edit control within the palette.
fn edit_rect(window_width: i32, scale_factor: f32) -> Rect {
  let padding = to_px(layout::PADDING, scale_factor);
  let height = to_px(layout::QUERY_LINE_HEIGHT, scale_factor);

  Rect::from_xy(
    padding,
    (to_px(layout::QUERY_HEIGHT, scale_factor) - height) / 2,
    (window_width - 2 * padding).max(0),
    height,
  )
}

/// Gets the height that the palette needs to show its list.
fn window_height(list: &PaletteList, scale_factor: f32) -> i32 {
  to_px(layout::window_height(list.visible().len()), scale_factor)
}

/// Replaces the content after a change to keybindings.
fn update_content(
  content: PaletteContent,
  message: Result<String, String>,
) {
  let is_open = with_session(|session| {
    session.content = content;
    session.recording = None;
    session.message = Some(message);
  })
  .is_some();

  if is_open {
    update_matches(true);
  }
}

/// Updates the list to match the search query.
///
/// `keep_selection` is whether to keep the same item selected, rather than
/// selecting the best match.
fn update_matches(keep_selection: bool) {
  let Some(edit) = with_state(|state| state.edit) else {
    return;
  };

  let query = String::from_utf16_lossy(&edit_text(edit));

  let resized = with_state(|state| {
    let session = state.session.as_mut()?;
    let selected_item = session.selected_item().filter(|_| keep_selection);

    session.matches = (session.content.filter)(&query);

    let selected_index = selected_item.and_then(|item_index| {
      session
        .matches
        .iter()
        .position(|matched| matched.item_index == item_index)
    });

    if let Some(index) = selected_index {
      session.list.resize(session.matches.len());
      session.list.select(index);
    } else {
      session.list =
        PaletteList::new(session.matches.len(), session.max_rows);
    }

    Some((
      state.window,
      window_height(&session.list, state.appearance.scale_factor),
    ))
  })
  .flatten();

  let Some((window, height)) = resized else {
    return;
  };

  let mut rect = RECT::default();

  // SAFETY: Both windows are owned by this thread, and `rect` is valid for
  // writes.
  unsafe {
    if GetWindowRect(window, &raw mut rect).is_ok() {
      let _ = SetWindowPos(
        window,
        None,
        0,
        0,
        rect.right - rect.left,
        height,
        SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOZORDER,
      );
    }

    InvalidateRect(window, None, false);

    // The edit control only redraws the text that changed, which leaves
    // parts of the placeholder behind.
    InvalidateRect(edit, None, true);
  }
}

/// Updates the list's selection or scroll position, and redraws it.
fn update_list(f: impl FnOnce(&mut PaletteList)) {
  with_session(|session| f(&mut session.list));
  redraw();
}

/// Queues a redraw of the palette, excluding the edit control.
fn redraw() {
  if let Some(window) = with_state(|state| state.window) {
    // SAFETY: The window is owned by this thread.
    unsafe { InvalidateRect(window, None, false) };
  }
}

/// Starts recording a new keybinding for the selected item.
fn start_recording(mode: RecordingMode) {
  // SAFETY: Has no preconditions.
  let is_f2_down = unsafe { GetAsyncKeyState(i32::from(VK_F2.0)) } < 0;

  with_state(|state| {
    let session = state.session.as_mut()?;
    let item_index = session.selected_item()?;

    if session.content.items.get(item_index)?.is_rebindable {
      session.recording = Some(PaletteRecording::new(item_index, mode));

      // Don't record the key that started the recording.
      state.held_key = is_f2_down.then_some(Key::F2);
    } else {
      session.message =
        Some(Err("This command can't have a keybinding.".to_string()));
    }

    Some(())
  });

  redraw();
}

/// Stops recording a new keybinding.
fn cancel_recording() {
  with_session(|session| session.recording = None);
  redraw();
}

/// Whether a new keybinding is being recorded.
fn is_recording() -> bool {
  with_session(|session| session.recording.is_some()).unwrap_or(false)
}

/// What the palette did with a key event from the keyboard hook.
pub(super) enum RecordedKey {
  /// The palette isn't recording, so the event should be handled as
  /// usual.
  Ignored,

  /// The event was handled by the palette, and shouldn't be seen by other
  /// applications.
  Intercepted,

  /// The event is for a modifier (or the release of a key). Other
  /// applications should still see it, but it shouldn't trigger
  /// keybindings.
  Modifier,
}

/// Records a key event from the keyboard hook, if the palette is recording
/// a new keybinding.
///
/// Must be called on the event loop thread.
pub(super) fn record_key(event: &KeyEvent) -> RecordedKey {
  let result = with_state(|state| {
    if !event.is_keypress {
      if state.held_key == Some(event.key) {
        state.held_key = None;
      }
    } else if state.held_key == Some(event.key) {
      return RecordedKey::Intercepted;
    }

    let Some(session) = &mut state.session else {
      return RecordedKey::Ignored;
    };
    let Some(recording) = &mut session.recording else {
      return RecordedKey::Ignored;
    };

    if !event.is_keypress || event.key.modifier().is_some() {
      return RecordedKey::Modifier;
    }

    state.held_key = Some(event.key);

    let modifiers = [Key::Win, Key::Ctrl, Key::Alt, Key::Shift]
      .into_iter()
      .filter(|modifier| event.is_key_down(*modifier))
      .collect::<Vec<_>>();

    let item_index = recording.item_index;
    let outcome =
      recording.handle_key(event.key, &modifiers, |keybinding| {
        (session.content.check_keybinding)(item_index, keybinding)
      });

    match outcome {
      RecordingOutcome::Continue => {}
      RecordingOutcome::Cancel => session.recording = None,
      RecordingOutcome::Save(action) => {
        let _ = state
          .event_tx
          .send(PaletteEvent::Rebind { item_index, action });
      }
    }

    RecordedKey::Intercepted
  })
  .unwrap_or(RecordedKey::Ignored);

  if matches!(result, RecordedKey::Intercepted) {
    redraw();
  }

  result
}

/// Closes the palette by picking the selected item. Has no effect if no
/// items match the query.
///
/// The window stays visible (see [`crate::CommandPalette`]).
fn pick_selected() {
  with_state(|state| {
    let picked_item =
      state.session.as_ref().and_then(Session::selected_item);

    if picked_item.is_some() {
      state.session = None;
      let _ = state.event_tx.send(PaletteEvent::Closed { picked_item });
    }
  });
}

/// Closes the palette without picking an item.
///
/// `restore_focus` is whether to return focus to the previously focused
/// window.
fn dismiss(restore_focus: bool) {
  // End the session first, so that losing focus below isn't handled as
  // another dismissal.
  let closed = with_state(|state| {
    let session = state.session.take()?;
    Some((state.window, session.previous_window))
  })
  .flatten();

  let Some((window, previous_window)) = closed else {
    return;
  };

  // SAFETY: The palette is owned by this thread. `SetForegroundWindow`
  // fails if the previous window no longer exists.
  unsafe {
    // Focus the previous window before hiding, since the OS otherwise
    // picks a window to focus.
    if restore_focus {
      SetForegroundWindow(previous_window);
    }

    ShowWindow(window, SW_HIDE);
  }

  with_state(|state| {
    let _ = state
      .event_tx
      .send(PaletteEvent::Closed { picked_item: None });
  });
}

/// Draws the palette, excluding the edit control.
fn paint(window: HWND) {
  let mut paint = PAINTSTRUCT::default();
  let mut client_rect = RECT::default();

  // SAFETY: Called while handling `WM_PAINT` for a window owned by this
  // thread. Both structs are valid for writes.
  let device_context = unsafe {
    let _ = GetClientRect(window, &raw mut client_rect);
    BeginPaint(window, &raw mut paint)
  };

  with_state(|state| {
    // Leave the last frame in place after an item was picked.
    let Some(session) = &state.session else {
      return;
    };

    let view = PaletteView {
      items: &session.content.items,
      matches: &session.matches,
      list: &session.list,
      recording: session.recording.as_ref(),
      message: session.message.as_ref(),
      theme: &state.appearance.theme,
      scale_factor: state.appearance.scale_factor,
    };

    if let Err(err) =
      state.renderer.draw(device_context, &client_rect, &view)
    {
      tracing::warn!("Failed to draw command palette: {}", err);
    }
  });

  // SAFETY: Matches the `BeginPaint` call above.
  unsafe { EndPaint(window, &raw const paint) };
}

/// Sets the colors of the edit control.
///
/// Returns the brush for its background.
fn color_edit(device_context: HDC) -> Option<LRESULT> {
  with_state(|state| {
    let theme = &state.appearance.theme;

    // SAFETY: The device context is provided by the edit control.
    unsafe {
      SetTextColor(device_context, to_colorref(&theme.text));
      SetBkColor(device_context, to_colorref(&theme.background));
    }

    LRESULT(state.appearance.background_brush.0 .0)
  })
}

/// Gets the index of the list row at a point in the palette's client area.
fn row_at(point: POINT) -> Option<usize> {
  with_state(|state| {
    let visible = state.session.as_ref()?.list.visible();
    let row =
      layout::row_at(to_dips(point.y, state.appearance.scale_factor))?;

    let index = visible.start + row;
    visible.contains(&index).then_some(index)
  })
  .flatten()
}

/// Selects the row under the cursor if the cursor has moved.
fn handle_mouse_move(point: POINT) {
  let mut cursor_position = POINT::default();

  // SAFETY: `cursor_position` is valid for writes.
  if unsafe { GetCursorPos(&raw mut cursor_position) }.is_err() {
    return;
  }

  let has_moved = with_session(|session| {
    std::mem::replace(&mut session.cursor_position, cursor_position)
      != cursor_position
  })
  .unwrap_or(false);

  if has_moved && !is_recording() {
    if let Some(index) = row_at(point) {
      update_list(|list| list.select(index));
    }
  }
}

/// Scrolls the list by a mouse wheel movement.
fn handle_mouse_wheel(delta: i16) {
  let notch = WHEEL_DELTA.cast_signed();

  let rows = with_session(|session| {
    let total =
      session.wheel_remainder + i32::from(delta) * ROWS_PER_WHEEL_NOTCH;

    session.wheel_remainder = total % notch;
    total / notch
  })
  .unwrap_or(0);

  if rows != 0 && !is_recording() {
    // A positive wheel delta scrolls up.
    update_list(|list| list.scroll(-rows));
  }
}

/// Window procedure of the palette window.
extern "system" fn palette_proc(
  window: HWND,
  message: u32,
  wparam: WPARAM,
  lparam: LPARAM,
) -> LRESULT {
  match message {
    WM_PAINT => paint(window),
    // The background is drawn on `WM_PAINT`.
    WM_ERASEBKGND => return LRESULT(1),
    WM_CTLCOLOREDIT => {
      if let Some(result) = color_edit(HDC(wparam.0.cast_signed())) {
        return result;
      }
    }
    WM_SETFOCUS => {
      if let Some(edit) = with_state(|state| state.edit) {
        // SAFETY: The edit control is owned by this thread.
        unsafe { SetFocus(edit) };
      }
    }
    WM_ACTIVATE if u32::from(low_word(wparam.0)) == WA_INACTIVE => {
      if with_session(|_| ()).is_some() {
        dismiss(false);
      } else {
        // SAFETY: The window is owned by this thread.
        unsafe { ShowWindow(window, SW_HIDE) };
      }
    }
    WM_COMMAND if u32::from(high_word(wparam.0)) == EN_CHANGE => {
      with_session(|session| session.message = None);
      update_matches(false);
    }
    // Releasing Alt otherwise starts keyboard navigation of the window's
    // (nonexistent) menu, which blocks further input.
    WM_SYSCOMMAND if wparam.0 & 0xFFF0 == SC_KEYMENU as usize => {}
    WM_LBUTTONUP if is_recording() => cancel_recording(),
    WM_MOUSEMOVE => handle_mouse_move(point_from_lparam(lparam)),
    WM_LBUTTONUP => {
      if let Some(index) = row_at(point_from_lparam(lparam)) {
        update_list(|list| list.select(index));
        pick_selected();
      }
    }
    WM_MOUSEWHEEL => {
      handle_mouse_wheel(high_word(wparam.0).cast_signed());
    }
    WM_CLOSE => dismiss(true),
    // SAFETY: Forwards unhandled messages to the default procedure.
    _ => unsafe {
      return DefWindowProcW(window, message, wparam, lparam);
    },
  }

  LRESULT(0)
}

/// Window procedure of the edit control.
///
/// Handles keys for navigating the list and draws the placeholder, and
/// leaves the rest to the original procedure.
extern "system" fn edit_proc(
  edit: HWND,
  message: u32,
  wparam: WPARAM,
  lparam: LPARAM,
) -> LRESULT {
  match message {
    // Keys are received through the keyboard hook. This covers the ones
    // that it doesn't recognize.
    WM_KEYDOWN | WM_CHAR if is_recording() => return LRESULT(0),
    WM_KEYDOWN if handle_key(edit, VIRTUAL_KEY(low_word(wparam.0))) => {
      return LRESULT(0);
    }
    // Ignore the characters of keys that have been handled, as well as tab
    // (the edit control otherwise beeps, or inserts them).
    WM_CHAR
      if matches!(
        u8::try_from(wparam.0),
        Ok(0x01 | b'\r' | b'\n' | b'\t' | 0x1B | 0x7F)
      ) =>
    {
      return LRESULT(0);
    }
    _ => {}
  }

  let original_proc = with_state(|state| state.edit_proc).flatten();

  // SAFETY: Forwards the message to the procedure that the edit control
  // was created with.
  let result = unsafe {
    if original_proc.is_some() {
      CallWindowProcW(original_proc, edit, message, wparam, lparam)
    } else {
      DefWindowProcW(edit, message, wparam, lparam)
    }
  };

  if message == WM_PAINT {
    draw_placeholder(edit);
  }

  result
}

/// Handles a key press in the edit control.
///
/// Returns whether the key was handled, and shouldn't be processed by the
/// edit control.
fn handle_key(edit: HWND, key: VIRTUAL_KEY) -> bool {
  // SAFETY: Has no preconditions.
  let is_down =
    |key: VIRTUAL_KEY| unsafe { GetKeyState(i32::from(key.0)) } < 0;

  with_session(|session| session.message = None);

  match key {
    VK_DOWN => update_list(PaletteList::select_next),
    VK_UP => update_list(PaletteList::select_previous),
    VK_NEXT => update_list(PaletteList::select_next_page),
    VK_PRIOR => update_list(PaletteList::select_previous_page),
    VK_RETURN => pick_selected(),
    VK_ESCAPE => dismiss(true),
    VK_F2 if is_down(VK_SHIFT) => start_recording(RecordingMode::Add),
    VK_F2 => start_recording(RecordingMode::Replace),
    VK_BACK if is_down(VK_CONTROL) => delete_previous_word(edit),
    // Ctrl+Alt is AltGr, which types a character on some layouts.
    VK_A if is_down(VK_CONTROL) && !is_down(VK_MENU) => select_all(edit),
    _ => return false,
  }

  true
}

/// Gets the text of the edit control.
fn edit_text(edit: HWND) -> Vec<u16> {
  // SAFETY: The edit control is owned by this thread, and the buffer has
  // room for the text and its null terminator.
  unsafe {
    let length = usize::try_from(GetWindowTextLengthW(edit)).unwrap_or(0);
    let mut buffer = vec![0; length + 1];

    let copied = GetWindowTextW(edit, &mut buffer);
    buffer.truncate(usize::try_from(copied).unwrap_or(0));
    buffer
  }
}

/// Selects all text of the edit control.
///
/// Single-line edit controls only support Ctrl+A with version 6 of the
/// common controls.
fn select_all(edit: HWND) {
  // SAFETY: The edit control is owned by this thread. An end position of
  // -1 selects up to the end of the text.
  unsafe { SendMessageW(edit, EM_SETSEL, WPARAM(0), LPARAM(-1)) };
}

/// Deletes the selected text, or the word before the cursor if there's no
/// selection.
fn delete_previous_word(edit: HWND) {
  let text = edit_text(edit);
  let (mut start, mut end) = (0u32, 0u32);

  // SAFETY: The edit control is owned by this thread. `start` and `end`
  // are valid for writes, and the replacement is a null-terminated string.
  unsafe {
    SendMessageW(
      edit,
      EM_GETSEL,
      WPARAM(&raw mut start as usize),
      LPARAM(&raw mut end as isize),
    );

    if start == end {
      let word_start = previous_word_start(&text, end as usize);
      SendMessageW(
        edit,
        EM_SETSEL,
        WPARAM(word_start),
        LPARAM(isize::try_from(end).unwrap_or(isize::MAX)),
      );
    }

    SendMessageW(
      edit,
      EM_REPLACESEL,
      WPARAM(1),
      LPARAM(w!("").as_ptr() as isize),
    );
  }
}

/// Draws the placeholder over the edit control if it's empty.
///
/// The built-in alternative (`EM_SETCUEBANNER`) requires version 6 of the
/// common controls, and its color can't be changed.
fn draw_placeholder(edit: HWND) {
  // SAFETY: The edit control is owned by this thread.
  if unsafe { GetWindowTextLengthW(edit) } > 0 {
    return;
  }

  let Some((placeholder, font, color)) = with_state(|state| {
    let appearance = &state.appearance;
    (
      appearance.placeholder.clone(),
      appearance.font.0,
      to_colorref(&appearance.theme.muted_text),
    )
  }) else {
    return;
  };

  // SAFETY: The edit control is owned by this thread. The device context
  // is restored and released after use, and the font outlives it.
  unsafe {
    // The text cursor is drawn by inverting pixels, so it has to be hidden
    // while drawing over it.
    let _ = HideCaret(edit);
    let device_context = GetDC(edit);
    let previous_font = SelectObject(device_context, font);

    SetTextColor(device_context, color);
    SetBkMode(device_context, TRANSPARENT);
    TextOutW(device_context, 0, 0, &placeholder);

    SelectObject(device_context, previous_font);
    ReleaseDC(edit, device_context);
    let _ = ShowCaret(edit);
  }
}
