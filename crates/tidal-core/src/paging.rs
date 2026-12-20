//! Long track lists arrive in batches: the first one opens the page, the next one is asked for
//! when the selection gets close to the end of what is loaded (infinite scroll).
//!
//! The offsets are the service's, not the number of rows: a batch can hold fewer tracks than were
//! asked for (the service leaves out tracks that are not available here), so the backend says
//! where the next batch starts ([`TrackPage::next`](crate::model::TrackPage::next)) and this only
//! remembers it.

/// How close to the last loaded row the selection gets before the next batch is asked for: about
/// two screens, so the rows are usually there before the selection reaches them.
pub const PREFETCH_ROWS: usize = 20;

/// Where a paged list stands: what to ask for next and whether that request is out.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Paging {
    /// Service offset of the next batch; `None` once the list is complete.
    next: Option<u32>,
    /// The batch asked for and not answered yet.
    pending: Option<u32>,
    /// A batch failed: nothing is asked again until the user moves (no request loop).
    paused: bool,
}

impl Paging {
    /// A list whose first batch has just arrived; `next` is where the following one starts.
    pub fn start(next: Option<u32>) -> Self {
        Paging { next, pending: None, paused: false }
    }

    /// The offset to ask for when the selection (`selected`, out of `len` loaded rows) is near the
    /// end; it is then pending, so it is asked only once.
    pub fn want(&mut self, selected: usize, len: usize) -> Option<u32> {
        if self.pending.is_some() || self.paused {
            return None;
        }
        let next = self.next?;
        if selected + PREFETCH_ROWS < len {
            return None;
        }
        self.pending = Some(next);
        Some(next)
    }

    /// Take the answer for `offset`. `false` for one nobody here asked for (a page opened again,
    /// or a copy of the page that did not ask): its rows must not be added.
    pub fn accept(&mut self, offset: u32, next: Option<u32>) -> bool {
        if self.pending != Some(offset) {
            return false;
        }
        self.pending = None;
        self.next = next;
        true
    }

    /// The batch at `offset` could not be loaded: stop asking until [`Paging::resume`].
    pub fn failed(&mut self, offset: u32) {
        if self.pending == Some(offset) {
            self.pending = None;
            self.paused = true;
        }
    }

    /// The user moved: a failed batch may be asked for again.
    pub fn resume(&mut self) {
        self.paused = false;
    }

    /// A batch is on its way.
    pub fn loading(&self) -> bool {
        self.pending.is_some()
    }

    /// The service has more rows than are loaded.
    pub fn has_more(&self) -> bool {
        self.next.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_next_batch_is_asked_for_near_the_end_and_only_once() {
        let mut p = Paging::start(Some(100));
        assert_eq!(p.want(0, 97), None, "far from the end");
        assert_eq!(p.want(80, 97), Some(100), "the offset is the service's, not the row count");
        assert_eq!(p.want(90, 97), None, "already asked");
        assert!(p.loading());
        assert!(p.accept(100, Some(200)));
        assert_eq!(p.want(180, 195), Some(200));
        assert!(p.accept(200, None));
        assert!(!p.has_more());
        assert_eq!(p.want(250, 250), None, "the list is complete");
    }

    #[test]
    fn an_answer_nobody_asked_for_is_refused() {
        let mut p = Paging::start(Some(100));
        assert!(!p.accept(100, Some(200)));
        p.want(99, 100);
        assert!(!p.accept(300, None));
        assert!(p.accept(100, Some(200)));
    }

    #[test]
    fn a_failed_batch_waits_for_the_user_to_move() {
        let mut p = Paging::start(Some(100));
        p.want(99, 100);
        p.failed(100);
        assert!(!p.loading());
        assert_eq!(p.want(99, 100), None);
        p.resume();
        assert_eq!(p.want(99, 100), Some(100));
    }
}
