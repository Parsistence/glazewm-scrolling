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

use std::{
  collections::{HashMap, VecDeque},
  time::{Duration, Instant},
};

use wm_platform::{Rect, WindowId};

/// Duration after which a requested move is assumed to have been applied
/// or discarded, even if no matching move event was received.
const MOVE_TIMEOUT: Duration = Duration::from_secs(1);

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

  /// Removes all pending moves of a window (e.g. once it's unmanaged).
  pub fn remove(&mut self, window_id: WindowId) {
    self.moves.remove(&window_id);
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
