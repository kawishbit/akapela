//! The stack behind the App's own Back and Forward buttons. Akapela's own,
//! rather than the browser's: the Desktop App's window has no back or forward
//! of its own to wrap, and the Web App moves between screens without leaving
//! its page. Truncated exactly the way a browser's history is whenever a link
//! is followed instead of one of the two buttons.

#[derive(Clone, Debug, PartialEq)]
pub struct NavigationHistory<T> {
    stack: Vec<T>,
    index: usize,
}

impl<T: Clone + PartialEq> NavigationHistory<T> {
    pub fn new(first: T) -> Self {
        NavigationHistory { stack: vec![first], index: 0 }
    }

    pub fn current(&self) -> &T {
        &self.stack[self.index]
    }

    pub fn can_go_back(&self) -> bool {
        self.index > 0
    }

    pub fn can_go_forward(&self) -> bool {
        self.index + 1 < self.stack.len()
    }

    /// A forward navigation to a new place: a link followed, not either
    /// button. Drops any entries ahead of here, the way a browser does when
    /// you follow a link after going back. Going to where it already is
    /// changes nothing, which is also what makes the buttons' own moves safe
    /// to report here.
    pub fn visit(&mut self, place: T) {
        if *self.current() == place {
            return;
        }
        self.stack.truncate(self.index + 1);
        self.stack.push(place);
        self.index = self.stack.len() - 1;
    }

    /// The place before this one, now current; `None` at the start.
    pub fn back(&mut self) -> Option<&T> {
        if !self.can_go_back() {
            return None;
        }
        self.index -= 1;
        Some(self.current())
    }

    /// The place after this one, now current; `None` at the end.
    pub fn forward(&mut self) -> Option<&T> {
        if !self.can_go_forward() {
            return None;
        }
        self.index += 1;
        Some(self.current())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn history(places: &[&'static str]) -> NavigationHistory<&'static str> {
        let mut history = NavigationHistory::new(places[0]);
        for place in &places[1..] {
            history.visit(place);
        }
        history
    }

    #[test]
    fn starts_with_the_first_place_and_nowhere_to_go() {
        let history = NavigationHistory::new("/");
        assert_eq!(*history.current(), "/");
        assert!(!history.can_go_back());
        assert!(!history.can_go_forward());
    }

    #[test]
    fn a_visit_moves_forward_and_allows_back() {
        let history = history(&["/", "/library"]);
        assert_eq!(*history.current(), "/library");
        assert!(history.can_go_back());
        assert!(!history.can_go_forward());
    }

    #[test]
    fn visiting_where_it_already_is_changes_nothing() {
        let mut history = history(&["/", "/library"]);
        let before = history.clone();
        history.visit("/library");
        assert_eq!(history, before);
    }

    #[test]
    fn back_then_forward_returns_to_the_same_place() {
        let mut history = history(&["/", "/library", "/tracks/1"]);
        assert_eq!(history.back(), Some(&"/library"));
        assert_eq!(history.back(), Some(&"/"));
        assert!(history.can_go_forward());
        assert_eq!(history.forward(), Some(&"/library"));
        assert_eq!(*history.current(), "/library");
    }

    #[test]
    fn the_ends_stay_put() {
        let mut history = history(&["/", "/library"]);
        assert_eq!(history.forward(), None);
        assert_eq!(*history.current(), "/library");
        history.back();
        assert_eq!(history.back(), None);
        assert_eq!(*history.current(), "/");
    }

    #[test]
    fn a_new_visit_after_going_back_drops_what_was_ahead() {
        let mut history = history(&["/", "/library", "/tracks/1"]);
        history.back();
        history.back();
        history.visit("/settings");
        assert_eq!(*history.current(), "/settings");
        assert!(!history.can_go_forward());
        assert_eq!(history.back(), Some(&"/"));
    }

    #[test]
    fn the_buttons_own_moves_reported_as_visits_change_nothing() {
        let mut history = history(&["/", "/library"]);
        let place = *history.back().unwrap();
        history.visit(place);
        assert!(history.can_go_forward());
    }
}
