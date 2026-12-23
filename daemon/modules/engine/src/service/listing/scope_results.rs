use crate::model::Entry;

use crate::service::listing::{ListOptions, ListingSource, MergedPage, MergedSources, ScopeLocation};

/// An Entry of a Scope's listing, with the Library it is in.
#[derive(Debug, Clone, PartialEq)]
pub struct ScopeEntry {
    pub library_id: String,
    pub entry: Entry,
}

/// A page of a Scope's listing in the orders cut from snapshots, with what the response says about the locations.
#[derive(Debug, Clone, PartialEq)]
pub struct ScopeListing {
    pub entries: Vec<ScopeEntry>,
    pub total_count: u64,
    pub offset: u64,
    /// The identifiers of the locations' listings joined with commas.
    pub snapshot: String,
    /// The locations whose listing reached `recursive_max_entries`, as they were given.
    pub cut_off_locations: Vec<ScopeLocation>,
    /// The locations the name index would answer from a local folder, which were walked because the index was not usable or failed meanwhile.
    pub walked_locations: Vec<ScopeLocation>,
    /// The locations that do not exist, as they were given.
    pub missing_locations: Vec<ScopeLocation>,
}

/// The listings of the locations of a Scope as one sequence in sort order, with ties in the order of the locations.
pub struct ScopeResults {
    merged: MergedSources,
    missing: Vec<ScopeLocation>,
}

impl ScopeResults {
    /// `sources` are the locations that add Entries in the order they were given, and `missing` the locations that do not exist.
    pub fn new(sources: Vec<ListingSource>, missing: Vec<ScopeLocation>) -> Self {
        Self {
            merged: MergedSources::new(sources),
            missing,
        }
    }

    /// The page at `options`' `offset`, sorted by its sort, with at most `limit` Entries. The conditions are the sources' own.
    pub fn page(&self, options: &ListOptions) -> ScopeListing {
        self.listing(self.merged.page(options))
    }

    /// Finds the position of the Entry at the Library-relative `path` of `library_id` and cuts the page that holds it at a multiple of `limit`.
    pub fn locate(&self, options: &ListOptions, library_id: &str, path: &str) -> Option<ScopeListing> {
        self.merged.locate(options, library_id, path).map(|page| self.listing(page))
    }

    fn listing(&self, page: MergedPage) -> ScopeListing {
        let sources = self.merged.sources();
        let locations = |keep: fn(&ListingSource) -> bool| sources.iter().filter(|source| keep(source)).map(|source| source.location().clone()).collect::<Vec<_>>();
        ScopeListing {
            entries: page
                .entries
                .into_iter()
                .map(|merged| ScopeEntry {
                    library_id: sources[merged.source].library_id().to_string(),
                    entry: merged.entry,
                })
                .collect(),
            total_count: page.total_count,
            offset: page.offset,
            snapshot: self.merged.snapshot_id(),
            cut_off_locations: locations(ListingSource::is_cut_off),
            walked_locations: locations(ListingSource::is_walked),
            missing_locations: self.missing.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use omnius_core_base::clock::Clock as _;

    use super::*;
    use crate::service::listing::{
        ListingEntries, ListingSnapshot,
        test_support::{Conditions, clock, entry, file, folder, location, snapshot, snapshots, values, walked},
    };

    fn options(offset: u64, limit: u32, query: Option<&str>) -> ListOptions {
        let conditions = Conditions {
            recursive: true,
            query,
            offset,
            limit: Some(limit),
            ..Default::default()
        };
        conditions.options()
    }

    fn entries(names: &[&str]) -> ListingEntries {
        walked(names.iter().map(|name| entry(name)).collect())
    }

    fn locations(values: &[&str]) -> Vec<ScopeLocation> {
        values.iter().map(|value| location(value)).collect()
    }

    fn keys(listing: &ScopeListing) -> Vec<String> {
        listing.entries.iter().map(|scoped| format!("{}:{}", scoped.library_id, scoped.entry.name)).collect()
    }

    /// Three locations: two in library `a`, and one in `b` that has the same names as the first of `a`.
    async fn three_locations() -> (ScopeResults, Vec<Arc<ListingSnapshot>>) {
        let (_dir, snapshots) = snapshots(Default::default(), clock()).await;
        let first = snapshot(&snapshots, "a", "/x", entries(&["3.png", "1.png", "same.png"])).await;
        let second = snapshot(&snapshots, "a", "/y", entries(&["2.png", "10.png"])).await;
        let other = snapshot(&snapshots, "b", "/", entries(&["same.png", "4.png"])).await;
        let sources = vec![
            ListingSource::new(location("a/x"), first.clone(), options(0, 1, None), true),
            ListingSource::new(location("a/y"), second.clone(), options(0, 1, None), true),
            ListingSource::new(location("b"), other.clone(), options(0, 1, None), true),
        ];
        (ScopeResults::new(sources, vec![]), vec![first, second, other])
    }

    #[tokio::test]
    async fn merges_locations_of_one_library_and_of_two_in_sort_order_with_ties_in_location_order() {
        let (results, snapshots) = three_locations().await;
        let all = results.page(&options(0, 100, None));
        assert_eq!(
            keys(&all),
            ["a:1.png", "a:2.png", "a:3.png", "b:4.png", "a:10.png", "a:same.png", "b:same.png"],
            "natural order, and the same name in location order"
        );
        assert_eq!((all.total_count, all.offset), (7, 0));
        assert_eq!(all.snapshot, snapshots.iter().map(|snapshot| snapshot.id().to_string()).collect::<Vec<_>>().join(","));

        // One location of one Library, and the same two Libraries with their locations in the other order.
        let one = ScopeResults::new(vec![ListingSource::new(location("a/y"), snapshots[1].clone(), options(0, 1, None), true)], vec![]);
        assert_eq!(keys(&one.page(&options(0, 100, None))), ["a:2.png", "a:10.png"]);
        let reversed = ScopeResults::new(
            vec![
                ListingSource::new(location("b"), snapshots[2].clone(), options(0, 1, None), true),
                ListingSource::new(location("a/x"), snapshots[0].clone(), options(0, 1, None), true),
            ],
            vec![],
        );
        assert_eq!(keys(&reversed.page(&options(0, 100, None))), ["a:1.png", "a:3.png", "b:4.png", "b:same.png", "a:same.png"]);
    }

    #[tokio::test]
    async fn pages_neither_repeat_nor_skip_entries() {
        let (results, _) = three_locations().await;
        let all = keys(&results.page(&options(0, 100, None)));
        for limit in 1..=5 {
            let mut joined = Vec::new();
            for offset in (0..10).step_by(limit as usize) {
                let page = results.page(&options(offset, limit, None));
                assert_eq!((page.total_count, page.offset), (7, offset));
                joined.extend(keys(&page));
            }
            assert_eq!(joined, all, "limit {limit}");
        }
        assert!(results.page(&options(50, 3, None)).entries.is_empty());
    }

    #[tokio::test]
    async fn the_conditions_of_a_source_limit_the_merge() {
        let (_, snapshots) = three_locations().await;
        // Each source carries its own conditions: the location of `b` has a name condition, and the locations of `a` have none.
        let results = ScopeResults::new(
            vec![
                ListingSource::new(location("a/x"), snapshots[0].clone(), options(0, 1, None), true),
                ListingSource::new(location("b"), snapshots[2].clone(), options(0, 1, Some("same")), true),
            ],
            vec![],
        );
        let page = results.page(&options(0, 100, None));
        assert_eq!(keys(&page), ["a:1.png", "a:3.png", "a:same.png", "b:same.png"]);
        assert_eq!(page.total_count, 4);
    }

    #[tokio::test]
    async fn locate_returns_the_page_of_the_offset_it_gives_in_every_order() {
        let (_dir, snapshots) = snapshots(Default::default(), clock()).await;
        let sized = |name: &str, size: u64| {
            let mut entry = entry(name);
            entry.metadata.size = size;
            entry.metadata.modified_at = Some(clock().now() - jiff::SignedDuration::from_hours(size as i64));
            entry
        };
        let a = snapshot(
            &snapshots,
            "a",
            "/",
            walked(vec![folder("dir"), sized("3.png", 1), file("pack.zip", true), sized("same.png", 5)]),
        )
        .await;
        let b = snapshot(&snapshots, "b", "/", walked(vec![sized("same.png", 5), folder("dir"), sized("2.png", 3)])).await;
        for sort in ["name", "kind", "size", "modified_at"] {
            for order in ["asc", "desc"] {
                for (folders_first, limit) in [(false, 1), (true, 2), (false, 3), (true, 7)] {
                    let conditions = Conditions {
                        folders_first,
                        sort: Some(sort),
                        order: Some(order),
                        limit: Some(limit),
                        ..Default::default()
                    };
                    let source = |library, snapshot: &Arc<ListingSnapshot>| ListingSource::new(location(library), snapshot.clone(), conditions.options(), true);
                    let results = ScopeResults::new(vec![source("a", &a), source("b", &b)], vec![]);
                    let all = results.page(&Conditions { limit: None, ..conditions }.options()).entries;
                    assert_eq!(all.len(), 7);
                    for (position, target) in all.iter().enumerate() {
                        let found = results.locate(&conditions.options(), &target.library_id, &target.entry.path).expect("a position");
                        let offset = position as u64 / limit as u64 * limit as u64;
                        assert_eq!(found.offset, offset);
                        assert_eq!(found, results.page(&Conditions { offset, ..conditions }.options()));
                        assert_eq!(&found.entries[position - offset as usize], target, "{sort} {order} {folders_first} {limit}");
                    }
                }
            }
        }
    }

    #[tokio::test]
    async fn an_entry_outside_the_sequence_has_no_position() {
        let (results, snapshots) = three_locations().await;
        assert!(results.locate(&options(0, 2, None), "a", "/missing.png").is_none());
        assert!(results.locate(&options(0, 2, None), "c", "/1.png").is_none());
        assert!(results.locate(&options(0, 2, None), "a", "/").is_none(), "the root of a Library is not in the sequence");
        let source = ListingSource::new(location("b"), snapshots[2].clone(), options(0, 1, Some("same")), true);
        let filtered = ScopeResults::new(vec![source], vec![]);
        assert!(filtered.locate(&options(0, 2, None), "b", "/4.png").is_none(), "an Entry outside the Filter");
        assert!(filtered.locate(&options(0, 2, None), "b", "/same.png").is_some());
    }

    #[tokio::test]
    async fn lists_the_locations_cut_off_walked_and_missing() {
        let (_dir, snapshots) = snapshots(Default::default(), clock()).await;
        let name = Some("png");
        // A recursive listing with a name condition, which the index answers from a local folder, so a walk of it is named. One cut off, one answered by the index.
        let walked = snapshot(&snapshots, "a", "/walked", entries(&["w.png"])).await;
        let cut_off = snapshot(
            &snapshots,
            "a",
            "/cut",
            ListingEntries {
                truncated: true,
                ..entries(&["c.png"])
            },
        )
        .await;
        let indexed = snapshot(&snapshots, "a", "/indexed", ListingEntries::from_index(vec![entry("i.png")], false, false)).await;
        // A location that is an archive is always walked, and a listing without a condition is walked as intended, so neither is named.
        let archive = snapshot(&snapshots, "a", "/pack.7z", entries(&["p.png"])).await;
        let plain = snapshot(&snapshots, "b", "/", entries(&["n.png"])).await;
        let sources = vec![
            ListingSource::new(location("a/walked"), walked, options(0, 1, name), true),
            ListingSource::new(location("a/cut"), cut_off, options(0, 1, name), true),
            ListingSource::new(location("a/indexed"), indexed, options(0, 1, name), true),
            ListingSource::new(location("a/pack.7z"), archive, options(0, 1, name), false),
            ListingSource::new(location("b"), plain, options(0, 1, None), true),
        ];
        let results = ScopeResults::new(sources, locations(&["gone/x", "a/deleted"]));
        let page = results.page(&options(0, 100, name));
        assert_eq!(values(&page.cut_off_locations), ["a/cut"]);
        assert_eq!(values(&page.walked_locations), ["a/walked", "a/cut"], "a cut-off walk is a walk too");
        assert_eq!(values(&page.missing_locations), ["gone/x", "a/deleted"]);
        assert_eq!(page.total_count, 5, "the location without the name condition lists its Entry too");
        // The lists are the same on every page, not only the first.
        assert_eq!(values(&results.page(&options(3, 1, name)).missing_locations), ["gone/x", "a/deleted"]);
        assert_eq!(values(&results.locate(&options(0, 1, name), "a", "/p.png").expect("found").cut_off_locations), ["a/cut"]);
    }

    #[tokio::test]
    async fn a_scope_with_every_location_missing_is_empty_and_names_them_all() {
        let results = ScopeResults::new(vec![], locations(&["a/x", "b"]));
        let page = results.page(&options(0, 10, None));
        assert!(page.entries.is_empty());
        assert_eq!((page.total_count, page.offset), (0, 0));
        assert_eq!(values(&page.missing_locations), ["a/x", "b"]);
        assert!(page.cut_off_locations.is_empty() && page.walked_locations.is_empty());
        assert!(results.locate(&options(0, 10, None), "a", "/x.png").is_none());
    }
}
