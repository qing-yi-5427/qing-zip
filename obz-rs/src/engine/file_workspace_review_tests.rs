//! No actual transfers. Tests use plain metadata readers and a fake proof.
use super::*;
use crate::private_stage::LocalOutputProof;

struct NoPublication;

impl LocalOutputProof for NoPublication {
    fn verify(&self, _: &File) -> Result<Vec<u8>, String> {
        panic!("this test must not publish or verify a data stream")
    }
}

#[test]
fn cached_conflict_must_match_even_if_directory_revision_is_unchanged() {
    let mut review = ReviewedTargets {
        root: "root".into(),
        files: HashMap::new(),
        merged: HashMap::new(),
    };
    let name = Path::new("Report.TXT");
    assert_eq!(review.approved(name), None);
    review.files.insert(
        "report.txt".into(),
        Version {
            fingerprint: [5; 32],
            row: "old".into(),
        },
    );
    let mut item = LocalEntry {
        name: "REPORT.TXT".into(),
        is_dir: false,
        linked: false,
        size: 8,
        revision: "old".into(),
        path: "unused".into(),
    };
    assert_eq!(review.approved(name), Some([5; 32]));
    assert_eq!(review.approved(Path::new("new.txt")), None);
    assert_eq!(review.approved(Path::new("sub/report.txt")), None);
    assert!(review.matches_listing("root", [&item].into_iter()));
    assert!(!review.matches_listing("other", [&item].into_iter()));
    item.revision = "new".into();
    assert!(!review.matches_listing("root", [&item].into_iter()));
}

#[test]
fn worker_rechecks_projected_files_before_publication_and_before_rename() {
    let test = tempfile::tempdir().unwrap();
    let left = test.path().join("in");
    let right = test.path().join("out");
    fs::create_dir(&left).unwrap();
    fs::create_dir(&right).unwrap();
    let name = Path::new("report.txt");
    let source = left.join(name);
    let target = right.join(name);
    fs::write(&source, b"source").unwrap();
    fs::write(&target, b"already present").unwrap();
    let inputs = [source.to_str().unwrap().to_owned()];
    let review = review_targets(
        right.to_str().unwrap(),
        ReviewSource::Local(&inputs),
        &|| false,
    )
    .unwrap();
    let nodes = [Source {
        path: source.clone(),
        relative: name.to_owned(),
        directory: false,
        handle: None,
        skipped: false,
    }];
    let ctl = JobControl::new();
    let read = || review.recheck(&right, &mut CheckedDirectories::default(), &nodes, &ctl);
    let proof = PublishProof {
        proof: &NoPublication,
        approved: review.approved(name),
        control: &ctl,
    };
    assert!(proof.approved.is_some());
    read().unwrap();
    proof.before_publish(&target).unwrap();
    fs::write(&target, b"another application's changes").unwrap();
    assert_eq!(read().unwrap_err(), CHANGED);
    assert_eq!(proof.before_publish(&target).unwrap_err(), CHANGED);
    assert_eq!(fs::read(target).unwrap(), b"another application's changes");
    assert_eq!(fs::read(source).unwrap(), b"source");
}

#[test]
fn wrong_object_kind_and_missing_file_are_not_replacements() {
    let test = tempfile::tempdir().unwrap();
    let source = test.path().join("input");
    let out = test.path().join("out");
    fs::write(&source, b"before").unwrap();
    fs::create_dir_all(out.join("input")).unwrap();
    let inputs = [source.to_str().unwrap().to_owned()];
    let error = review_targets(out.to_str().unwrap(), ReviewSource::Local(&inputs), &|| {
        false
    })
    .unwrap_err();
    assert!(error.contains("文件夹同名"));
    let ctl = JobControl::new();
    let proof = PublishProof {
        proof: &NoPublication,
        approved: Some([99; 32]),
        control: &ctl,
    };
    for name in ["input", "missing"] {
        assert!(proof.before_publish(&out.join(name)).is_err());
    }
    assert!(out.join("input").is_dir());
    assert!(!out.join("missing").exists());
    assert_eq!(fs::read(source).unwrap(), b"before");
}

#[test]
fn direct_export_and_missing_subtree_need_no_archive_enumeration() {
    let root = tempfile::tempdir().unwrap();
    let target = root.path().join("report.txt");
    fs::write(&target, b"present").unwrap();
    let source = archive_export::Source {
        path: "model-only.zip".into(),
        folder: "project/".into(),
        selected: vec![r"project\report.txt".into(), "project/absent/".into()],
        password: None,
        codepage: None,
    };
    let approved = review_targets(
        root.path().to_str().unwrap(),
        ReviewSource::Archive(&source, &[]),
        &|| false,
    )
    .unwrap();
    assert_eq!(approved.replacements(), 1);
    assert_eq!(approved.merges(), 0);
    assert!(approved.approved(Path::new("report.txt")).is_some());
    assert!(approved.approved(Path::new("project/report.txt")).is_none());
    assert!(!root.path().join("absent").exists());
    assert_eq!(fs::read(target).unwrap(), b"present");
}
