//! Synthetic listing metadata only. No archives, credentials or I/O.
use super::*;

fn file(name: &str, method: &str) -> Entry {
    Entry {
        name: name.into(),
        size: 7,
        size_known: true,
        packed_size: 7,
        is_dir: false,
        crc: String::new(),
        encrypted: !method.is_empty(),
        modified: String::new(),
        created: String::new(),
        accessed: String::new(),
        method: format!("{method} Store"),
        comment: String::new(),
        attributes: String::new(),
    }
}

fn aes256(before: &[(&str, u8)]) -> Protection {
    Protection {
        original: before
            .iter()
            .map(|&(key, rank)| {
                (
                    key.to_owned(),
                    Original {
                        rank,
                        size: Some(7),
                        crc: None,
                    },
                )
            })
            .collect(),
        method: Some(("AES256", 4)),
        headers: false,
        password: true,
    }
}

#[test]
fn add_checks_selected_strength_for_plain_and_weaker_replacements() {
    for rank in [0, 2] {
        let review = aes256(&[("资料/old.txt", rank)]);
        let verify = |method| {
            review.verify_entries(
                vec![file(r"资料\OLD.txt", method)],
                UpdateMode::Add,
                |key| {
                    assert_eq!(key, "资料/old.txt");
                    false
                },
            )
        };
        for method in ["", "ZipCrypto", "AES-128", "AES-192"] {
            assert!(verify(method).is_err());
        }
        verify("AES-256").unwrap();
    }
}

#[test]
fn add_respects_skipped_and_unselected_paths_without_downgrading_them() {
    let review = aes256(&[("a/old", 0), ("b/old", 0), ("kept", 2)]);
    let verify = |replacement, kept, renamed| {
        let files = vec![
            file("a/old", replacement),
            file("b/old", ""),
            file("kept", kept),
            file("b/old (2)", renamed),
        ];
        review.verify_entries(files, UpdateMode::Add, |key| {
            matches!(key, "b/old" | "kept")
        })
    };
    verify("AES-256", "AES-128", "AES-256").unwrap();
    assert!(verify("", "AES-128", "AES-256").is_err());
    assert!(verify("AES-256", "ZipCrypto", "AES-256").is_err());
    assert!(verify("AES-256", "AES-128", "AES-128").is_err());
}

#[test]
fn conditional_modes_allow_retention_and_still_enforce_existing_protection() {
    let review = aes256(&[("public", 0), ("sealed", 2)]);
    for mode in [UpdateMode::Update, UpdateMode::Fresh, UpdateMode::Sync] {
        let verify = |files| review.verify_entries(files, mode, |_| false);
        let public = file("public", "");
        let sealed = file("sealed", "AES-128");
        verify(vec![public.clone(), sealed.clone()]).unwrap();
        assert!(verify(vec![public.clone(), file("sealed", "")]).is_err());
        assert!(verify(vec![public.clone(), sealed.clone(), sealed.clone()]).is_err());
        assert!(verify(vec![public.clone(), sealed, file("new", "AES-128")]).is_err());
        // Sync deletion approval is independently checked against its plan.
        assert_eq!(verify(vec![public]).is_ok(), mode == UpdateMode::Sync);
    }
}

#[test]
fn empty_data_block_exception_never_weakens_an_old_member_or_zip() {
    let empty = Entry {
        size: 0,
        ..file("empty", "")
    };
    let mut review = aes256(&[("empty", 0)]);
    let verify = |p: &Protection, entry| p.verify_entries(vec![entry], UpdateMode::Add, |_| false);
    assert!(verify(&review, empty.clone()).is_err());
    review.method = None;
    verify(&review, empty.clone()).unwrap();
    assert!(verify(&review, file("empty", "")).is_err());
    assert!(verify(
        &review,
        Entry {
            size_known: false,
            ..empty.clone()
        }
    )
    .is_err());
    review.original.get_mut("empty").unwrap().rank = 1;
    assert!(verify(&review, empty).is_err());
}

#[test]
fn conditional_rewrites_require_the_selected_method_when_change_is_visible() {
    let mut review = aes256(&[("entry", 0)]);
    review.original.get_mut("entry").unwrap().crc = Some(0xA1B2C3D4);
    for mode in [UpdateMode::Update, UpdateMode::Fresh, UpdateMode::Sync] {
        let verify = |method, size, crc: &str| {
            let entry = Entry {
                size,
                crc: crc.to_owned(),
                ..file("entry", method)
            };
            review.verify_entries(vec![entry], mode, |_| false)
        };
        verify("", 7, "a1b2c3d4").unwrap();
        verify("", 7, "").unwrap();
        assert!(verify("", 8, "").is_err());
        assert!(verify("", 7, "00000000").is_err());
        assert!(verify("AES-128", 7, "").is_err());
        verify("AES-256", 8, "").unwrap();
        verify("AES-256", 7, "00000000").unwrap();
    }
}

#[test]
fn conditional_upgrade_leaves_untouched_members_at_their_original_strength() {
    let review = aes256(&[("first", 2), ("second", 2)]);
    let verify = |method, size| {
        let changed = Entry {
            size,
            ..file("second", method)
        };
        review.verify_entries(
            vec![file("first", "AES-128"), changed],
            UpdateMode::Update,
            |_| false,
        )
    };
    verify("AES-128", 7).unwrap();
    assert!(verify("AES-128", 10).is_err());
    assert!(verify("AES-192", 7).is_err());
    verify("AES-256", 10).unwrap();
}
