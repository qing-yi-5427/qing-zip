//! Bounded GUI-owned verification lifetimes; no frontend token grants trust.
use qzip_core::{engine::verification_lease::{Capture, VerifiedArchive}, operations::Request};
use std::sync::{Arc, Mutex, OnceLock};

#[derive(Default)]
struct Registry { generation: u128, proofs: Vec<Arc<VerifiedArchive>> }
static REGISTRY: OnceLock<Mutex<Registry>>=OnceLock::new();
fn registry()->&'static Mutex<Registry>{REGISTRY.get_or_init(Default::default)}
pub(crate) struct Pending { generation:u128, capture:Capture, previous:Option<Arc<VerifiedArchive>> }
// Request admission is independent of the source name. A second read
// cannot modify even the same archive or publish into the first job's
// destination. It neither earns proof nor authorizes an existing reader;
// the engine still owns the pins, family checks and publication fence.
fn admission(request: &Request, recycle: bool) -> Option<Revocation<'static>> {
    match request.operation.as_str() {
        "list" | "extract"
            if !recycle
                && request.options.password.is_none()
                && request.options.codepage.is_none()
                && request.password_id.is_none()
                && request.options.threads.is_none() => None,
        "list" | "extract" | "deep-extract" => Some(Revocation::Idle),
        // Only the read paths in operations::execute_json. In particular,
        // archive-export and salvage-zip also review their sources, but
        // publish files and must not be included in this list.
        "test" | "archive-properties" | "preview" | "comment-get" | "capabilities"
        | "checksum" | "checksum-files" | "checksum-manifest" | "checksum-algorithms"
            if !recycle => Some(Revocation::Idle),
        _ => Some(Revocation::All),
    }
}

pub(crate) fn prepare(request: &mut Request, recycle: bool) -> Option<Pending> {
    if let Some(scope) = admission(request, recycle) {
        registry().lock().unwrap_or_else(|e| e.into_inner()).revoke(scope);
        return None;
    }
    if request.operation == "list" || request.options.selected.is_empty() {
        return None;
    }
    let capture=Capture::default();
    request.options.verification_capture=Some(capture.clone());
    // A filesystem lookup can stall on a disconnected drive. Tab closure
    // and cancellation must still be able to take the registry lock. A
    // concurrent revocation fences both reuse and later installation.
    let generation = registry().lock().unwrap_or_else(|e| e.into_inner()).generation;
    request.options.verification_reuse = std::fs::canonicalize(&request.path).ok().and_then(|path| {
        let state = registry().lock().unwrap_or_else(|e| e.into_inner());
        if state.generation != generation {
            return None;
        }
        state.proofs.iter().find(|proof| proof.path() == path).cloned()
    });
    Some(Pending{generation,capture,previous:request.options.verification_reuse.clone()})
}
impl Pending {
    pub(crate) fn finish(self,success:bool){
        let proof = self.capture.take();
        if !success || (proof.is_none() && !self.capture.reused()) {
            if let Some(previous) = self.previous {
                previous.revoke();
                registry().lock().unwrap_or_else(|e| e.into_inner()).proofs.retain(|p| !Arc::ptr_eq(p, &previous));
            }
            return;
        }
        let Some(proof)=proof else{return};
        let mut state=registry().lock().unwrap_or_else(|e|e.into_inner());
        if self.generation!=state.generation{return;}
        state.proofs.retain(|old|{if old.path()==proof.path(){old.revoke();false}else{true}});
        while !state.proofs.is_empty() && (state.proofs.len()>=4 ||
            state.proofs.iter().map(|p|p.retained_handle_count()).sum::<usize>()+proof.retained_handle_count()>4096 ||
            state.proofs.iter().map(|p|p.retained_metadata_bytes()).sum::<usize>()+proof.retained_metadata_bytes()>16*1024*1024){
            let Some(index)=state.proofs.iter().position(|p|p.revoke_if_idle()) else{return;};
            state.proofs.remove(index);
        }
        state.proofs.push(proof);
    }
}
#[derive(Clone, Copy)]
enum Revocation<'a> {
    All,
    Idle,
    ClosedTab(&'a str),
}

impl Revocation<'_> {
    fn cancels_reader(self, source: &std::path::Path) -> bool {
        let tab = match self {
            Self::All => return true,
            Self::Idle => return false,
            Self::ClosedTab(tab) => tab,
        };
        // The desktop already resolved the tab before opening it. The engine
        // stores the same canonical path with Windows' extended prefix. Do
        // not open the file again or block the UI resolving it at close.
        let Some(source) = source.to_str() else { return true };
        if tab.is_empty() || source.is_empty() || crate::instance::same_resolved_path(tab, source) {
            return true;
        }
        // canonical_spelling also maps extended UNC to an ordinary UNC name.
        source.strip_prefix(r"\\?\UNC\").is_some_and(|tail| {
            crate::instance::same_resolved_path(tab, &format!(r"\\{tail}"))
        })
    }
}

impl Registry {
    fn revoke(&mut self, scope: Revocation<'_>) {
        self.generation = self.generation.checked_add(1).expect("verification generation exhausted");
        self.proofs.retain(|proof| {
            if scope.cancels_reader(proof.path()) {
                proof.revoke();
                false
            } else {
                // This test and invalidation share the engine's begin_reuse
                // lock. A reader starting later must fall back to full decode.
                !proof.revoke_if_idle()
            }
        });
    }
}

pub(crate) fn revoke_idle() {
    registry().lock().unwrap_or_else(|e| e.into_inner()).revoke(Revocation::Idle);
}
pub(crate) fn revoke() {
    registry().lock().unwrap_or_else(|e| e.into_inner()).revoke(Revocation::All);
}
/// Ordinary close only. Invalidate every idle proof and every pending
/// installation, but do not cancel another tab's active extraction.
pub fn revoke_closed_tab(path: &str) {
    registry().lock().unwrap_or_else(|e| e.into_inner()).revoke(Revocation::ClosedTab(path));
}
/// Revocation only; the view cannot create or authorize reuse of a proof.
pub fn revoke_archive_verification(){revoke();}

#[cfg(test)]
mod tests {
    use super::*;
    use qzip_core::{engine::{self,EngineOptions},operations};
    use std::{fs, path::{Path, PathBuf}, time::Duration};

    #[test]
    fn additional_reads_preserve_active_readers_without_granting_reuse() {
        let mut request = Request { path: r"G:\work\A.zip".into(), ..Default::default() };
        for op in [
            "test", "archive-properties", "comment-get", "preview", "capabilities",
            "checksum", "checksum-manifest", "checksum-files", "checksum-algorithms",
        ] {
            request.operation = op.into();
            let scope = admission(&request, false).expect("no capture for ancillary reads");
            assert!(matches!(scope, Revocation::Idle), "{op}");
            assert!(!scope.cancels_reader(Path::new(&request.path)), "{op}");
            assert!(!scope.cancels_reader(Path::new(r"G:\work\B.zip")), "{op}");
            assert!(matches!(admission(&request, true), Some(Revocation::All)), "{op}");
        }
    }

    #[test]
    fn publishing_and_unknown_operations_still_revoke_every_reader() {
        let mut request = Request::default();
        for op in [
            "add", "archive-add", "archive-copy", "archive-move", "archive-export",
            "comment-set", "create", "delete", "rename", "repair", "repair-rar",
            "salvage-zip", "external-edit", "external-save", "nested-open", "nested-save",
            "file-split", "file-combine", "checksum-write", "future-operation", "",
        ] {
            request.operation = op.into();
            assert!(matches!(admission(&request, false), Some(Revocation::All)), "{op}");
        }
        for op in ["list", "extract"] {
            request.operation = op.into();
            assert!(admission(&request, false).is_none(), "{op}");
            assert!(matches!(admission(&request, true), Some(Revocation::Idle)), "{op}");
            request.options.threads = Some(1);
            assert!(matches!(admission(&request, false), Some(Revocation::Idle)), "{op}");
            request.options.threads = None;
        }
        request.operation = "deep-extract".into();
        assert!(matches!(admission(&request, false), Some(Revocation::Idle)));
    }

    #[test]
    fn closing_another_tab_spares_only_unrelated_readers() {
        let a = Path::new(r"\\?\G:\work\A.zip");
        let b = Path::new(r"\\?\G:\work\B.zip");
        let close_b = Revocation::ClosedTab("g:/work/B.zip");
        assert!(!close_b.cancels_reader(a));
        assert!(close_b.cancels_reader(b));
        assert!(Revocation::ClosedTab(r"\\host\share\A.zip")
            .cancels_reader(Path::new(r"\\?\UNC\host\share\A.zip")));
        assert!(Revocation::ClosedTab("").cancels_reader(a));
        assert!(Revocation::All.cancels_reader(a));
        assert!(!Revocation::Idle.cancels_reader(a));
    }

    #[test]
    fn closing_a_tab_invalidates_late_captures_even_without_installed_proofs() {
        // Independent local registry. No jobs, archive handles or live state.
        let mut registry = Registry::default();
        for scope in [Revocation::ClosedTab("B.zip"), Revocation::Idle, Revocation::All] {
            let admitted = registry.generation;
            registry.revoke(scope);
            assert_ne!(registry.generation, admitted);
        }
    }

    fn fixture()->(tempfile::TempDir,PathBuf){
        let t=tempfile::tempdir().unwrap();let input=t.path().join("payload.bin");
        fs::write(&input,(0..16384).map(|i|(i%251)as u8).collect::<Vec<_>>()).unwrap();
        engine::create(t.path().join("source.7z").to_str().unwrap(),&[input.display().to_string()],"7z",
            &EngineOptions{method:Some("Copy".into()),volume_bytes:Some(4096),..Default::default()}).unwrap();
        let first=t.path().join("source.7z.001");(t,first)
    }
    fn request(first:&std::path::Path,dest:&std::path::Path)->Request{Request{operation:"extract".into(),path:first.display().to_string(),dest:dest.display().to_string(),options:EngineOptions{selected:vec!["payload.bin".into()],..Default::default()},..Default::default()}}
    #[test]
    fn real_job_retains_proof_then_mutation_preparation_releases_it(){
        let _serial=crate::jobs::test_registry_guard();revoke();let(t,first)=fixture();
        let id=crate::jobs::start_operation(request(&first,&t.path().join("out")),None).unwrap();
        loop {let snap=serde_json::to_value(crate::jobs::operation_status(id).unwrap()).unwrap();if snap["status"]!="running" {assert_eq!(snap["status"],"complete","{:?}",snap["error"]);break;}std::thread::sleep(Duration::from_millis(10));}
        crate::jobs::forget_operation(id).unwrap();
        assert_eq!(registry().lock().unwrap().proofs.len(),1);
        assert!(fs::OpenOptions::new().write(true).open(&first).is_err());
        let mut mutation=Request{operation:"add".into(),path:first.display().to_string(),..Default::default()};assert!(prepare(&mut mutation,false).is_none());
        assert!(registry().lock().unwrap().proofs.is_empty());assert!(fs::OpenOptions::new().write(true).open(&first).is_ok());
    }
    #[test]
    fn revocation_during_completion_cannot_resurrect_proof(){
        let _serial=crate::jobs::test_registry_guard();revoke();let(t,first)=fixture();
        for cancel in [false,true] {
            let mut r=request(&first,&t.path().join(format!("out-{cancel}")));let pending=prepare(&mut r,false).unwrap();
            operations::execute_request(r).unwrap();
            if cancel {crate::jobs::cancel_all();}else{revoke_archive_verification();}
            // Even a stale success decision made before cancellation cannot
            // authorize installation after the generation was revoked.
            pending.finish(true);
            assert!(registry().lock().unwrap().proofs.is_empty());assert!(fs::OpenOptions::new().write(true).open(&first).is_ok());
        }
    }
    #[test]
    fn cancel_operation_revokes_a_just_completed_proof(){
        let _serial=crate::jobs::test_registry_guard();revoke();let(t,first)=fixture();
        let id=crate::jobs::start_operation(request(&first,&t.path().join("out")),None).unwrap();
        loop {let snap=serde_json::to_value(crate::jobs::operation_status(id).unwrap()).unwrap();if snap["status"]!="running" {assert_eq!(snap["status"],"complete");break;}std::thread::sleep(Duration::from_millis(10));}
        assert_eq!(registry().lock().unwrap().proofs.len(),1);
        crate::jobs::cancel_operation(id).unwrap();
        assert!(registry().lock().unwrap().proofs.is_empty());assert!(fs::OpenOptions::new().write(true).open(&first).is_ok());
        crate::jobs::forget_operation(id).unwrap();
    }
    #[test]
    fn failed_job_result_discards_completed_engine_capture(){
        let _serial=crate::jobs::test_registry_guard();revoke();let(t,first)=fixture();
        let mut r=request(&first,&t.path().join("out"));let pending=prepare(&mut r,false).unwrap();
        operations::execute_request(r).unwrap();pending.finish(false);
        assert!(registry().lock().unwrap().proofs.is_empty());assert!(fs::OpenOptions::new().write(true).open(&first).is_ok());
    }
    #[test]
    fn consecutive_real_jobs_reuse_native_proof_without_reissuing_it(){
        let _serial=crate::jobs::test_registry_guard();revoke();let(t,first)=fixture();
        let mut previous=None;
        for round in 0..2 {
            let out=t.path().join(format!("round-{round}"));let id=crate::jobs::start_operation(request(&first,&out),None).unwrap();
            loop {let snap=serde_json::to_value(crate::jobs::operation_status(id).unwrap()).unwrap();if snap["status"]!="running"{assert_eq!(snap["status"],"complete","{snap}");break;}std::thread::sleep(Duration::from_millis(10));}
            crate::jobs::forget_operation(id).unwrap();assert_eq!(fs::read(out.join("payload.bin")).unwrap(),fs::read(t.path().join("payload.bin")).unwrap());
            let current=registry().lock().unwrap().proofs[0].clone();
            if let Some(prior)=previous {assert!(Arc::ptr_eq(&prior,&current),"reuse must retain original proof, never issue fresh evidence from partial decoding");}
            previous=Some(current);
        }
        drop(previous);revoke();assert!(fs::OpenOptions::new().write(true).open(first).is_ok());
    }


    #[test]
    fn zip_jobs_reuse_only_the_reviewed_source_and_cancel_on_tab_close() {
        let _serial = crate::jobs::test_registry_guard();
        revoke();
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("archive.zip");
        let selected = root.path().join("payload.bin");
        let large = root.path().join("other.bin");
        fs::write(&selected, b"selected").unwrap();
        fs::write(&large, vec![b'A'; 16 * 1024 * 1024]).unwrap();
        engine::create(
            path.to_str().unwrap(),
            &[selected.display().to_string(), large.display().to_string()],
            "zip",
            &EngineOptions::default(),
        ).unwrap();
        let revision = engine::ReviewedInput::capture(&path, &engine::JobControl::new())
            .unwrap().revision().to_owned();
        let mut previous = None;
        for round in 0..2 {
            let out = root.path().join(format!("round-{round}"));
            let mut req = request(&path, &out);
            req.options.reviewed_archive = Some(revision.clone());
            let id = crate::jobs::start_operation(req, None).unwrap();
            loop {
                let status = serde_json::to_value(crate::jobs::operation_status(id).unwrap()).unwrap();
                if status["status"] != "running" {
                    assert_eq!(status["status"], "complete", "{status}");
                    break;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            crate::jobs::forget_operation(id).unwrap();
            assert_eq!(fs::read(out.join("payload.bin")).unwrap(), b"selected");
            assert!(!out.join("other.bin").exists());
            let proof = registry().lock().unwrap().proofs.first().cloned().unwrap();
            assert!(proof.is_zip());
            if let Some(first) = &previous {
                assert!(Arc::ptr_eq(first, &proof));
            }
            previous = Some(proof);
        }
        drop(previous);
        revoke_archive_verification();
        assert!(registry().lock().unwrap().proofs.is_empty());
        assert!(fs::OpenOptions::new().write(true).open(&path).is_ok());
    }
}
