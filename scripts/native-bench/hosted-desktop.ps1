# Only run ordinary fixtures on a disposable Windows Actions runner.
param([Parameter(Mandatory)][string]$Group)
$ErrorActionPreference = 'Stop'
if ($env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or $env:RUNNER_ARCH -ne 'X64' -or
    $env:QING_ZIP_ISOLATED -ne '1' -or !$IsWindows) { throw 'Expected isolated x64 Windows runner' }

python scripts/native-bench/test_release_matrix.py
if ($LASTEXITCODE) { throw 'Invalid ordinary test plan' }
$plan = $null
$record = Get-Content dist/candidate/build.json -Raw | ConvertFrom-Json
$exe = "dist/candidate/qing-zip-$($record.version)-portable/qing-zip.exe"
if ((Get-FileHash -LiteralPath $exe).Hash -ne $record.files.'qing-zip.exe') { throw 'Unexpected application' }
$env:TEMP = $env:TMP = $env:TMPDIR = (Resolve-Path evidence/scratch).Path
if ($Group -eq 'edits') {
  python scripts/native-bench/cli_edits.py
  if ($LASTEXITCODE) { throw 'Unexpected archive edit' }
  return
}
if ($Group -eq 'scope') {
  python scripts/native-bench/cli_scope.py
  if ($LASTEXITCODE) { throw 'Unexpected command scope' }
  return
}
if ($Group -eq 'localcopy') {
  python scripts/native-bench/files_local.py --candidate $exe --out evidence/compatibility/local-copy
  if ($LASTEXITCODE) { throw 'Local copy and location verification failed' }
  python scripts/native-bench/files_local.py --candidate $exe --changed --out evidence/compatibility/changed-source
  if ($LASTEXITCODE) { throw 'A changed source was not safely rejected' }
  python scripts/native-bench/files_local.py --candidate $exe --archive-changed --out evidence/compatibility/changed-import
  if ($LASTEXITCODE) { throw 'A changed archive input was not safely rejected' }
  python scripts/native-bench/files_drag.py --candidate $exe --out evidence/compatibility/roundtrip
  if ($LASTEXITCODE) { throw 'Local and archive roundtrip not complete' }
  $failures = @()
  foreach ($mode in 'folder', 'import-folder') {
    foreach ($state in 'unchanged', 'changed') {
      $options = @("--$mode")
      if ($state -eq 'changed') { $options += '--changed' }
      python scripts/native-bench/files_local.py --candidate $exe @options --out "evidence/compatibility/$mode-$state"
      if ($LASTEXITCODE) { $failures += "$mode-$state" }
    }
  }
  if ($failures) { throw "Folder checks failed $failures" }
  python scripts/native-bench/files_drag.py --candidate $exe --batch --out evidence/compatibility/multiple-copy
  if ($LASTEXITCODE) { throw 'Batch location failed' }
  return
}
if ($Group -eq 'threads') {
  $cli = "dist/candidate/qing-zip-$($record.version)-portable/qzip.exe"
  if ((Get-FileHash -LiteralPath $cli).Hash -ne $record.files.'qzip.exe') { throw 'Unexpected CLI' }
  python scripts/native-bench/zip_threads.py --candidate $cli --out evidence/compatibility/zip-threads
  if ($LASTEXITCODE) { throw 'Incomplete ZIP timing or output mismatch' }
  return
}
if ($Group -eq 'queued') {
  $plan = [ordered]@{ quick_queue = 'stale names' }
}
elseif ($Group -eq 'creation') {
  $plan = [ordered]@{
    create = 'interrupted remaining_one'
    aliases = 'review'
    sources = 'multiple parents custom'
    created_large = 'zip 7z'
    manifest = 'mixed large'
    digests = 'single chooser tree manifest search'
  }
}
elseif ($Group -eq 'controls') {
  $plan = [ordered]@{
    focus_windows = 'panes create_folder batch_path system_tabs details tiles large_cursor'
    column_tabs = 'tabs'
    compact_sizes = 'light dark'
    menu = 'popups'
    local_creation = 'address create address_history'
    overlap_properties = 'overlap'
  }
}
elseif ($Group -eq 'reading') {
  $plan = [ordered]@{
    deep_companion = 'companion history'
    readonly_edit = 'numbered split'
    member_suffix = 'plain explicit automatic'
    limits_draft = 'cancel once success ordinary settings'
    verification_cancel = 'cancel_selected'
    verification_tabs = 'unrelated'
    auto_close = 'disagree agree cancel'
    encoding_review = 'direct changed_before_preview changed_before_apply'
    deep_records = 'records'
    comment_encoding = 'utf8_auto utf8_with_gbk gbk_with_gbk limit'
    repair_cancel = 'descriptor_256m'
  }
}
elseif ($Group -eq 'encryption') {
  $plan = [ordered]@{
    encrypted = 'zip_aes256 zip_aes192 zip_aes128 zip_zipcrypto zipx_aes256 zipx_aes192 zipx_aes128 7z_locked 7z_visible validate'
    retry = 'edited_destination'
  }
}
elseif ($Group -eq 'deep') {
  $plan = [ordered]@{
    batch = 'integrity conflict skipped'
    batch_deep = 'limited containers reserve republish partial_publish'
    deep_session = 'limits queue_resume queue_end'
    deep_scope = 'selection folder all'
    deep_exit = 'quick_resume quick_exit main_resume main_exit'
    deep_root_limit = 'root_limit volume_family occupied'
    deep_tail = 'tail'
    deep_attention = 'search'
  }
}
elseif ($Group -eq 'preview') {
  $plan = [ordered]@{
    preview = 'text limits images grid changed_source'
    preview_restore = 'text_position picture picture_changed'
    preview_overlay = 'guarded_grid long_folder popup_scope'
    preview_integrity = 'store deflate descriptor eviction restore_changed'
    preview_album = 'large direct'
    preview_formats = 'rasters plaintext'
  }
}
elseif ($Group -eq 'refresh') {
  python scripts/native-bench/files_drag.py --candidate $exe --out evidence/compatibility/keep-both --keep-both
  if ($LASTEXITCODE) { throw 'Keep-both receipt did not match the actual output' }
  $plan = [ordered]@{
    parent_refresh = 'comment rename_member'
    updates = 'add update fresh scoped'
    properties = 'changed_source changed_before_test changed_after_test'
    focus = 'typing rename_draft fields'
  }
}
elseif ($Group -eq 'iso') {
  $plan = [ordered]@{ formats = 'iso iso_cancel' }
}
elseif ($Group -eq 'formats') {
  $plan = [ordered]@{
    formats = 'zip 7z zipx tar tgz tbz2 txz tzst gzip bzip2 xz zstd brotli lz4 lz5 lizard wim iso lzh 7z_lzma 7z_zstd 7z_brotli 7z_lz4 7z_lz5 7z_lizard 7z_kanzi 7z_ppmd 7z_bzip2 multiple folder'
    format_controls = 'archives tar streams raw other method_rules word_format word_valid preset_iso empty_password write_tgz write_zipx legacy_iso'
  }
}
elseif ($Group -eq 'names') {
  $plan = [ordered]@{
    encodings = 'utf8 gbk big5 korean japanese oem cyrillic wide edge'
    encoding_edit = 'utf8 gbk big5 korean japanese oem cyrillic big5_rename_guard big5_delete_guard'
    properties = 'archive_and_history changed_source changed_before_test changed_after_test shared offset dismiss'
    changes = 'comment binary long_comment directory large_tree replaced'
    updates = 'add update fresh scoped'
  }
}
elseif ($Group -eq 'review') {
  $plan = [ordered]@{
    sync_protection = 'protection'
    refresh_position = 'details icons'
    sync_review = 'source_swap archive_swap change_sources change_mode stale_preview'
    maintenance_more = 'deletion_pages mixed_zipx'
    retained_versions = 'versions'
  }
}
elseif ($Group -eq 'methods') {
  $plan = [ordered]@{
    options = 'menus invalid volumes zip_deflate zip_deflate64 zip_zstd zip_store zip_bzip2 zip_lzma zip_ppmd zipx_store zipx_xz 7z_copy 7z_lzma2 method_change'
  }
}
elseif ($Group -eq 'startup') {
  $plan = [ordered]@{
    startup = 'default_off first_zip first_of_two at_7z_limit past_7z_limit'
    intake_limits = 'limits recent'
    artwork = 'light dark'
  }
}
elseif ($Group -eq 'types') {
  $plan = [ordered]@{
    type_selection = 'volumes tar plain'
    range_scroll = 'scroll_range'
  }
}
elseif ($Group -eq 'repeated') {
  $plan = [ordered]@{ repeated_tabs = 'small large' }
}
elseif ($Group -eq 'workspace') {
  # Private desktop, generated ZIPs, ordinary file replacements. Stop at
  # review and cancel for recovery folders. Never send to the Recycle Bin.
  $plan = [ordered]@{
    browser = 'columns tabs tree viewport selection encoding tabstrip'
    browser_scale = 'tree query'
    browser_icons = 'families'
    interrupted_edit = 'replaced held destination'
    handoff = 'review duplicate_failure duplicate_focus'
    batch_deep = 'folders'
  }
}
elseif ($Group -eq 'navigation') {
  $plan = [ordered]@{ focus = 'ordinary_keys large_keys' }
}
elseif ($Group -eq 'rename') {
  $plan = [ordered]@{
    focus = 'typing rename_draft fields deep_names'
    compact_errors = 'light dark'
  }
}
elseif ($Group -eq 'files') {
  python scripts/native-bench/files_drag.py --candidate $exe --out evidence/compatibility/copy-progress --progress
  if ($LASTEXITCODE) { throw 'Copy and read-back progress or output mismatch' }
  python scripts/native-bench/files_drag.py --candidate $exe --out evidence/compatibility/copy-stop --interrupt
  if ($LASTEXITCODE) { throw 'Partial copy receipt did not match the files' }
  $plan = [ordered]@{
    recovery = 'zip_repair zip_retry selection reject_broken'
    save_as = 'standard conflict replaced nested directory_claim split chain'
    selection_burst = 'details tiles header toolbar totals check_rows check_tiles'
    preview_tabs = 'tabs'
    preview_extract = 'nested custom image mixed'
    preview_password = 'navigation'
    reopen_password = 'outer inner'
  }
}
elseif ($Group -eq 'migration') {
  $runtimes = @(Get-ChildItem "${env:ProgramFiles(x86)}/Microsoft/EdgeWebView/Application/*/msedgewebview2.exe" -ErrorAction SilentlyContinue)
  Write-Host "WebView2 runtime files on runner: $($runtimes.Count)"
  python scripts/native-bench/stage_release.py --source dist/older --out evidence/baseline
  if ($LASTEXITCODE) { throw 'Unexpected 0.18.0 reference for settings migration' }
  $plan = [ordered]@{ upgrade = 'migration' }
}
elseif ($Group -eq 'desktop') {
  $plan = [ordered]@{
    appearance = 'light dark'
    profile_failure = 'corrupt future valid'
    frame_wake = 'maximize duplicate keyboard'
    window_restore = 'placement'
    theme_windows = 'multiwindow'
    motion = 'system reduced'
    focus = 'checkbox tabs fields typing confirmation automation scrolling'
    compact = 'workbench files folder smart here quick'
    menu_back = 'view_left selection_escape tab_exit view_escape root_left checks toolbar_escape'
    menu_pointer = 'view_mouse selection_mouse'
  }
}
elseif ($Group -eq 'tasks') {
  $plan = [ordered]@{
    batch_resume = 'stopped cancelled interrupted damaged'
    parallel = 'overlap cancel_one retained retarget close_busy exit_retained exit_return same_name'
    folder_queue = 'resume skip abandon cancel_running'
    busy_exit = 'batch_busy deep_cancel'
    repack = 'background cancel'
  }
}
elseif ($Group -eq 'residency') {
  $plan = [ordered]@{ residency = 'cycles' }
}
elseif ($Group -eq 'sessions') {
  $plan = [ordered]@{
    sessions = 'close_all close_others save_exit conflict password_cancel bad_inner forward_during_exit files_hold rejected_edit cross_tab'
    properties_sessions = 'solid_split partial_header layers cancel_switch'
    reopen_password = 'outer inner'
    preview_password = 'navigation'
  }
}
elseif ($Group -eq 'intake') {
  $plan = [ordered]@{
    intake = 'mixed limits recent rev_groups queue_skip queue_clear queue_rename stale_target stale_source queue_password queue_deep edited_destination queue_pause queue_cancel quick_default multiple_conflicts'
    open_queue = 'auto tab row checkbox'
    projection = 'large incomplete scopes pending wrapped'
    encoding_extract = 'utf8 gbk big5 korean japanese oem cyrillic'
  }
}
elseif ($Group -eq 'updates') {
  $plan = [ordered]@{
    nested_focus = 'direct switched selected'
    nested_reopen = 'unchanged changed'
    nested_busy = 'busy'
    nested_target = 'nested'
    inner_repair = 'recover retry closed'
    writeback_scope = 'family editor'
    add = 'failed_retry sync_review protected_add'
    add_encryption = 'replace_plain update fresh sync'
    shared_add = 'review_cancel direct_toggle'
    time_storage = 'zip_default zip_all zip_only_modified zip_none 7z_default 7z_all 7z_only_modified 7z_none'
  }
}
elseif ($Group -eq 'tools') {
  $plan = [ordered]@{
    tool_focus = 'digest volumes empty current'
    tool_descriptions = 'recovery checksum formats shell'
    tool_submit = 'checksum switch'
    tool_return = 'catalog isolated_help'
    tools = 'roundtrip refusal benchmark_cancel benchmark_finish help_and_formats'
    guide = 'light dark'
    parts = 'bytes kib mib gib empty cancel_split cancel_join'
  }
}
elseif ($Group -eq 'browsing') {
  $plan = [ordered]@{
    filter_keys = 'escape'
    encoding_keys = 'single alternating'
    recent_changed = 'changed'
    recent_focus = 'same_name'
    tree_order = 'ascii chinese'
    sort_headers = 'identity combined'
    header = 'header'
    list_focus = 'details tiles panes'
    row_info = 'files'
    tab_close_focus = 'selected pristine menu'
    tab_identity = 'single double nested'
    tab_views = 'layout relative'
    search_ready = 'click keyboard committed'
    large_list = 'search density selection switch_folder switch_tree'
    scope = 'mixed headers optional_root'
    setting_during_extract = 'overwrite smart'
  }
}
elseif ($Group -eq 'repair') {
  # The 0.11.0 RAR samples live in the locked Cargo dependency.
  cargo fetch --locked --manifest-path qzip-rs/Cargo.toml --target x86_64-pc-windows-msvc
  if ($LASTEXITCODE) { throw 'Failed to prepare pinned RAR fixtures' }
  $plan = [ordered]@{
    rar = 'rr explicit_directory replace_set recover_repack split_volumes'
    repair_encoding = 'history new_source changed'
    repair_offer = 'occupied crc'
    volume_resupply = 'supply_7z open_later open_gap'
    refresh_retry = 'retry fallback'
    deep_identity = 'extensionless same_leaf root_skip'
  }
}
elseif ($Group -eq 'profile') {
  $plan = [ordered]@{ profile = 'synthetic' }
}
elseif ($Group -eq 'preferences') {
  $plan = [ordered]@{
    settings_focus = 'light dark toolbox reading'
    settings_race = 'shared'
    legacy_creation = 'basic_store basic_max archive_default shell_first workspace_first'
    options = 'preset shell_preset old_levels timestamps shell_times'
    quick_queue = 'resume clear exit_changed menu_changed encodings'
    quick_names = 'override ordinary unicode_path legacy nested'
  }
}
elseif ($Group -eq 'destinations') {
  $plan = [ordered]@{
    extract_checks = 'compound_single compound_wrapped compound_mixed blocked_parent blocked_directory task_focus'
    extract_preferences = 'ordinary tabs opt_out skipped failed'
    extract_folders = 'navigate refresh compact'
    extract_recheck = 'refresh count_retry'
    extract_spelling = 'fullwidth wrapped'
    extract_quick = 'filter_only smart direct deep folder numbered'
    retry_decoding = 'retry_decoding'
    output = 'compound full_path invalid collision late_claim compact'
    output_inside = 'inside'
    navigation = 'breadcrumbs compact jump_search details tiles'
  }
}
elseif ($Group -eq 'results') {
  $plan = [ordered]@{
    created = 'iso lzh zip 7z tgz tzst wim zipx zip_split 7z_split tar_split zip_folder 7z_folder zip_unchecked iso_unchecked zip_single_volume'
    many_results = 'created cancelled conflicts narrow compact'
    created_select = 'selected'
    batch_outcomes = 'details'
  }
}
if (!$plan.Count) { throw 'Unknown desktop suite' }
$failed = @()
foreach ($suite in $plan.Keys) {
  $cases = $plan[$suite].Split(' ')
  $out = "evidence/compatibility/$suite"
  $driver = if ($Group -eq 'preview' -or $suite -in 'browser', 'browser_scale', 'browser_icons') { $suite } else { "workbench_$suite" }
  python "scripts/native-bench/$driver.py" --exe $exe --out $out --cases @cases
  if ($LASTEXITCODE -or !(Test-Path "$out/workbench.json")) {
    $failed += $suite
    continue
  }
  $receipt = Get-Content "$out/workbench.json" -Raw | ConvertFrom-Json -AsHashtable
  if ($receipt.hash -ne $record.files.'qing-zip.exe' -or $receipt.cases.Count -ne $cases.Count) { throw 'Mismatched suite' }
  foreach ($case in $cases) {
    if ($receipt.cases[$case].status -ne 'passed') { $failed += "$suite/$case" }
  }
}
if ($failed.Count) { throw "Incomplete archive checks $failed" }
