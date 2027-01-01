//! The pages the user visited, with a way back and forward as in a browser.

use crate::models::search::SearchFilter;
use crate::models::track::Track;
use crate::ui::views::LibraryTab;

/// Older steps are forgotten beyond this many.
const MAX_STEPS: usize = 100;

/// A page, with what is open on it.
#[derive(Debug, Clone)]
pub enum Place {
    /// With the chosen category.
    Discover(String),
    Search {
        query: String,
        filter: SearchFilter,
    },
    Library(LibraryTab),
    Playlist(u64),
    Artist(u64),
    Track(Box<Track>),
    Upload,
    Settings,
}

impl Place {
    /// The search page before anything is typed.
    pub fn empty_search() -> Self {
        Self::Search {
            query: String::new(),
            filter: SearchFilter::All,
        }
    }

    /// Typing a longer word or switching its filter is still the same search.
    fn refines(&self, earlier: &Self) -> bool {
        match (self, earlier) {
            (Self::Search { query: new, .. }, Self::Search { query: old, .. }) => {
                !new.is_empty()
                    && !old.is_empty()
                    && (new.starts_with(old.as_str()) || old.starts_with(new.as_str()))
            }
            _ => false,
        }
    }
}

impl PartialEq for Place {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Discover(a), Self::Discover(b)) => a == b,
            (
                Self::Search { query, filter },
                Self::Search {
                    query: other_query,
                    filter: other_filter,
                },
            ) => query == other_query && filter == other_filter,
            (Self::Library(a), Self::Library(b)) => a == b,
            (Self::Playlist(a), Self::Playlist(b)) | (Self::Artist(a), Self::Artist(b)) => a == b,
            (Self::Track(a), Self::Track(b)) => a.id == b.id,
            (Self::Upload, Self::Upload) | (Self::Settings, Self::Settings) => true,
            _ => false,
        }
    }
}

/// Never empty: there is always a current page.
#[derive(Debug)]
pub struct History {
    places: Vec<Place>,
    current: usize,
}

impl History {
    pub fn new(start: Place) -> Self {
        Self {
            places: vec![start],
            current: 0,
        }
    }

    pub fn current(&self) -> &Place {
        &self.places[self.current]
    }

    /// Notes that `place` is open now. Opening the current page again changes nothing, so pages
    /// reached with `back` and `forward` may report themselves like any other.
    pub fn visit(&mut self, place: Place) {
        if *self.current() == place {
            return;
        }
        self.places.truncate(self.current + 1);
        if place.refines(self.current()) {
            self.places[self.current] = place;
            return;
        }
        self.places.push(place);
        if self.places.len() > MAX_STEPS {
            self.places.remove(0);
        }
        self.current = self.places.len() - 1;
    }

    pub fn back(&mut self) -> Option<Place> {
        self.current = self.current.checked_sub(1)?;
        Some(self.current().clone())
    }

    pub fn forward(&mut self) -> Option<Place> {
        if self.current + 1 >= self.places.len() {
            return None;
        }
        self.current += 1;
        Some(self.current().clone())
    }

    /// Drops a page that no longer exists, e.g. a deleted playlist.
    pub fn forget(&mut self, gone: &Place) {
        let mut kept: Vec<Place> = Vec::with_capacity(self.places.len());
        let mut current = 0;
        for (index, place) in std::mem::take(&mut self.places).into_iter().enumerate() {
            // Without the page between them, two equal neighbours are one step
            if place != *gone && kept.last() != Some(&place) {
                kept.push(place);
            }
            if index == self.current {
                current = kept.len().saturating_sub(1);
            }
        }
        if kept.is_empty() {
            kept.push(Place::Library(LibraryTab::Likes));
        }
        self.places = kept;
        self.current = current;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn search(query: &str) -> Place {
        Place::Search {
            query: query.into(),
            filter: SearchFilter::All,
        }
    }

    fn history(places: &[Place]) -> History {
        let mut history = History::new(places[0].clone());
        for place in &places[1..] {
            history.visit(place.clone());
        }
        history
    }

    #[test]
    fn goes_back_and_forward_like_a_browser() {
        let mut h = history(&[Place::Settings, Place::Artist(1), Place::Playlist(2)]);
        assert_eq!(h.forward(), None);
        assert_eq!(h.back(), Some(Place::Artist(1)));
        h.visit(Place::Artist(1)); // The page reports that it opened
        assert_eq!(h.forward(), Some(Place::Playlist(2)));
        assert_eq!(h.back(), Some(Place::Artist(1)));
        assert_eq!(h.back(), Some(Place::Settings));
        assert_eq!(h.back(), None);
        // Going somewhere else ends the way forward
        h.visit(Place::Upload);
        assert_eq!(h.forward(), None);
        assert_eq!(h.back(), Some(Place::Settings));
    }

    #[test]
    fn a_half_typed_search_is_not_a_step() {
        let mut h = history(&[
            Place::empty_search(),
            search("da"),
            search("daft"),
            search("daft punk"),
            Place::empty_search(),
            search("justice"),
        ]);
        assert_eq!(h.back(), Some(Place::empty_search()));
        assert_eq!(h.back(), Some(search("daft punk")));
        assert_eq!(h.back(), Some(Place::empty_search()));
        assert_eq!(h.back(), None);
    }

    #[test]
    fn deleted_playlists_are_skipped() {
        let list = Place::Library(LibraryTab::Playlists);
        let mut h = history(&[
            Place::Settings,
            list.clone(),
            Place::Playlist(2),
            list.clone(),
            Place::Playlist(2),
        ]);
        h.forget(&Place::Playlist(2));
        assert_eq!(h.current(), &list);
        assert_eq!(h.forward(), None);
        assert_eq!(h.back(), Some(Place::Settings));
    }

    #[test]
    fn long_histories_lose_their_oldest_steps() {
        let places: Vec<_> = (0..MAX_STEPS as u64 + 5).map(Place::Artist).collect();
        let mut h = history(&places);
        assert_eq!(h.current(), places.last().unwrap());
        let mut steps = 0;
        while h.back().is_some() {
            steps += 1;
        }
        assert_eq!(steps, MAX_STEPS - 1);
    }
}
