# Execute existing ordinary-file fixtures individually so a renamed test cannot silently pass.
[CmdletBinding()]
param()

$ErrorActionPreference = 'Stop'
$manifest = Join-Path $PSScriptRoot '../qzip-rs/Cargo.toml'
$suites = @(
    @{
        Target = @('--test', 'engine_integration')
        Cases = @(
            'engine_zip_and_7z_encryption_roundtrip'
            'extract_small_zip_into_existing_long_directory_preserves_files_and_conflicts'
            'zipcrypto_password_validation_matches_the_writer'
            'engine_compound_tar_one_step_and_metadata'
            'engine_legacy_codepage_override'
            'engine_update_preserves_original_on_failure'
            'engine_concurrent_updates_preserve_both_additions'
            'folders_differing_only_in_case_extract_into_one_folder'
            'explicit_overwrite_replaces_read_only_files_and_other_policies_keep_them'
            'encrypted_archive_without_password_reports_that_a_password_is_needed'
        )
    },
    @{
        Target = @('--test', 'reviewed_operations')
        Cases = @(
            'stale_archive_selection_never_deletes_new_children'
            'file_directory_conflict_preserves_original_in_both_directions'
            'add_matches_original_dot_prefix_and_preserves_neighbor'
            'root_directory_marker_does_not_block_extraction'
            'multi_member_gzip_decodes_in_order_and_checks_the_final_member'
            'empty_explicit_selection_never_expands_to_whole_archive'
            'add_merges_dot_directories_preserving_empty_folders_and_comments'
            'stale_actions_cannot_touch_sources_or_targets'
            'workspace_add_obeys_conflict_choice_for_aliases'
            'zip_edits_never_reinterpret_a_retained_name_on_default_reopen'
            'empty_root_is_unique_and_never_hides_a_payload'
            'missing_selected_names_never_partially_publish'
            'validated_zip_root_counts_for_source_retention_checks'
            'reviewed_zip_rar_and_7z_bind_all_pinned_volumes'
            'reviewed_copy_between_directories_in_the_same_zip'
            'reviewed_split_selection_rejects_a_replaced_later_volume'
        )
    },
    @{
        Target = @('--test', 'zip_names')
        Cases = @(
            'macos_zip_names_are_listed_and_extracted_as_utf8'
            'unicode_path_member_and_unflagged_utf8_neighbour_roundtrip'
            'legacy_gbk_names_keep_the_system_code_page'
            'legacy_gbk_pairs_that_also_parse_as_utf8_do_not_turn_into_symbols'
            'windows_invalid_member_names_are_mapped_like_7zip'
        )
    },
    @{
        Target = @('--test', 'archive_comment')
        Cases = @(
            'saved_comments_stay_readable_by_legacy_code_page_readers'
        )
    },
    @{
        Target = @('--lib')
        Cases = @(
            'operations::tests::mixed_zip_plaintext_scope_is_opt_in_for_both_extraction_modes'
            'engine::operation_preview::tests::reviewed_extraction_uses_smart_scope_and_rejects_changed_destination'
            'engine::operation_preview::tests::reviewed_sync_lists_scoped_deletions_and_rejects_source_or_archive_changes'
            'engine::operation_preview::tests::sync_file_and_directory_replacements_explicitly_name_the_collision'
            'engine::staging_tests::staged_entry_attributes_are_restored_beyond_max_path'
            'engine::nested::tests::nested_zip_writeback_preserves_sibling_and_allows_a_second_save'
            'engine::nested::tests::externally_changed_outer_member_prevents_writeback_and_keeps_edited_copy'
            'engine::nested::tests::two_levels_of_nested_edits_round_trip_to_the_outer_archive'
            'engine::nested::tests::authenticated_outer_zip_keeps_member_encrypted_after_nested_writeback'
            'engine::nested::tests::nested_recovery_requires_changed_bytes_committed_to_the_owned_working_copy'
            'engine::nested::tests::nested_recovery_excludes_a_zip_with_an_unrelated_encrypted_member'
            'engine::update_modes_tests::update_modes_real_zip_and_solid_7z_follow_official_action_matrix'
            'engine::edit_members::tests::rejects_changed_permissions_of_retained_tar_member'
            'engine::edit_members::tests::rejects_same_size_change_to_retained_tar_payload'
            'engine::update_modes_tests::cancelled_or_valid_but_incorrect_addition_preserves_original'
            'engine::update_modes_tests::sync_failed_verification_and_cancel_after_engine_keep_original_archive'
        )
    }
)
foreach ($suite in $suites) {
    $target = $suite.Target
    foreach ($case in $suite.Cases) {
        $result = cargo test --locked --manifest-path $manifest @target $case -- --exact 2>&1
        $code = $LASTEXITCODE
        $summary = $result -match '^test result: ok\. 1 passed; 0 failed;'
        if ($code -ne 0 -or -not $summary) {
            $result | Out-String | Write-Output
            throw "Expected exactly one passing test for $case"
        }
        Write-Output "$case — $summary"
    }
}
