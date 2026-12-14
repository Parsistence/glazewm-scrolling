use tokio::sync::mpsc;

use crate::{Dispatcher, PaletteContent, PaletteEvent, PaletteRequest};

/// Platform-specific implementation of [`CommandPalette`].
///
/// The command palette is not yet supported on macOS.
pub(crate) struct CommandPalette;

impl CommandPalette {
  /// Implements [`CommandPalette::new`].
  pub(crate) fn new(
    _event_tx: mpsc::UnboundedSender<PaletteEvent>,
    _dispatcher: &Dispatcher,
  ) -> crate::Result<Self> {
    Err(crate::Error::Platform(
      "The command palette is not supported on macOS.".to_string(),
    ))
  }

  /// Implements [`CommandPalette::show`].
  // LINT: Signature matches the Windows implementation.
  #[allow(clippy::unused_self, clippy::needless_pass_by_value)]
  pub(crate) fn show(
    &self,
    _request: PaletteRequest,
  ) -> crate::Result<()> {
    Err(crate::Error::Platform(
      "The command palette is not supported on macOS.".to_string(),
    ))
  }

  /// Implements [`CommandPalette::update`].
  // LINT: Signature matches the Windows implementation.
  #[allow(
    clippy::unused_self,
    clippy::needless_pass_by_value,
    clippy::unnecessary_wraps
  )]
  pub(crate) fn update(
    &self,
    _content: PaletteContent,
    _message: Result<String, String>,
  ) -> crate::Result<()> {
    Ok(())
  }

  /// Implements [`CommandPalette::hide`].
  // LINT: Signature matches the Windows implementation.
  #[allow(clippy::unused_self, clippy::unnecessary_wraps)]
  pub(crate) fn hide(&self) -> crate::Result<()> {
    Ok(())
  }
}
