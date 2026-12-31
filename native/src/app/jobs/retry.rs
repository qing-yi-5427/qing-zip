use super::{Intent, Ticket};

/// Only requests with a real retry path need a draft. In particular, do
/// not copy selection lists for exports, or a batch of checksum paths.
pub(super) fn draft(ticket: &mut Ticket, intent: &Intent) -> Option<Ticket> {
    if matches!(intent, Intent::Drag(_) | Intent::Clipboard { .. })
        || (ticket.request.operation == "external-edit" && !matches!(intent, Intent::External))
        || !matches!(
            ticket.request.operation.as_str(),
            "list"
                | "test"
                | "extract"
                | "deep-extract"
                | "nested-open"
                | "external-edit"
                | "add"
                | "repair"
                | "repair-rar"
        )
    {
        return None;
    }
    // Keep the active password and approved changes out of the copy. An
    // old replacement or delete confirmation cannot cover new input.
    let password = ticket.request.options.password.take();
    let id = ticket.request.password_id.take();
    let collisions = ticket.request.options.reviewed_conflicts.take();
    let sync = ticket.request.options.reviewed_sync.take();
    let mut saved = ticket.clone();
    ticket.request.options.password = password;
    ticket.request.password_id = id;
    ticket.request.options.reviewed_conflicts = collisions;
    ticket.request.options.reviewed_sync = sync;
    saved.request.options.verified_replacements = None;
    saved.request.options.publication_conflicts = None;
    if matches!(intent, Intent::Repack) {
        saved.request.require_new_folder = true;
    }
    if saved.request.require_new_folder || saved.request.options.overwrite == "overwrite" {
        saved.request.options.overwrite = "error".into();
    }
    saved.claim_startup = false;
    saved.recycle = false;
    saved.shell_sources = None;
    saved.remember = false;
    Some(saved)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::request;
    #[test]
    fn a_retry_cannot_reuse_replacement_recycle_or_credentials() {
        let mut t: Ticket = request("extract", "release.zip").into();
        let o = &mut t.request.options;
        o.password = Some("fixture".into());
        o.overwrite = "overwrite".into();
        o.reviewed_conflicts = Some("approved".into());
        o.reviewed_archive = Some("unchanged".into());
        o.reviewed_sync = Some("sync".into());
        t.request.password_id = Some("entry".into());
        t.recycle = true;
        t.remember = true;
        let saved = draft(&mut t, &Intent::Normal).unwrap();
        assert_eq!(t.request.options.password.as_deref(), Some("fixture"));
        assert_eq!(
            t.request.options.reviewed_conflicts.as_deref(),
            Some("approved")
        );
        assert_eq!(t.request.options.overwrite, "overwrite");
        assert!(t.recycle && t.remember);
        assert!(!saved.recycle && !saved.remember);
        assert!(saved.request.password_id.is_none());
        assert!(saved.request.options.password.is_none());
        assert!(saved.request.options.reviewed_conflicts.is_none());
        assert!(saved.request.options.reviewed_sync.is_none());
        assert_eq!(saved.request.options.overwrite, "error");
        assert_eq!(
            saved.request.options.reviewed_archive.as_deref(),
            Some("unchanged")
        );
    }
    #[test]
    fn external_retry_keeps_the_reviewed_member_and_editor_without_credentials() {
        let mut t: Ticket = request("external-edit", "report.zip").into();
        t.request.name = "docs/note.txt".into();
        t.request.label = "editor.exe".into();
        t.request.options.reviewed_archive = Some("revision".into());
        t.request.options.codepage = Some(950);
        t.request.options.password = Some("fixture".into());
        t.request.password_id = Some("entry".into());
        t.remember = true;
        assert!(draft(&mut t, &Intent::Normal).is_none());
        let saved = draft(&mut t, &Intent::External).unwrap();
        assert_eq!(saved.request.name, "docs/note.txt");
        assert_eq!(saved.request.label, "editor.exe");
        assert_eq!(
            saved.request.options.reviewed_archive.as_deref(),
            Some("revision")
        );
        assert_eq!(saved.request.options.codepage, Some(950));
        assert!(saved.request.options.password.is_none());
        assert!(saved.request.password_id.is_none());
        assert!(!saved.remember);
        assert!(t.request.options.password.is_some());
    }
    #[test]
    fn bulk_exports_and_checksums_have_no_retry_copy() {
        let mut t: Ticket = request("extract", "release.zip").into();
        assert!(draft(&mut t, &Intent::Drag("export".into())).is_none());
        t.request.operation = "checksum-files".into();
        assert!(draft(&mut t, &Intent::Checksums(String::new())).is_none());
    }

    #[test]
    fn repack_cannot_be_downgraded_to_an_existing_directory() {
        let mut ticket = Ticket::from(request("extract", "archive.tar"));
        ticket.request.options.overwrite = "rename".into();
        ticket.request.options.publication_conflicts = Some("expired".into());
        let saved = draft(&mut ticket, &Intent::Repack).unwrap();
        assert!(saved.request.require_new_folder);
        assert_eq!(saved.request.options.overwrite, "error");
        assert!(saved.request.options.publication_conflicts.is_none());
    }
}
