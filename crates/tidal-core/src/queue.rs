//! The list a track was started from, so playback can continue by itself.
//!
//! Only the order matters here: the backend resolves each track on its own with the existing
//! `Cmd::Play`, so the queue never needs a protocol of its own.

use crate::model::Track;

pub struct Queue {
    tracks: Vec<Track>,
    pos: usize,
}

impl Queue {
    /// A queue positioned on `index`. `None` for an empty list (or an index past the end).
    pub fn new(tracks: Vec<Track>, index: usize) -> Option<Self> {
        if tracks.is_empty() || index >= tracks.len() {
            return None;
        }
        Some(Self { tracks, pos: index })
    }

    pub fn current(&self) -> &Track {
        &self.tracks[self.pos]
    }

    /// Moves to the next track; `None` at the end (playback stops there, it does not loop).
    pub fn advance(&mut self) -> Option<Track> {
        if self.pos + 1 >= self.tracks.len() {
            return None;
        }
        self.pos += 1;
        Some(self.current().clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(id: u64) -> Track {
        Track { id, title: format!("T{id}"), artist: "A".into(), album: "B".into(), duration: 60.0, art: None, main_artist: None }
    }

    fn tracks(n: u64) -> Vec<Track> {
        (1..=n).map(track).collect()
    }

    #[test]
    fn starts_on_the_track_that_was_chosen() {
        let q = Queue::new(tracks(3), 1).unwrap();
        assert_eq!(q.current().id, 2);
    }

    #[test]
    fn next_advances_and_stops_at_the_end() {
        let mut q = Queue::new(tracks(2), 0).unwrap();
        assert_eq!(q.advance().map(|t| t.id), Some(2));
        assert_eq!(q.advance(), None);
        assert_eq!(q.current().id, 2, "the last track stays the current one");
    }

    #[test]
    fn an_empty_list_is_not_a_queue() {
        assert!(Queue::new(Vec::new(), 0).is_none());
        assert!(Queue::new(tracks(2), 2).is_none(), "an index past the end has no track");
    }
}
