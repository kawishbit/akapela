//! How the Library page lays its Tracks out: the view, the order, the filter
//! chips and the pages. The whole Library is already in hand (the import poll
//! needs all of it), so all of this is over a list, never another request.

use std::cmp::Ordering;

use serde::{Deserialize, Serialize};

use crate::{ImportState, SeparationState, Track};

/// Cover-art cards, or one Track per row.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LibraryView {
    #[default]
    Grid,
    List,
}

impl LibraryView {
    pub const ALL: [LibraryView; 2] = [LibraryView::Grid, LibraryView::List];
    pub fn as_str(self) -> &'static str {
        match self {
            LibraryView::Grid => "grid",
            LibraryView::List => "list",
        }
    }
    /// A stored view, or the grid when it is anything else.
    pub fn parse(text: &str) -> LibraryView {
        if text == "list" { LibraryView::List } else { LibraryView::Grid }
    }
}

/// Newest import first, which is how the Library is listed, or by title.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LibrarySort {
    #[default]
    Recent,
    Az,
}

impl LibrarySort {
    pub const ALL: [LibrarySort; 2] = [LibrarySort::Recent, LibrarySort::Az];
    pub fn as_str(self) -> &'static str {
        match self {
            LibrarySort::Recent => "recent",
            LibrarySort::Az => "az",
        }
    }
    /// A stored order, or newest first when it is anything else.
    pub fn parse(text: &str) -> LibrarySort {
        if text == "az" { LibrarySort::Az } else { LibrarySort::Recent }
    }
}

/// The filter chips. Each answers a question a singer asks of a long
/// Library: what can I sing over Stems right now, what is still being worked
/// on, and what went wrong and wants me.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum LibraryFilter {
    #[default]
    All,
    Stems,
    Working,
    Attention,
}

impl LibraryFilter {
    pub const ALL: [LibraryFilter; 4] =
        [LibraryFilter::All, LibraryFilter::Stems, LibraryFilter::Working, LibraryFilter::Attention];
    pub fn as_str(self) -> &'static str {
        match self {
            LibraryFilter::All => "all",
            LibraryFilter::Stems => "stems",
            LibraryFilter::Working => "working",
            LibraryFilter::Attention => "attention",
        }
    }
    pub fn parse(text: &str) -> LibraryFilter {
        LibraryFilter::ALL.into_iter().find(|f| f.as_str() == text).unwrap_or_default()
    }

    /// Whether `track` belongs under this chip.
    pub fn matches(self, track: &Track) -> bool {
        match self {
            LibraryFilter::All => true,
            LibraryFilter::Stems => {
                track.import_state == ImportState::Ready && track.separation_state == SeparationState::Ready
            }
            LibraryFilter::Working => {
                track.import_state == ImportState::Importing || track.separation_state == SeparationState::Separating
            }
            LibraryFilter::Attention => {
                track.import_state == ImportState::Failed || track.separation_state == SeparationState::Failed
            }
        }
    }
}

/// How many Tracks each chip would show, in `LibraryFilter::ALL` order.
pub fn library_filter_counts<'a>(tracks: impl IntoIterator<Item = &'a Track> + Clone) -> [usize; 4] {
    LibraryFilter::ALL.map(|filter| tracks.clone().into_iter().filter(|t| filter.matches(t)).count())
}

/// Tracks on one page. 60 fills whole rows at every grid width the page has
/// (2 to 6 columns), so no page ends on a ragged row.
pub const LIBRARY_PAGE_SIZE: usize = 60;

/// One page of a list.
#[derive(Clone, Debug, PartialEq)]
pub struct Page<T> {
    pub items: Vec<T>,
    /// The page shown: the one asked for, pulled back into range.
    pub page: usize,
    pub page_count: usize,
    /// The 1-based position of the first and last item shown, both 0 when empty.
    pub first: usize,
    pub last: usize,
    pub total: usize,
}

/// One page of `items`. A page past the end — after a delete or a narrower
/// search — shows the last one rather than nothing, and an empty list is a
/// single empty page.
pub fn paginate<T: Clone>(items: &[T], page: usize, size: usize) -> Page<T> {
    let total = items.len();
    let page_count = total.div_ceil(size).max(1);
    let shown = page.clamp(1, page_count);
    let start = (shown - 1) * size;
    let slice: Vec<T> = items.iter().skip(start).take(size).cloned().collect();
    Page {
        first: if slice.is_empty() { 0 } else { start + 1 },
        last: start + slice.len(),
        items: slice,
        page: shown,
        page_count,
        total,
    }
}

/// A page link, or a run of pages left out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageLink {
    Page(usize),
    Gap,
}

/// The pages to offer: the first, the last, and the current one with its
/// neighbours. A gap never stands in for a single page, since that page
/// takes the same room.
pub fn page_links(page: usize, page_count: usize) -> Vec<PageLink> {
    let mut wanted: Vec<usize> = [1, page.saturating_sub(1), page, page + 1, page_count]
        .into_iter()
        .filter(|n| (1..=page_count).contains(n))
        .collect();
    wanted.sort_unstable();
    wanted.dedup();
    let mut links = Vec::new();
    let mut previous = 0;
    for n in wanted {
        if n - previous == 2 {
            links.push(PageLink::Page(n - 1));
        } else if n - previous > 2 {
            links.push(PageLink::Gap);
        }
        links.push(PageLink::Page(n));
        previous = n;
    }
    links
}

/// The Library in `sort` order. `Recent` keeps the order it was listed in;
/// `Az` sorts by title ignoring case and accents, with numbers in number
/// order, so "Track 9" comes before "Track 10".
pub fn sort_library<T: AsRef<Track> + Clone>(tracks: &[T], sort: LibrarySort) -> Vec<T> {
    let mut sorted = tracks.to_vec();
    if sort == LibrarySort::Az {
        sorted.sort_by(|a, b| compare_titles(&a.as_ref().title, &b.as_ref().title));
    }
    sorted
}

impl AsRef<Track> for Track {
    fn as_ref(&self) -> &Track {
        self
    }
}

/// A letter without its accent, in lower case: what a base-sensitivity
/// collation compares.
fn fold(c: char) -> char {
    const FROM: &str = "àáâãäåāăąçćčďèéêëēĕėęěìíîïĩīĭįıñńňòóôõöøōŏőùúûüũūŭůűųýÿźżžšśşţťŕř";
    const TO: &str = "aaaaaaaaacccdeeeeeeeeeiiiiiiiiinnnooooooooouuuuuuuuuuyyzzzsssttrr";
    let lower = c.to_lowercase().next().unwrap_or(c);
    FROM.chars().position(|f| f == lower).and_then(|i| TO.chars().nth(i)).unwrap_or(lower)
}

/// Titles compared the way the singer reads them: case and accents aside,
/// and a run of digits as the number it is.
pub fn compare_titles(a: &str, b: &str) -> Ordering {
    let (mut a, mut b) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (a.peek().copied(), b.peek().copied()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let number = |chars: &mut std::iter::Peekable<std::str::Chars>| {
                    let mut digits = String::new();
                    while let Some(d) = chars.peek().copied().filter(char::is_ascii_digit) {
                        digits.push(d);
                        chars.next();
                    }
                    digits.trim_start_matches('0').to_owned()
                };
                let (x, y) = (number(&mut a), number(&mut b));
                match x.len().cmp(&y.len()).then_with(|| x.cmp(&y)) {
                    Ordering::Equal => {}
                    other => return other,
                }
            }
            (Some(x), Some(y)) => {
                match fold(x).cmp(&fold(y)) {
                    Ordering::Equal => {}
                    other => return other,
                }
                a.next();
                b.next();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::TrackId;

    fn track(title: &str, import: ImportState, separation: SeparationState) -> Track {
        let mut track: Track = serde_json::from_value(serde_json::json!({
            "id": title, "title": title, "artist": null, "durationMs": 1000, "coverPath": null,
            "sourceKind": "upload", "sourceRef": "", "importState": "ready", "separationState": "none",
            "backingSource": "original", "stemLevels": { "guideVocal": 0, "instrumental": 1 },
            "stemsModel": null, "adjustments": crate::Adjustments::default(), "song": null, "lyricsProvider": "lrclib", "lyricsOffsetMs": 0,
            "titleEdited": false, "artistEdited": false, "coverEdited": false, "createdAt": 0, "updatedAt": 0,
        }))
        .unwrap();
        track.id = TrackId(title.into());
        track.import_state = import;
        track.separation_state = separation;
        track
    }

    #[test]
    fn a_view_reads_back_and_anything_else_is_the_grid() {
        assert_eq!(LibraryView::parse("list"), LibraryView::List);
        assert_eq!(LibraryView::parse("grid"), LibraryView::Grid);
        assert_eq!(LibraryView::parse("table"), LibraryView::Grid);
    }

    #[test]
    fn a_page_slices_what_was_asked_for() {
        let items: Vec<u32> = (1..=25).collect();
        assert_eq!(
            paginate(&items, 2, 10),
            Page { items: (11..=20).collect(), page: 2, page_count: 3, first: 11, last: 20, total: 25 }
        );
        let last = paginate(&items, 3, 10);
        assert_eq!(last.items, vec![21, 22, 23, 24, 25]);
        assert_eq!((last.first, last.last), (21, 25));
    }

    #[test]
    fn a_page_out_of_range_is_pulled_back_in() {
        let items: Vec<u32> = (1..=25).collect();
        assert_eq!(paginate(&items, 9, 10).page, 3);
        assert_eq!(paginate(&items, 0, 10).page, 1);
        assert_eq!(
            paginate::<u32>(&[], 4, 10),
            Page { items: vec![], page: 1, page_count: 1, first: 0, last: 0, total: 0 }
        );
    }

    fn links(page: usize, count: usize) -> String {
        page_links(page, count)
            .iter()
            .map(|l| match l {
                PageLink::Page(n) => n.to_string(),
                PageLink::Gap => "…".into(),
            })
            .collect::<Vec<_>>()
            .join(" ")
    }

    #[test]
    fn page_links_list_every_page_when_there_are_few() {
        assert_eq!(links(1, 1), "1");
        assert_eq!(links(2, 5), "1 2 3 4 5");
    }

    #[test]
    fn page_links_leave_out_runs_in_the_middle() {
        assert_eq!(links(1, 10), "1 2 … 10");
        assert_eq!(links(5, 10), "1 … 4 5 6 … 10");
        assert_eq!(links(10, 10), "1 … 9 10");
    }

    #[test]
    fn page_links_show_a_single_left_out_page_rather_than_a_gap() {
        assert_eq!(links(4, 10), "1 2 3 4 5 … 10");
        assert_eq!(links(7, 10), "1 … 6 7 8 9 10");
    }

    #[test]
    fn the_filter_chips_sort_tracks_by_what_a_singer_asks() {
        use ImportState as I;
        use SeparationState as S;
        let plain = track("plain", I::Ready, S::None);
        let stems = track("stems", I::Ready, S::Ready);
        let importing = track("importing", I::Importing, S::None);
        let separating = track("separating", I::Ready, S::Separating);
        let failed_import = track("failedImport", I::Failed, S::None);
        let failed_separation = track("failedSeparation", I::Ready, S::Failed);
        let all = [
            plain,
            stems.clone(),
            importing.clone(),
            separating.clone(),
            failed_import.clone(),
            failed_separation.clone(),
        ];
        let under = |filter: LibraryFilter| all.iter().filter(|t| filter.matches(t)).cloned().collect::<Vec<_>>();
        assert_eq!(under(LibraryFilter::Stems), vec![stems]);
        assert_eq!(under(LibraryFilter::Working), vec![importing, separating]);
        assert_eq!(under(LibraryFilter::Attention), vec![failed_import, failed_separation]);
        assert_eq!(library_filter_counts(&all), [6, 1, 2, 2]);
        assert_eq!(LibraryFilter::parse("working"), LibraryFilter::Working);
        assert_eq!(LibraryFilter::parse("lyrics"), LibraryFilter::All);
    }

    #[test]
    fn recently_added_keeps_the_listed_order_and_a_to_z_reads_like_a_singer() {
        let list: Vec<Track> = ["banana", "Äpfel", "Track 10", "Track 9"]
            .into_iter()
            .map(|t| track(t, ImportState::Ready, SeparationState::None))
            .collect();
        let titles = |sort| sort_library(&list, sort).into_iter().map(|t| t.title).collect::<Vec<_>>();
        assert_eq!(titles(LibrarySort::Recent), ["banana", "Äpfel", "Track 10", "Track 9"]);
        assert_eq!(titles(LibrarySort::Az), ["Äpfel", "banana", "Track 9", "Track 10"]);
        assert_eq!(LibrarySort::parse("az"), LibrarySort::Az);
        assert_eq!(LibrarySort::parse("za"), LibrarySort::Recent);
    }
}
