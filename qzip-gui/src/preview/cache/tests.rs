//! All state is local. No registry, real credentials, archive, codec, or
//! process-wide cache is used, even if another preview test runs concurrently.
use super::super::{
    cached_bytes, check_image_budget, IMAGE_LIMIT, PIXEL_MEMORY_LIMIT, TEXT_LIMIT,
    THUMBNAIL_SOURCE_CACHE_LIMIT,
};
use super::*;
use qzip_core::engine::PreviewRevision;

fn identity() -> Identity {
    Identity {
        format_policy: "fixture-a".into(),
        path: "memory.zip".into(),
        len: 80,
        modified: 17,
        volume: 13,
        index: 4,
        password: 1,
        codepage: Some(65001),
        revision: Some(PreviewRevision::Digest([1; 32])),
        volatile: 0,
    }
}

fn warm() -> ArchiveCache {
    let mut cache = ArchiveCache {
        epoch: 7,
        identity: identity(),
        raw: VecDeque::new(),
        raw_bytes: 0,
    };
    cache.store("warm", b"ab", CACHE_LIMIT, false);
    cache
}

#[test]
fn retention_checks_exact_normal_minimized_and_thumbnail_limits() {
    const MIB: usize = 1024 * 1024;
    assert_eq!(CACHE_LIMIT, 64 * MIB);
    assert_eq!(MINIMIZED_CACHE_LIMIT, 4 * MIB);
    assert_eq!(THUMBNAIL_SOURCE_CACHE_LIMIT, MIB);
    assert_eq!(TEXT_LIMIT, 2 * MIB as u64);
    assert_eq!(IMAGE_LIMIT, 32 * MIB as u64);
    // The real pre-insertion check can exercise both sides of the limit
    // without allocating a 64 MiB member or changing window visibility.
    for (limit, minimized) in [(CACHE_LIMIT, false), (MINIMIZED_CACHE_LIMIT, true)] {
        let mut cache = warm();
        assert!(!cache.reserve(limit + 1, CACHE_LIMIT, minimized));
        assert!(cache.reserve(limit - 2, CACHE_LIMIT, minimized));
        assert_eq!(cache.raw_bytes, 2);
        assert!(cache.reserve(limit - 1, CACHE_LIMIT, minimized));
        assert_eq!(cache.raw_bytes, 0);
        assert!(cache.raw.is_empty());
        assert!(cache.reserve(limit, CACHE_LIMIT, minimized));
        assert!(cache.reserve(MIB, THUMBNAIL_SOURCE_CACHE_LIMIT, minimized));
        assert!(!cache.reserve(MIB + 1, THUMBNAIL_SOURCE_CACHE_LIMIT, minimized));
    }
}

#[test]
fn member_count_and_prefix_reads_keep_lru_order_and_full_bytes() {
    let mut cache = warm();
    for i in 1..64 {
        cache.store(&i.to_string(), b"x", CACHE_LIMIT, false);
    }
    assert_eq!(cache.raw.len(), 64);
    assert_eq!(cached_bytes(&mut cache, "warm", 1, false), None);
    assert_eq!(
        cached_bytes(&mut cache, "warm", 1, true),
        Some((b"a".to_vec(), true))
    );
    cache.store("new", b"xyz", CACHE_LIMIT, false);
    assert_eq!(cache.raw.len(), 64);
    assert_eq!(cache.raw_bytes, 2 + 62 + 3);
    assert_eq!(cached_bytes(&mut cache, "1", 1, false), None);
    assert_eq!(
        cached_bytes(&mut cache, "warm", 2, false),
        Some((b"ab".to_vec(), false))
    );
}

#[test]
fn decoder_limits_accept_the_boundary_before_allocation() {
    assert_eq!(PIXEL_MEMORY_LIMIT, 192 * 1024 * 1024);
    let rgba16 = 6144 * 4096 * 8;
    assert_eq!(rgba16, PIXEL_MEMORY_LIMIT);
    assert!(check_image_budget(6144, 4096, rgba16).is_ok());
    assert!(check_image_budget(6144, 4096, rgba16 + 1).is_err());
    assert!(check_image_budget(40_000, 1000, 160_000_000).is_ok());
    for (width, height) in [(0, 1), (1, 0), (40_001, 1), (1, 40_001), (40_000, 1001)] {
        assert!(check_image_budget(width, height, 1).is_err());
    }
}

#[test]
fn owner_policy_credential_codepage_and_revision_partition_the_same_member() {
    for (epoch, next) in [
        (8, identity()),
        (
            7,
            Identity {
                format_policy: "fixture-b".into(),
                ..identity()
            },
        ),
        (
            7,
            Identity {
                password: 2,
                ..identity()
            },
        ),
        (
            7,
            Identity {
                codepage: Some(936),
                ..identity()
            },
        ),
        (
            7,
            Identity {
                revision: Some(PreviewRevision::Digest([2; 32])),
                ..identity()
            },
        ),
    ] {
        let mut slot = Some(warm());
        let request = Request::begin(&mut slot, epoch, next, &["warm"]);
        assert!(!request.all_cached());
        assert!(request.cache.raw.is_empty());
        assert_eq!(request.cache.raw_bytes, 0);
    }
    let mut slot = Some(warm());
    let volatile = Identity {
        revision: None,
        volatile: 1,
        ..identity()
    };
    let request = Request::begin(&mut slot, 7, volatile, &["warm"]);
    request
        .cache
        .store("warm", b"not reusable", CACHE_LIMIT, false);
    assert!(request.cache.raw.is_empty());
}

#[test]
fn cancellation_or_policy_change_during_final_review_rolls_back_only_new_members() {
    let mut slot = Some(warm());
    for failure in ["decode", "stopped", "retired", "policy"] {
        let epoch = AtomicU64::new(7);
        let stop = AtomicBool::new(false);
        let current = || current(7, &epoch, &stop);
        let request = Request::begin(&mut slot, 7, identity(), &["warm", "a", "b"]);
        assert!(!request.all_cached());
        request.cache.store("a", b"first", CACHE_LIMIT, false);
        // Reading a pre-existing hit moves it past the tentative entry.
        assert!(cached_bytes(request.cache, "warm", 2, false).is_some());
        request.cache.store("b", b"second", CACHE_LIMIT, false);
        if failure == "decode" {
            drop(request);
        } else {
            let result = request.finish("rendered", current, || {
                match failure {
                    "stopped" => stop.store(true, Ordering::Release),
                    "retired" => epoch.store(8, Ordering::SeqCst),
                    "policy" => return Err("fixture rejection".into()),
                    _ => unreachable!(),
                }
                Ok(())
            });
            assert!(result.is_err());
        }
        let cache = slot.as_ref().unwrap();
        assert_eq!(cache.raw.len(), 1);
        assert_eq!(cache.raw_bytes, 2);
        assert_eq!(cache.raw[0].0, "warm");
        assert_eq!(cache.raw[0].1, b"ab");
    }
}

#[test]
fn successful_fill_is_reusable_but_a_stopped_hit_never_releases_output() {
    let mut slot = None;
    let request = Request::begin(&mut slot, 7, identity(), &["a"]);
    request.cache.store("a", b"ok", CACHE_LIMIT, false);
    let ok = || Ok(());
    assert_eq!(request.finish("current", ok, ok).unwrap(), "current");

    let hit = Request::begin(&mut slot, 7, identity(), &["a"]);
    assert!(hit.all_cached());
    let bytes = cached_bytes(hit.cache, "a", 2, false).unwrap().0;
    let stopped = AtomicBool::new(true);
    let epoch = AtomicU64::new(7);
    assert!(hit
        .finish(bytes, || current(7, &epoch, &stopped), || unreachable!())
        .is_err());
}
