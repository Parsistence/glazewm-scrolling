use windows::{
  core::w,
  Win32::{
    Foundation::RECT,
    Graphics::{
      Direct2D::{
        Common::{
          D2D1_ALPHA_MODE_IGNORE, D2D1_COLOR_F, D2D1_PIXEL_FORMAT,
          D2D_POINT_2F, D2D_RECT_F,
        },
        D2D1CreateFactory, ID2D1DCRenderTarget, ID2D1Factory,
        ID2D1SolidColorBrush, D2D1_DRAW_TEXT_OPTIONS_CLIP,
        D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_RENDER_TARGET_PROPERTIES,
        D2D1_RENDER_TARGET_TYPE_SOFTWARE, D2D1_ROUNDED_RECT,
      },
      DirectWrite::{
        DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat,
        IDWriteTextLayout, DWRITE_FACTORY_TYPE_SHARED,
        DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
        DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD,
        DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_METRICS,
        DWRITE_TEXT_RANGE, DWRITE_TRIMMING,
        DWRITE_TRIMMING_GRANULARITY_CHARACTER,
        DWRITE_WORD_WRAPPING_NO_WRAP,
      },
      Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
      Gdi::HDC,
    },
    System::Registry::{
      RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD,
    },
  },
};

use crate::{
  Color, Key, PaletteItem, PaletteList, PaletteMatch, PaletteRecording,
  RecordingMode, RecordingStep,
};

/// Measurements of the palette, in device-independent pixels.
pub(super) mod layout {
  use windows::core::{w, PCWSTR};

  pub const FONT_FAMILY: PCWSTR = w!("Segoe UI");

  pub const WIDTH: f32 = 680.0;

  /// Minimum distance to the edges of the display.
  pub const MARGIN: f32 = 16.0;

  /// Space above the palette, as a divisor of the display's height.
  pub const TOP_DIVISOR: i32 = 6;

  /// Horizontal padding of the search query and row contents.
  pub const PADDING: f32 = 18.0;

  /// Height of the area containing the search query.
  pub const QUERY_HEIGHT: f32 = 50.0;
  pub const QUERY_FONT_SIZE: f32 = 17.0;
  pub const QUERY_LINE_HEIGHT: f32 = 24.0;

  pub const ROW_HEIGHT: f32 = 34.0;
  pub const ROW_FONT_SIZE: f32 = 14.0;

  /// Space above and below the rows, and beside the selected row.
  pub const LIST_PADDING: f32 = 6.0;

  pub const KEY_HEIGHT: f32 = 21.0;
  pub const KEY_FONT_SIZE: f32 = 12.0;
  pub const KEY_PADDING: f32 = 6.0;
  pub const KEY_GAP: f32 = 3.0;

  /// Space between alternative shortcuts, and between the title and
  /// shortcuts.
  pub const SHORTCUT_GAP: f32 = 12.0;

  /// Height of the line of help text below the list.
  pub const FOOTER_HEIGHT: f32 = 30.0;

  pub const SCROLLBAR_WIDTH: f32 = 3.0;

  /// Maximum number of rows shown at once.
  const MAX_ROWS: usize = 12;

  /// Y-coordinate of the first row.
  pub const LIST_TOP: f32 = QUERY_HEIGHT + LIST_PADDING;

  /// Gets how many rows can be shown if the palette has the given height
  /// available.
  #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
  pub fn max_rows(available_height: f32) -> usize {
    let rows_height =
      available_height - window_height(0) + ROW_HEIGHT - MARGIN;
    ((rows_height / ROW_HEIGHT).max(1.0) as usize).min(MAX_ROWS)
  }

  /// Gets the height of the palette when showing the given number of rows.
  ///
  /// If there are no rows, there's space for a message instead.
  #[allow(clippy::cast_precision_loss)]
  pub fn window_height(row_count: usize) -> f32 {
    LIST_TOP
      + row_count.max(1) as f32 * ROW_HEIGHT
      + LIST_PADDING
      + FOOTER_HEIGHT
  }

  /// Gets the position among visible rows of the row at a y-coordinate.
  #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
  pub fn row_at(y: f32) -> Option<usize> {
    (y >= LIST_TOP).then_some(((y - LIST_TOP) / ROW_HEIGHT) as usize)
  }
}

/// Colors of the palette.
pub(super) struct PaletteTheme {
  pub background: Color,
  pub border: Color,
  pub text: Color,
  pub muted_text: Color,

  /// Characters of titles that match the search query.
  pub highlighted_text: Color,

  /// Messages that need attention (e.g. a keybinding that's in use).
  pub warning_text: Color,

  /// Background of the selected row.
  pub selection: Color,

  pub key_background: Color,
  pub key_border: Color,
}

impl PaletteTheme {
  /// Gets the theme matching the system's light/dark mode for apps.
  pub fn from_system() -> Self {
    let rgb = |r, g, b| Color { r, g, b, a: 255 };

    if is_system_light_theme() {
      Self {
        background: rgb(0xF9, 0xF9, 0xF9),
        border: rgb(0xC8, 0xC8, 0xC8),
        text: rgb(0x1B, 0x1B, 0x1B),
        muted_text: rgb(0x6B, 0x6B, 0x6B),
        highlighted_text: rgb(0x00, 0x5F, 0xB8),
        warning_text: rgb(0x9D, 0x5D, 0x00),
        selection: rgb(0xDF, 0xEB, 0xF7),
        key_background: rgb(0xFF, 0xFF, 0xFF),
        key_border: rgb(0xCC, 0xCC, 0xCC),
      }
    } else {
      Self {
        background: rgb(0x20, 0x20, 0x20),
        border: rgb(0x48, 0x48, 0x48),
        text: rgb(0xF0, 0xF0, 0xF0),
        muted_text: rgb(0x9A, 0x9A, 0x9A),
        highlighted_text: rgb(0x8D, 0xBC, 0xFF),
        warning_text: rgb(0xFF, 0xC8, 0x5C),
        selection: rgb(0x34, 0x3F, 0x50),
        key_background: rgb(0x2E, 0x2E, 0x2E),
        key_border: rgb(0x58, 0x58, 0x58),
      }
    }
  }
}

/// Whether apps should use the light theme. Defaults to `false` if the
/// setting can't be read.
fn is_system_light_theme() -> bool {
  let mut value = 0u32;
  #[allow(clippy::cast_possible_truncation)]
  let mut size = std::mem::size_of::<u32>() as u32;

  // SAFETY: `value` is valid for writes of `size` bytes, and the registry
  // value is restricted to that type.
  let result = unsafe {
    RegGetValueW(
      HKEY_CURRENT_USER,
      w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
      w!("AppsUseLightTheme"),
      RRF_RT_REG_DWORD,
      None,
      Some((&raw mut value).cast()),
      Some(&raw mut size),
    )
  };

  result.is_ok() && value != 0
}

/// Contents of the palette to draw.
pub(super) struct PaletteView<'a> {
  pub items: &'a [PaletteItem],
  pub matches: &'a [PaletteMatch],
  pub list: &'a PaletteList,
  pub recording: Option<&'a PaletteRecording>,
  pub message: Option<&'a Result<String, String>>,
  pub theme: &'a PaletteTheme,
  pub scale_factor: f32,
}

impl PaletteView<'_> {
  /// Gets the text at the bottom of the palette and its color.
  fn footer(&self) -> (String, &Color) {
    let theme = self.theme;

    let Some(recording) = self.recording else {
      return match self.message {
        Some(Ok(message)) => (message.clone(), &theme.highlighted_text),
        Some(Err(message)) => (message.clone(), &theme.warning_text),
        None => (
          "F2  Change keybinding      Shift+F2  Add another".to_string(),
          &theme.muted_text,
        ),
      };
    };

    if recording.is_saving {
      return ("Saving...".to_string(), &theme.muted_text);
    }

    match &recording.step {
      RecordingStep::Waiting => (
        match recording.mode {
          RecordingMode::Replace => {
            "Press the new keys      Delete  Remove keybinding      \
             Esc  Cancel"
          }
          RecordingMode::Add => "Press the new keys      Esc  Cancel",
        }
        .to_string(),
        &theme.muted_text,
      ),
      RecordingStep::Rejected(reason) => {
        (reason.clone(), &theme.warning_text)
      }
      RecordingStep::Captured {
        used_by: Some(title),
        ..
      } => (
        format!(
          "Enter  Reassign      Esc  Cancel      Already used by \"{title}\""
        ),
        &theme.warning_text,
      ),
      RecordingStep::Captured { used_by: None, .. }
      | RecordingStep::Removing => (
        "Enter  Save      Esc  Cancel".to_string(),
        &theme.highlighted_text,
      ),
    }
  }
}

/// Keybinding shown beside the title of an item.
enum Shortcut {
  Keys {
    labels: Vec<String>,
    is_highlighted: bool,
  },

  /// Text in place of a keybinding.
  Text(&'static str),
}

/// Gets the keybindings to show for an item, including one that's being
/// recorded.
fn visible_shortcuts(
  item: &PaletteItem,
  matched: &PaletteMatch,
  recording: Option<&PaletteRecording>,
) -> Vec<Shortcut> {
  let existing =
    item.shortcuts.iter().enumerate().map(|(index, labels)| {
      Shortcut::Keys {
        labels: labels.clone(),
        is_highlighted: recording.is_none()
          && matched.highlighted_shortcuts.contains(&index),
      }
    });

  let Some(recording) = recording else {
    return existing.collect();
  };

  let recorded = match &recording.step {
    RecordingStep::Waiting | RecordingStep::Rejected(_) => {
      Shortcut::Text("Press new keybinding...")
    }
    RecordingStep::Captured { keybinding, .. } => Shortcut::Keys {
      labels: keybinding.keys().iter().map(Key::label).collect(),
      is_highlighted: true,
    },
    RecordingStep::Removing => Shortcut::Text("No keybinding"),
  };

  match recording.mode {
    RecordingMode::Replace => vec![recorded],
    RecordingMode::Add => existing.chain([recorded]).collect(),
  }
}

/// Draws the palette using Direct2D.
///
/// Uses software rendering, since the palette is small and only drawn on
/// input. This avoids the delay of creating a GPU device when first
/// opened, as well as having to handle device loss.
pub(super) struct PaletteRenderer {
  target: ID2D1DCRenderTarget,
  text_factory: IDWriteFactory,
  row_format: IDWriteTextFormat,
  key_format: IDWriteTextFormat,
}

impl PaletteRenderer {
  /// Creates a renderer for use on the current thread.
  pub fn new() -> crate::Result<Self> {
    let properties = D2D1_RENDER_TARGET_PROPERTIES {
      r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
      pixelFormat: D2D1_PIXEL_FORMAT {
        format: DXGI_FORMAT_B8G8R8A8_UNORM,
        alphaMode: D2D1_ALPHA_MODE_IGNORE,
      },
      ..Default::default()
    };

    // SAFETY: The factories are only used on the current thread.
    unsafe {
      let factory: ID2D1Factory =
        D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
      let text_factory: IDWriteFactory =
        DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;

      Ok(Self {
        target: factory.CreateDCRenderTarget(&raw const properties)?,
        row_format: create_text_format(
          &text_factory,
          layout::ROW_FONT_SIZE,
        )?,
        key_format: create_text_format(
          &text_factory,
          layout::KEY_FONT_SIZE,
        )?,
        text_factory,
      })
    }
  }

  /// Draws the palette to a device context, of which `bounds` is the
  /// palette's client area.
  pub fn draw(
    &self,
    device_context: HDC,
    bounds: &RECT,
    view: &PaletteView,
  ) -> crate::Result<()> {
    let dpi = 96.0 * view.scale_factor;

    // SAFETY: The device context is valid for the duration of this call,
    // and `BeginDraw` is always followed by `EndDraw`.
    unsafe {
      self.target.BindDC(device_context, bounds)?;
      self.target.SetDpi(dpi, dpi);
      self.target.BeginDraw();

      let result = self.draw_contents(view);
      self.target.EndDraw(None, None)?;
      result
    }
  }

  /// Draws the palette to the current render target.
  ///
  /// # Safety
  ///
  /// Must be called between `BeginDraw` and `EndDraw`.
  unsafe fn draw_contents(&self, view: &PaletteView) -> crate::Result<()> {
    let theme = view.theme;
    let width = self.target.GetSize().width;

    self.target.Clear(Some(&to_color_f(&theme.background)));

    // Line between the query and the list.
    self.draw_separator(layout::QUERY_HEIGHT - 1.0, width, theme)?;

    self.draw_footer(view, width)?;

    if view.matches.is_empty() {
      let text = self.text_layout(
        "No matching commands",
        &self.row_format,
        (width - 2.0 * layout::PADDING).max(0.0),
        layout::ROW_HEIGHT,
      )?;

      self.draw_text(
        &text,
        layout::PADDING,
        layout::LIST_TOP,
        &self.brush(&theme.muted_text)?,
      );

      return Ok(());
    }

    let mut row_top = layout::LIST_TOP;

    for index in view.list.visible() {
      let Some(matched) = view.matches.get(index) else {
        break;
      };

      if view.list.selected() == Some(index) {
        let background = rounded_rect(
          layout::LIST_PADDING,
          row_top,
          width - 2.0 * layout::LIST_PADDING,
          layout::ROW_HEIGHT,
          5.0,
        );
        self.target.FillRoundedRectangle(
          &raw const background,
          &self.brush(&theme.selection)?,
        );
      }

      if let Some(item) = view.items.get(matched.item_index) {
        let recording = view
          .recording
          .filter(|recording| recording.item_index == matched.item_index);

        self.draw_row(item, matched, recording, row_top, width, theme)?;
      }

      row_top += layout::ROW_HEIGHT;
    }

    self.draw_scrollbar(view, width)
  }

  /// Draws a horizontal line.
  ///
  /// # Safety
  ///
  /// Must be called between `BeginDraw` and `EndDraw`.
  unsafe fn draw_separator(
    &self,
    top: f32,
    width: f32,
    theme: &PaletteTheme,
  ) -> crate::Result<()> {
    let separator = D2D_RECT_F {
      left: 0.0,
      top,
      right: width,
      bottom: top + 1.0,
    };
    self
      .target
      .FillRectangle(&raw const separator, &self.brush(&theme.border)?);

    Ok(())
  }

  /// Draws the line of text at the bottom of the palette.
  ///
  /// # Safety
  ///
  /// Must be called between `BeginDraw` and `EndDraw`.
  unsafe fn draw_footer(
    &self,
    view: &PaletteView,
    width: f32,
  ) -> crate::Result<()> {
    let top = self.target.GetSize().height - layout::FOOTER_HEIGHT;
    self.draw_separator(top, width, view.theme)?;

    let (text, color) = view.footer();
    let text = self.text_layout(
      &text,
      &self.key_format,
      (width - 2.0 * layout::PADDING).max(0.0),
      layout::FOOTER_HEIGHT,
    )?;
    self.draw_text(&text, layout::PADDING, top, &self.brush(color)?);

    Ok(())
  }

  /// Draws the title and shortcuts of an item.
  ///
  /// # Safety
  ///
  /// Must be called between `BeginDraw` and `EndDraw`.
  unsafe fn draw_row(
    &self,
    item: &PaletteItem,
    matched: &PaletteMatch,
    recording: Option<&PaletteRecording>,
    top: f32,
    width: f32,
    theme: &PaletteTheme,
  ) -> crate::Result<()> {
    // Draw shortcuts from right to left, so that they're aligned to the
    // right.
    let mut right = width - layout::PADDING;

    for shortcut in
      visible_shortcuts(item, matched, recording).iter().rev()
    {
      match shortcut {
        Shortcut::Keys {
          labels,
          is_highlighted,
        } => {
          for label in labels.iter().rev() {
            right =
              self.draw_key(label, *is_highlighted, right, top, theme)?
                - layout::KEY_GAP;
          }

          right += layout::KEY_GAP;
        }
        Shortcut::Text(text) => {
          right = self.draw_shortcut_text(text, right, top, theme)?;
        }
      }

      right -= layout::SHORTCUT_GAP;
    }

    let title = self.text_layout(
      &item.title,
      &self.row_format,
      (right - layout::PADDING).max(0.0),
      layout::ROW_HEIGHT,
    )?;

    let highlight = self.brush(&theme.highlighted_text)?;
    for range in highlighted_ranges(&item.title, matched) {
      title.SetDrawingEffect(&highlight, range)?;
      title.SetFontWeight(DWRITE_FONT_WEIGHT_SEMI_BOLD, range)?;
    }

    self.draw_text(
      &title,
      layout::PADDING,
      top,
      &self.brush(&theme.text)?,
    );

    Ok(())
  }

  /// Draws text in place of a shortcut, ending at the x-coordinate
  /// `right`.
  ///
  /// Returns the x-coordinate of its left edge.
  ///
  /// # Safety
  ///
  /// Must be called between `BeginDraw` and `EndDraw`.
  unsafe fn draw_shortcut_text(
    &self,
    text: &str,
    right: f32,
    top: f32,
    theme: &PaletteTheme,
  ) -> crate::Result<f32> {
    let text = self.text_layout(
      text,
      &self.key_format,
      layout::WIDTH,
      layout::ROW_HEIGHT,
    )?;

    let mut metrics = DWRITE_TEXT_METRICS::default();
    text.GetMetrics(&raw mut metrics)?;

    let left = right - metrics.width;
    self.draw_text(
      &text,
      left,
      top,
      &self.brush(&theme.highlighted_text)?,
    );

    Ok(left)
  }

  /// Draws a key of a shortcut, ending at the x-coordinate `right`.
  ///
  /// Returns the x-coordinate of its left edge.
  ///
  /// # Safety
  ///
  /// Must be called between `BeginDraw` and `EndDraw`.
  unsafe fn draw_key(
    &self,
    key: &str,
    is_highlighted: bool,
    right: f32,
    row_top: f32,
    theme: &PaletteTheme,
  ) -> crate::Result<f32> {
    let (text_color, border_color) = if is_highlighted {
      (&theme.highlighted_text, &theme.highlighted_text)
    } else {
      (&theme.text, &theme.key_border)
    };

    // Keys aren't trimmed, so their maximum width only has to be large
    // enough.
    let text = self.text_layout(
      key,
      &self.key_format,
      layout::WIDTH,
      layout::KEY_HEIGHT,
    )?;

    let mut metrics = DWRITE_TEXT_METRICS::default();
    text.GetMetrics(&raw mut metrics)?;

    // Keys are at least square.
    let key_width = (metrics.width + 2.0 * layout::KEY_PADDING)
      .ceil()
      .max(layout::KEY_HEIGHT);

    let left = right - key_width;
    let top = row_top + (layout::ROW_HEIGHT - layout::KEY_HEIGHT) / 2.0;

    // Inset by half the width of the border, so that it's drawn within the
    // bounds of the key.
    let outline = rounded_rect(
      left + 0.5,
      top + 0.5,
      key_width - 1.0,
      layout::KEY_HEIGHT - 1.0,
      4.0,
    );

    self.target.FillRoundedRectangle(
      &raw const outline,
      &self.brush(&theme.key_background)?,
    );
    self.target.DrawRoundedRectangle(
      &raw const outline,
      &self.brush(border_color)?,
      1.0,
      None,
    );

    self.draw_text(
      &text,
      left + (key_width - metrics.width) / 2.0,
      top,
      &self.brush(text_color)?,
    );

    Ok(left)
  }

  /// Draws an indicator of the scroll position, if not all rows fit.
  ///
  /// # Safety
  ///
  /// Must be called between `BeginDraw` and `EndDraw`.
  #[allow(clippy::cast_precision_loss)]
  unsafe fn draw_scrollbar(
    &self,
    view: &PaletteView,
    width: f32,
  ) -> crate::Result<()> {
    let visible = view.list.visible();
    if visible.len() >= view.list.len() {
      return Ok(());
    }

    let total = view.list.len() as f32;
    let track_height = visible.len() as f32 * layout::ROW_HEIGHT;

    let thumb = rounded_rect(
      width - layout::SCROLLBAR_WIDTH - 1.5,
      layout::LIST_TOP + track_height * visible.start as f32 / total,
      layout::SCROLLBAR_WIDTH,
      track_height * visible.len() as f32 / total,
      layout::SCROLLBAR_WIDTH / 2.0,
    );
    self.target.FillRoundedRectangle(
      &raw const thumb,
      &self.brush(&view.theme.key_border)?,
    );

    Ok(())
  }

  /// Creates a brush with the given color.
  fn brush(&self, color: &Color) -> crate::Result<ID2D1SolidColorBrush> {
    // SAFETY: The color is valid for the duration of the call.
    let brush = unsafe {
      self.target.CreateSolidColorBrush(&to_color_f(color), None)
    }?;

    Ok(brush)
  }

  /// Lays out a single line of text, centered vertically within `height`.
  fn text_layout(
    &self,
    text: &str,
    format: &IDWriteTextFormat,
    width: f32,
    height: f32,
  ) -> crate::Result<IDWriteTextLayout> {
    let text = text.encode_utf16().collect::<Vec<_>>();

    // SAFETY: The layout copies the text.
    let layout = unsafe {
      self
        .text_factory
        .CreateTextLayout(&text, format, width, height)
    }?;

    Ok(layout)
  }

  /// Draws text with its top-left corner at the given position.
  ///
  /// # Safety
  ///
  /// Must be called between `BeginDraw` and `EndDraw`.
  unsafe fn draw_text(
    &self,
    text: &IDWriteTextLayout,
    x: f32,
    y: f32,
    brush: &ID2D1SolidColorBrush,
  ) {
    self.target.DrawTextLayout(
      D2D_POINT_2F { x, y },
      text,
      brush,
      D2D1_DRAW_TEXT_OPTIONS_CLIP,
    );
  }
}

/// Creates a format for single lines of text, which are vertically
/// centered and end with an ellipsis if they don't fit.
fn create_text_format(
  factory: &IDWriteFactory,
  font_size: f32,
) -> crate::Result<IDWriteTextFormat> {
  let trimming = DWRITE_TRIMMING {
    granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
    ..Default::default()
  };

  // SAFETY: All arguments are valid for the duration of the calls.
  unsafe {
    let format = factory.CreateTextFormat(
      layout::FONT_FAMILY,
      None,
      DWRITE_FONT_WEIGHT_NORMAL,
      DWRITE_FONT_STYLE_NORMAL,
      DWRITE_FONT_STRETCH_NORMAL,
      font_size,
      w!(""),
    )?;

    format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
    format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
    format.SetTrimming(
      &raw const trimming,
      &factory.CreateEllipsisTrimmingSign(&format)?,
    )?;

    Ok(format)
  }
}

/// Converts the highlighted characters of a title to UTF-16 ranges.
#[allow(clippy::cast_possible_truncation)]
fn highlighted_ranges(
  title: &str,
  matched: &PaletteMatch,
) -> Vec<DWRITE_TEXT_RANGE> {
  let mut position = 0;
  let mut ranges = Vec::new();

  for (index, character) in title.chars().enumerate() {
    let length = character.len_utf16() as u32;

    if matched.highlighted_chars.contains(&index) {
      ranges.push(DWRITE_TEXT_RANGE {
        startPosition: position,
        length,
      });
    }

    position += length;
  }

  ranges
}

/// Creates a rounded rectangle from its position and size.
fn rounded_rect(
  x: f32,
  y: f32,
  width: f32,
  height: f32,
  radius: f32,
) -> D2D1_ROUNDED_RECT {
  D2D1_ROUNDED_RECT {
    rect: D2D_RECT_F {
      left: x,
      top: y,
      right: x + width,
      bottom: y + height,
    },
    radiusX: radius,
    radiusY: radius,
  }
}

/// Converts a color for use with Direct2D.
fn to_color_f(color: &Color) -> D2D1_COLOR_F {
  let channel = |value: u8| f32::from(value) / 255.0;

  D2D1_COLOR_F {
    r: channel(color.r),
    g: channel(color.g),
    b: channel(color.b),
    a: channel(color.a),
  }
}
