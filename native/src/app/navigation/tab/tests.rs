use super::{Arc, Loaded, Ordering, Preferences, Tab, desktop, jobs};
use desktop::jobs::ArchiveListing;
use qzip_core::engine::Entry;

fn fixture(version: &str) -> Box<Loaded> {
    let entries = Arc::new(vec![Entry {
        name: "note.txt".into(),
        size: 4,
        size_known: true,
        packed_size: 4,
        is_dir: false,
        encrypted: true,
        crc: String::new(),
        method: "store".into(),
        modified: String::new(),
        created: String::new(),
        accessed: String::new(),
        comment: String::new(),
        attributes: String::new(),
    }]);
    Box::new(Loaded::new(ArchiveListing {
        entries,
        details: Default::default(),
        archive_revision: Some(version.into()),
        header_encrypted: None,
        multi_volume: false,
        legacy_names: true,
        matched_password_id: None,
    }))
}

fn opening(tag: &str, encoding: u32) -> jobs::Opening {
    jobs::Opening {
        password: Some(tag.to_owned()),
        codepage: Some(encoding),
        ..Default::default()
    }
}

#[test]
fn refreshing_or_closing_a_tab_cannot_change_its_namesake() {
    let prefs = Preferences::default();
    let mut a = Tab::new(
        5,
        r"G:\a\data.zip".into(),
        opening("sample A", 936),
        fixture("old"),
        &prefs,
    );
    let mut b = Tab::new(
        6,
        r"G:\b\data.zip".into(),
        opening("sample B", 932),
        fixture("peer"),
        &prefs,
    );
    b.icons = true;
    b.icon_size = 212;
    b.browser_mut().select(0, false, false);
    let peer = b.target();
    let check_peer = || {
        let options = b.review().unwrap();
        assert_eq!(options.reviewed_archive.as_deref(), Some("peer"));
        assert_eq!(options.codepage, Some(932));
        assert!(options.password.as_deref() == Some("sample B"));
        assert_eq!(b.target(), peer);
        assert!(b.icons && b.icon_size == 212 && b.browser().selected(0));
    };
    assert_eq!(a.title.base, b.title.base);
    assert!(a.matches_listing(5, 0, &a.path));
    assert!(!a.matches_listing(6, 0, &a.path));
    assert!(!a.matches_listing(5, 0, &b.path));
    let first = a.target();
    a.mark_stale();
    assert!(!a.matches_listing(5, 0, &a.path));
    assert!(a.review().is_err());
    check_peer();
    let old = a.replace_listing(opening("sample C", 950), fixture("new"));
    assert_eq!(old.listing.archive_revision.as_deref(), Some("old"));
    let current = a.review().unwrap();
    assert!(current.password.as_deref() == Some("sample C"));
    assert_eq!(current.codepage, Some(950));
    assert_eq!(current.reviewed_archive.as_deref(), Some("new"));
    assert!(!first.same_ready_projection(a.target()));
    check_peer();
    let signal = a.generation.clone();
    let in_flight = signal.load(Ordering::Acquire);
    let expired = a.retire();
    assert_ne!(signal.load(Ordering::Acquire), in_flight);
    assert_eq!(expired.listing.archive_revision.as_deref(), Some("new"));
    drop(expired);
    check_peer();
}

#[test]
fn a_stale_refresh_never_matches_a_new_view_or_a_reopened_path() {
    let prefs = Preferences::default();
    let path = r"G:\a\data.zip";
    let mut tab = Tab::new(
        4,
        path.into(),
        opening("sample A", 65001),
        fixture("first"),
        &prefs,
    );
    tab.mark_stale();
    let first = tab.listing_epoch;
    tab.mark_stale();
    assert!(!tab.matches_listing(4, first, path));
    assert!(tab.matches_listing(4, tab.listing_epoch, path));
    drop(tab.retire());
    let reopened = Tab::new(
        9,
        path.into(),
        Default::default(),
        fixture("reopened"),
        &prefs,
    );
    assert!(!reopened.matches_listing(4, 0, path));
    assert!(reopened.review().unwrap().password.is_none());
    assert!(reopened.review().unwrap().codepage.is_none());
}
