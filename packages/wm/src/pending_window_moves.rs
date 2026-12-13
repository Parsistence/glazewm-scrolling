//! Tracking of window moves requested by the WM that haven't been applied
//! yet.
//!
//! Windows are moved asynchronously (`SWP_ASYNCWINDOWPOS`): a move is
//! applied once the window's thread processes it, which can be after the
//! app has moved the window itself. For example, an app that makes itself
//! fullscreen right after opening (e.g. Steam Big Picture) can receive the
//! WM's move to its initial tiling position only after entering
//! fullscreen. The resulting move event must not be mistaken for the app
//! exiting fullscreen.
//!
//! Move events don't include the window's position, so if the WM's move is
//! applied before the WM handles the event of the app entering fullscreen,
//! the fullscreen position is never seen. This is instead detected by the
//! window having lost its frame since the move was requested.

use std::{
  collections::{HashMap, VecDeque},
  time::{Duration, Instant},
};

use wm_platform::{
  NativeWindow, NativeWindowWindowsExt, Rect, WindowId, WS_CAPTION,
};

/// Duration after which a requested move is assumed to have been applied
/// or discarded, even if no matching move event was received.
const MOVE_TIMEOUT: Duration = Duration::from_secs(1);

/// Whether a window has neither a title bar nor a resize border.
pub fn is_frameless(window: &NativeWindow) -> wm_platform::Result<bool> {
  Ok(!window.has_window_style(WS_CAPTION) && !window.is_resizable()?)
}

/// Classification of a window's position against the WM's requested
/// moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MoveEcho {
  /// The position doesn't match any pending move (e.g. the app or the
  /// user moved the window).
  None,

  /// The position matches the most recently requested move.
  Latest,

  /// The position matches a move that has since been superseded by a
  /// newer one, which is still pending.
  Stale,
}

/// A move of a window requested by the WM.
#[derive(Debug)]
struct PendingMove {
  /// Outer rect (incl. shadow borders) the window was moved to.
  rect: Rect,

  /// When the move was requested.
  requested_at: Instant,
}

/// Window moves requested by the WM that haven't been applied yet, by
/// window handle.
#[derive(Debug, Default)]
pub struct PendingWindowMoves {
  moves: HashMap<WindowId, VecDeque<PendingMove>>,

  /// Latest move of each window, if it had a frame (i.e. title bar or
  /// resize border) when the move was requested.
  ///
  /// Unlike `moves`, this includes moves to the window's current rect,
  /// since these also override an app entering fullscreen.
  framed_moves: HashMap<WindowId, PendingMove>,
}

impl PendingWindowMoves {
  /// Records a requested move of a window to the given outer rect.
  ///
  /// `current_rect` is the window's outer rect at the time of the
  /// request. Moves to the rect the window will have once its pending
  /// moves are applied (or to its current rect, if there are none) aren't
  /// recorded, since the OS doesn't emit move events for them.
  pub fn record(
    &mut self,
    window_id: WindowId,
    rect: &Rect,
    current_rect: &Rect,
  ) {
    self.record_at(window_id, rect, current_rect, Instant::now());
  }

  /// Consumes the pending moves of a window up to the one matching its
  /// current outer rect, and returns how the rect relates to them.
  pub fn take_echo(
    &mut self,
    window_id: WindowId,
    rect: &Rect,
  ) -> MoveEcho {
    self.take_echo_at(window_id, rect, Instant::now())
  }

  /// Records that a window had a frame when it was requested to be moved
  /// to the given outer rect.
  ///
  /// See [`PendingWindowMoves::take_overridden_fullscreen`].
  pub fn record_framed(&mut self, window_id: WindowId, rect: &Rect) {
    self.record_framed_at(window_id, rect, Instant::now());
  }

  /// Whether a frameless window at the given outer rect entered fullscreen
  /// on its own, but was moved back by a move the WM requested before.
  ///
  /// Apps remove their window's frame when entering fullscreen. So if the
  /// window had a frame when the move was requested, but has none now that
  /// the move is applied, the app entered fullscreen in between.
  ///
  /// Consumes the recorded move if it matches.
  pub fn take_overridden_fullscreen(
    &mut self,
    window_id: WindowId,
    rect: &Rect,
  ) -> bool {
    self.take_overridden_fullscreen_at(window_id, rect, Instant::now())
  }

  /// Whether the WM has requested a move of the window to the given outer
  /// rect that hasn't been handled yet.
  pub fn is_pending(&self, window_id: WindowId, rect: &Rect) -> bool {
    self
      .moves
      .get(&window_id)
      .is_some_and(|moves| moves.iter().any(|m| m.rect == *rect))
  }

  /// Removes all pending moves of a window (e.g. once it's unmanaged).
  pub fn remove(&mut self, window_id: WindowId) {
    self.moves.remove(&window_id);
    self.framed_moves.remove(&window_id);
  }

  /// Implements [`PendingWindowMoves::record_framed`] at a given time.
  fn record_framed_at(
    &mut self,
    window_id: WindowId,
    rect: &Rect,
    now: Instant,
  ) {
    self.remove_expired(now);

    self.framed_moves.insert(
      window_id,
      PendingMove {
        rect: rect.clone(),
        requested_at: now,
      },
    );
  }

  /// Implements [`PendingWindowMoves::take_overridden_fullscreen`] at a
  /// given time.
  fn take_overridden_fullscreen_at(
    &mut self,
    window_id: WindowId,
    rect: &Rect,
    now: Instant,
  ) -> bool {
    self.remove_expired(now);

    let is_match = self
      .framed_moves
      .get(&window_id)
      .is_some_and(|framed_move| framed_move.rect == *rect);

    if is_match {
      self.framed_moves.remove(&window_id);
    }

    is_match
  }

  /// Implements [`PendingWindowMoves::record`] at a given time.
  fn record_at(
    &mut self,
    window_id: WindowId,
    rect: &Rect,
    current_rect: &Rect,
    now: Instant,
  ) {
    self.remove_expired(now);

    let moves = self.moves.entry(window_id).or_default();

    let expected_rect =
      moves.back().map_or(current_rect, |pending| &pending.rect);

    if rect == expected_rect {
      if moves.is_empty() {
        self.moves.remove(&window_id);
      }

      return;
    }

    moves.push_back(PendingMove {
      rect: rect.clone(),
      requested_at: now,
    });
  }

  /// Implements [`PendingWindowMoves::take_echo`] at a given time.
  fn take_echo_at(
    &mut self,
    window_id: WindowId,
    rect: &Rect,
    now: Instant,
  ) -> MoveEcho {
    self.remove_expired(now);

    let Some(moves) = self.moves.get_mut(&window_id) else {
      return MoveEcho::None;
    };

    // Moves are applied in the order they were requested, so a match
    // means all earlier moves have been applied too. The last match is
    // used, since the same rect can be requested several times.
    let Some(index) =
      moves.iter().rposition(|pending| pending.rect == *rect)
    else {
      return MoveEcho::None;
    };

    moves.drain(..=index);

    let Some(latest) = moves.back() else {
      self.moves.remove(&window_id);
      return MoveEcho::Latest;
    };

    // Consecutive moves to the same rect aren't recorded, so a newer
    // pending move always targets a different rect.
    debug_assert_ne!(latest.rect, *rect);
    MoveEcho::Stale
  }

  /// Removes moves that timed out, and windows without pending moves.
  fn remove_expired(&mut self, now: Instant) {
    self.moves.retain(|_, moves| {
      moves.retain(|pending| {
        now.duration_since(pending.requested_at) < MOVE_TIMEOUT
      });

      !moves.is_empty()
    });

    self.framed_moves.retain(|_, framed_move| {
      now.duration_since(framed_move.requested_at) < MOVE_TIMEOUT
    });
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  const WINDOW: WindowId = WindowId(1);

  fn rect(x: i32) -> Rect {
    Rect::from_xy(x, 0, 100, 100)
  }

  #[test]
  fn unknown_rect_is_not_an_echo() {
    let mut moves = PendingWindowMoves::default();
    let now = Instant::now();
    moves.record_at(WINDOW, &rect(1), &rect(0), now);

    assert_eq!(moves.take_echo_at(WINDOW, &rect(2), now), MoveEcho::None);
    assert_eq!(
      moves.take_echo_at(WindowId(2), &rect(1), now),
      MoveEcho::None
    );
  }

  #[test]
  fn superseded_move_is_stale() {
    let mut moves = PendingWindowMoves::default();
    let now = Instant::now();
    moves.record_at(WINDOW, &rect(1), &rect(0), now);
    moves.record_at(WINDOW, &rect(2), &rect(0), now);

    assert_eq!(moves.take_echo_at(WINDOW, &rect(1), now), MoveEcho::Stale);
    assert_eq!(
      moves.take_echo_at(WINDOW, &rect(2), now),
      MoveEcho::Latest
    );
    // Consumed moves no longer match.
    assert_eq!(moves.take_echo_at(WINDOW, &rect(2), now), MoveEcho::None);
  }

  #[test]
  fn newest_move_consumes_older_ones() {
    let mut moves = PendingWindowMoves::default();
    let now = Instant::now();
    moves.record_at(WINDOW, &rect(1), &rect(0), now);
    moves.record_at(WINDOW, &rect(2), &rect(0), now);

    assert_eq!(
      moves.take_echo_at(WINDOW, &rect(2), now),
      MoveEcho::Latest
    );
    assert_eq!(moves.take_echo_at(WINDOW, &rect(1), now), MoveEcho::None);
  }

  #[test]
  fn repeated_rect_matches_last_request() {
    let mut moves = PendingWindowMoves::default();
    let now = Instant::now();
    moves.record_at(WINDOW, &rect(1), &rect(0), now);
    moves.record_at(WINDOW, &rect(1), &rect(0), now);

    assert_eq!(
      moves.take_echo_at(WINDOW, &rect(1), now),
      MoveEcho::Latest
    );
  }

  #[test]
  fn move_to_current_rect_is_not_recorded() {
    let mut moves = PendingWindowMoves::default();
    let now = Instant::now();
    moves.record_at(WINDOW, &rect(1), &rect(1), now);
    moves.record_at(WINDOW, &rect(2), &rect(1), now);

    // An app moving the window back to where it was isn't an echo.
    assert_eq!(moves.take_echo_at(WINDOW, &rect(1), now), MoveEcho::None);
  }

  #[test]
  fn move_is_compared_against_pending_moves() {
    let mut moves = PendingWindowMoves::default();
    let now = Instant::now();

    // The WM moves a new window to its tiling position (1), but the app
    // makes itself fullscreen (2) before that move is applied. The WM
    // then moves it to its fullscreen position, which is its current
    // rect, but not the one it'll have once the pending move is applied.
    moves.record_at(WINDOW, &rect(1), &rect(0), now);
    moves.record_at(WINDOW, &rect(2), &rect(2), now);

    assert_eq!(moves.take_echo_at(WINDOW, &rect(1), now), MoveEcho::Stale);
  }

  #[test]
  fn framed_move_detects_overridden_fullscreen_once() {
    let mut moves = PendingWindowMoves::default();
    let now = Instant::now();
    moves.record_framed_at(WINDOW, &rect(1), now);

    // Not at the requested rect, so the move hasn't been applied.
    assert!(!moves.take_overridden_fullscreen_at(WINDOW, &rect(2), now));
    assert!(moves.take_overridden_fullscreen_at(WINDOW, &rect(1), now));
    assert!(!moves.take_overridden_fullscreen_at(WINDOW, &rect(1), now));
  }

  #[test]
  fn framed_move_is_superseded_and_expires() {
    let mut moves = PendingWindowMoves::default();
    let now = Instant::now();
    moves.record_framed_at(WINDOW, &rect(1), now);
    moves.record_framed_at(WINDOW, &rect(2), now);
    assert!(!moves.take_overridden_fullscreen_at(WINDOW, &rect(1), now));

    let later = now + MOVE_TIMEOUT;
    assert!(!moves.take_overridden_fullscreen_at(WINDOW, &rect(2), later));
  }

  #[test]
  fn pending_rects_are_tracked_until_handled() {
    let mut moves = PendingWindowMoves::default();
    let now = Instant::now();
    moves.record_at(WINDOW, &rect(1), &rect(0), now);

    assert!(moves.is_pending(WINDOW, &rect(1)));
    assert!(!moves.is_pending(WINDOW, &rect(0)));

    moves.take_echo_at(WINDOW, &rect(1), now);
    assert!(!moves.is_pending(WINDOW, &rect(1)));
  }

  #[test]
  fn moves_expire() {
    let mut moves = PendingWindowMoves::default();
    let now = Instant::now();
    moves.record_at(WINDOW, &rect(1), &rect(0), now);
    moves.record_at(WINDOW, &rect(2), &rect(0), now);

    let later = now + MOVE_TIMEOUT;
    assert_eq!(
      moves.take_echo_at(WINDOW, &rect(1), later),
      MoveEcho::None
    );
    assert!(moves.moves.is_empty());
  }
}
