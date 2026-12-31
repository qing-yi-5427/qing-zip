//! qzip - qing-zip native CLI.
//!
//! Native setup package inspection/extraction and generic zip/7z archive
//! operations. Read-only against inputs; nothing is ever executed.

use crate as qzip_core;
use crate::{setup, zipfmt, operations};

use std::fs;

const USAGE: &str = "\
qzip - qing-zip native toolkit

USAGE:
  qzip setup info    <setup.exe>
  qzip setup list    <setup.exe> [--ui]
  qzip setup extract <setup.exe> <dest> [--ui | --all]
  qzip setup plan    <setup.exe>
  qzip list|test      <archive> [options]
  qzip extract       <archive> <dest> [--include entry] [--smart] [options]
  qzip create        <out> <path...> [--format zip|7z|zipx|tar|tgz|tbz2|txz|tzst|gzip|xz|bzip2|wim|sfx|iso|lzh]
  qzip add|delete    <archive> <paths...>
  qzip rename        <archive> <old> <new> ...
  qzip preview       <archive> <entry>       (image data URL as JSON)
  qzip repair        <broken.zip> <new.zip>  (keeps original)
  qzip salvage-zip   <damaged.zip> <new-directory> --include <entry>
  qzip repair-rar    <volume.rar|volume.rev> <new-directory>  (verify before saving)
  qzip checksum      <file...> [--hash NAME]     (repeat --hash, or --hash '*')
  qzip checksum-algorithms                   (available hash algorithms)
  qzip vault-list | vault-put <id> --label <label> --password-stdin | vault-delete <id>
  qzip shell-enable|shell-disable <qing-zip.exe>
  qzip capabilities
  qzip json [request.json]                  (otherwise read JSON from stdin, up to 16 MiB)

Options: --method NAME, --encryption NAME, --dictionary-bytes N,
  --solid / --no-solid, --header-encryption / --no-header-encryption,
  --store-mtime / --no-store-mtime, --store-ctime / --no-store-ctime,
  --store-atime / --no-store-atime, --archive-time default|latest, --preserve-input-atime,
  --password-stdin, --password-id ID, --level N (method-dependent), --threads N,
  --volume BYTES, --codepage N, --store. Use -- to end option parsing.
  extract: --smart, --overwrite error|skip|rename|overwrite (once, default error)
  extract and salvage-zip: --include ENTRY (repeatable)
  add updates matching entries. It does not accept --overwrite or --include.
";

pub fn run_cli() -> u8 {
    #[cfg(feature = "output-phase-profile")]
    let _output_report = qzip_core::output_profile::Report;
    let Ok(args) = std::env::args_os()
        .skip(1)
        .map(|arg| arg.into_string())
        .collect::<Result<Vec<_>, _>>()
    else {
        eprintln!("error: command arguments must be valid Unicode");
        return 1;
    };
    #[cfg(nana_selected_worker)]
    if args.first().map(String::as_str) == Some("--full-archive-worker") {
        return qzip_core::engine::selected_worker::run_full_child();
    }
    #[cfg(nana_selected_worker)]
    if args.as_slice() == ["--internal-create-worker"] {
        return qzip_core::engine::selected_worker::create_zip::worker();
    }
    #[cfg(nana_selected_worker)]
    if args.as_slice() == ["--internal-selected-worker"] {
        return qzip_core::engine::selected_worker::run_child();
    }
    #[cfg(nana_selected_worker)]
    if args.as_slice() == ["--internal-rar-list-worker"] {
        return qzip_core::engine::selected_worker::run_rar_list_child();
    }
    #[cfg(nana_selected_worker)]
    if args.as_slice() == ["--internal-zip-list-worker"] {
        return qzip_core::engine::selected_worker::run_zip_list_child();
    }
    match run(&args) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("error: {e}");
            1
        }
    }
}

fn run(args: &[String]) -> Result<(), String> {
    if args.is_empty() || args[0] == "--help" || args[0] == "-h" {
        print!("{USAGE}");
        return Ok(());
    }
    match args[0].as_str() {
        "setup" => {
            let policy = qzip_core::machine_policy::scope();
            if policy.restricted() { return Err("Setup-package inspection uses an independent parser and is unavailable under NanaZip machine format policy".into()); }
            cmd_setup(&args[1..])
        }
        "list" | "extract" | "create" | "test" | "add" | "delete" | "rename" | "preview" | "repair" | "repair-rar" | "salvage-zip" | "checksum" | "checksum-algorithms" | "capabilities" | "vault-list" | "vault-put" | "vault-delete" | "shell-enable" | "shell-disable" => cmd_operation(args),
        "json" => cmd_json(&args[1..]),
        other => Err(format!("unknown command {other}\n{USAGE}")),
    }
}

fn read_file(path: &str) -> Result<Vec<u8>, String> {
    fs::read(path).map_err(|e| format!("{path}: {e}"))
}

#[derive(Clone, Copy, PartialEq)]
enum SetupContent {
    Payload,
    Ui,
    All,
}

fn cmd_setup(args: &[String]) -> Result<(), String> {
    let command = args.first().map(String::as_str).unwrap_or_default();
    let count = match command {
        "extract" => 2,
        "info" | "list" | "plan" => 1,
        _ => return Err(format!("unknown setup subcommand\n{USAGE}")),
    };
    let mut literal = false;
    let mut paths = Vec::with_capacity(count);
    let mut content = SetupContent::Payload;
    for arg in &args[1..] {
        if !literal && arg == "--" {
            literal = true;
        } else if !literal && arg.starts_with("--") {
            let requested = match (command, arg.as_str()) {
                ("extract" | "list", "--ui") => SetupContent::Ui,
                ("extract", "--all") => SetupContent::All,
                _ => return Err(format!("setup {command}: unsupported option {arg}")),
            };
            if content != SetupContent::Payload {
                return Err(format!("setup {command}: specify only one content option"));
            }
            content = requested;
        } else if arg.is_empty() {
            return Err(format!("setup {command}: empty path"));
        } else {
            paths.push(arg.as_str());
        }
    }
    if paths.len() != count {
        return Err(format!("setup {command}: expected {count} path argument(s)"));
    }
    match command {
        "info" => cmd_setup_info(paths[0]),
        "list" => cmd_setup_list(paths[0], content == SetupContent::Ui),
        "extract" => cmd_setup_extract(paths[0], paths[1], content),
        "plan" => cmd_setup_plan(paths[0]),
        _ => unreachable!(),
    }
}

fn cmd_setup_info(path: &str) -> Result<(), String> {
    let data = read_file(path)?;
    let pkg = setup::open(&data)?;

    println!("file          {path}");
    println!("size          {} bytes", data.len());
    println!(
        "stub          PE32{} {}  sections={}  overlay@{}",
        if pkg.pe.pe32plus { "+" } else { "" },
        pkg.pe.machine_name,
        pkg.pe.sections.len(),
        pkg.pe.overlay_offset
    );
    for s in &pkg.pe.sections {
        println!(
            "  section     {:<8} raw={:>10}+{:<10} virt={:#x}+{:#x}",
            s.name, s.raw_offset, s.raw_size, s.vaddr, s.vsize
        );
    }
    let unpacked: u64 = pkg
        .archive
        .entries
        .iter()
        .filter(|e| !e.is_dir)
        .map(|e| e.size)
        .sum();
    println!(
        "7z payload    offset={}  entries={}  folders={}",
        pkg.sevenz_offset,
        pkg.archive.entries.len(),
        pkg.archive.folders.len()
    );
    println!(
        "              unpacked={} bytes  encoded_header={}",
        unpacked, pkg.archive.encoded_header
    );
    println!(
        "ui zip        offset={}  entries={}",
        pkg.zip_offset,
        pkg.ui_entries.len()
    );
    if let Some(c) = &pkg.cert {
        println!(
            "certificate   offset={}  length={}  revision={:#x}  type={:#x}",
            c.offset, c.length, c.revision, c.cert_type
        );
    }
    Ok(())
}

fn cmd_setup_list(path: &str, ui: bool) -> Result<(), String> {
    let data = read_file(path)?;
    let pkg = setup::open(&data)?;
    if ui {
        for e in &pkg.ui_entries {
            let m = if e.method == 8 { "deflate" } else { "store" };
            println!("{:>12}  {:<8}  {}", e.size, m, e.name);
        }
    } else {
        for e in &pkg.archive.entries {
            let kind = if e.is_dir { "dir " } else { "file" };
            let crc = match e.crc {
                Some(c) => format!("{c:08x}"),
                None => "-".into(),
            };
            println!("{:>12}  {}  crc={}  {}", e.size, kind, crc, e.name);
        }
    }
    Ok(())
}

fn cmd_setup_extract(path: &str, dest: &str, content: SetupContent) -> Result<(), String> {
    let data = read_file(path)?;
    let pkg = setup::open(&data)?;
    let mut n = 0;
    if content != SetupContent::Payload {
        n += setup::extract_ui(&pkg, &format!("{dest}/ui"))?;
    }
    if content != SetupContent::Ui {
        n += setup::extract_payload(&pkg, &format!("{dest}/payload"))?;
    }
    println!("extracted {n} files under {dest}");
    Ok(())
}

fn cmd_setup_plan(path: &str) -> Result<(), String> {
    let data = read_file(path)?;
    let pkg = setup::open(&data)?;
    for e in &pkg.ui_entries {
        if !(e.name.ends_with(".xs") || e.name.ends_with(".xml") || e.name.ends_with(".config")) {
            continue;
        }
        let blob = zipfmt::extract_entry(pkg.data, pkg.zip_offset, e)?;
        let text = String::from_utf8_lossy(&blob);
        println!("== {} ==", e.name);
        if e.name.ends_with(".xml") {
            let mut includes = 0;
            for line in text.lines() {
                if let Some(i) = line.find("<script src=\"") {
                    let rest = &line[i + 12..];
                    if let Some(j) = rest.find('"') {
                        println!("  include {}", &rest[..j]);
                        includes += 1;
                    }
                }
            }
            let tags = text.matches('<').count();
            println!("  xml tags ~{tags}  includes={includes}");
        } else if e.name.ends_with(".xs") {
            for line in text.lines() {
                let t = line.trim();
                if t.starts_with("void ") && t.contains('(') {
                    let name = t.trim_start_matches("void ");
                    let name = name.split('(').next().unwrap_or("");
                    println!("  fn {name}");
                } else if t.starts_with("string ") || t.starts_with("int ") {
                    if let Some(eq) = t.find('=') {
                        println!("  const {}", t[..eq].trim());
                    }
                }
            }
        } else {
            for line in text.lines().filter(|l| !l.trim().is_empty()).take(40) {
                println!("  {}", line.trim());
            }
        }
    }
    Ok(())
}


fn cmd_json(args: &[String]) -> Result<(), String> {
    use std::io::Read;
    if args.len() > 1 {
        return Err("json accepts at most one request file".into());
    }
    let text = if let Some(path) = args.first() { fs::read_to_string(path).map_err(|e|e.to_string())? }
        else {
            // A complete request followed by padding can fit exactly in the prefix.
            // Never dispatch it without checking for more input.
            const LIMIT: usize = 16 * 1024 * 1024;
            let mut bytes = Vec::new();
            std::io::stdin().take(LIMIT as u64 + 1).read_to_end(&mut bytes)
                .map_err(|e| e.to_string())?;
            if bytes.len() > LIMIT {
                return Err("JSON stdin exceeds 16 MiB".into());
            }
            String::from_utf8(bytes).map_err(|_| "JSON stdin must be UTF-8")?
        };
    let request = serde_json::from_str(&text).map_err(|e|format!("invalid request: {e}"))?;
    print_operation(request)
}

fn print_operation(request: operations::Request) -> Result<(), String> {
    use std::io::{BufWriter, Write};
    if matches!(request.operation.as_str(), "extract" | "salvage-zip") {
        if !request.inputs.is_empty() || !request.name.is_empty() {
            return Err("inputs and name are unsupported here. Specify archive members with options.selected".into());
        }
        if request.options.selected.iter().any(String::is_empty) {
            return Err("options.selected requires nonempty entry names".into());
        }
    }
    // JSON callers can supply the same extraction-only fields. Preserve the
    // shared request defaults while rejecting an unsupported write scope.
    if matches!(request.operation.as_str(), "create" | "add" | "delete" | "rename")
        && (request.smart || !request.options.selected.is_empty() || request.options.overwrite != "error")
    {
        return Err(format!("{} does not support extraction options", request.operation));
    }
    let response = operations::execute_request(request)?;
    let mut out = BufWriter::with_capacity(64 * 1024, std::io::stdout().lock());
    serde_json::to_writer_pretty(&mut out, &response).map_err(|e| e.to_string())?;
    out.write_all(b"\n").and_then(|_| out.flush()).map_err(|e| e.to_string())
}

fn cmd_operation(args: &[String]) -> Result<(), String> {
    let mut r = operations::Request { operation: args[0].clone(), ..Default::default() };
    let mut overwrite_seen = false;
    let mut pos = Vec::new(); let mut i=1; let mut literal=false;
    while i<args.len() {
        let a=&args[i];
        if !literal && a=="--" { literal=true; i+=1; continue; }
        if !literal && a.starts_with("--") {
            match a.as_str() {
                "--name" if matches!(r.operation.as_str(), "extract" | "salvage-zip") => {
                    return Err("use --include ENTRY to select archive members".into());
                }
                "--include" | "--overwrite" if !matches!(r.operation.as_str(), "extract" | "salvage-zip") => {
                    return Err(format!("{} does not support {a}", r.operation));
                }
                "--smart" if r.operation != "extract" => return Err("--smart requires extract".into()),
                "--store" => r.options.level=Some(0),
                "--solid" => r.options.solid=Some(true),
                "--no-solid" => r.options.solid=Some(false),
                "--header-encryption" => r.options.header_encryption=Some(true),
                "--no-header-encryption" => r.options.header_encryption=Some(false),
                "--store-mtime" => r.options.store_mtime=Some(true),
                "--no-store-mtime" => r.options.store_mtime=Some(false),
                "--store-ctime" => r.options.store_ctime=Some(true),
                "--no-store-ctime" => r.options.store_ctime=Some(false),
                "--preserve-input-atime" => r.options.preserve_input_atime=true,
                "--store-atime" => r.options.store_atime=Some(true),
                "--no-store-atime" => r.options.store_atime=Some(false),
                "--smart" => r.smart=true,
                "--password-stdin" => {let mut p=String::new(); std::io::stdin().read_line(&mut p).map_err(|e|e.to_string())?; r.options.password=Some(p.trim_end_matches(['\r','\n']).to_string());},
                "--archive-time"|"--method"|"--encryption"|"--dictionary-bytes"|"--hash"|"--format"|"--password-id"|"--codepage"|"--threads"|"--level"|"--volume"|"--include"|"--overwrite"|"--label" => {
                    i+=1; let v=args.get(i).ok_or_else(||format!("{a} requires a value"))?;
                    match a.as_str() {
                        "--archive-time"=>r.options.archive_timestamp=match v.as_str(){"default"=>qzip_core::engine::ArchiveTimestamp::Default,"latest"=>qzip_core::engine::ArchiveTimestamp::Latest,_=>return Err("archive time must be default or latest".into())},
                        "--hash"=>r.hashes.push(v.clone()),
                        "--method"=>r.options.method=Some(v.clone()),
                        "--encryption"=>r.options.encryption=Some(v.clone()),
                        "--dictionary-bytes"=>r.options.dictionary_bytes=Some(v.parse().map_err(|_|"invalid dictionary size")?),
                        "--format"=>r.format=v.clone(), "--password-id"=>r.password_id=Some(v.clone()),
                        "--codepage"=>r.options.codepage=Some(v.parse().map_err(|_|"invalid codepage")?),
                        "--threads"=>r.options.threads=Some(v.parse().map_err(|_|"invalid threads")?),
                        "--level"=>r.options.level=Some(v.parse().map_err(|_|"invalid level")?),
                        "--volume"=>r.options.volume_bytes=Some(v.parse().map_err(|_|"volume must be bytes")?),
                        "--include" if v.is_empty() => return Err("--include requires a nonempty entry".into()),
                        "--include" => r.options.selected.push(v.clone()),
                        "--overwrite" => {
                            if overwrite_seen {
                                return Err("specify --overwrite only once".into());
                            }
                            if !matches!(v.as_str(), "error" | "skip" | "rename" | "overwrite")
                                || (r.operation == "salvage-zip" && v != "error")
                            {
                                return Err(format!("invalid --overwrite policy for {}", r.operation));
                            }
                            overwrite_seen = true;
                            r.options.overwrite = v.clone();
                        }
                        "--label"=>r.label=v.clone(),
                        _=>unreachable!(),
                    }
                },
                _=>return Err(format!("unknown option {a}")),
            }
        } else { pos.push(a.clone()); }
        i+=1;
    }
    // Reject surplus paths before dispatch. An unquoted destination such
    // as "My Files" must not publish an extraction into "My".
    let maximum = match r.operation.as_str() {
        "capabilities" | "checksum-algorithms" | "vault-list" => 0,
        "list" | "test" | "vault-put" | "vault-delete" | "shell-enable" | "shell-disable" => 1,
        "extract" | "repair" | "repair-rar" | "salvage-zip" | "preview" => 2,
        _ => usize::MAX,
    };
    if pos.len() > maximum {
        return Err(format!(
            "{}: too many positional arguments (expected {maximum}); quote paths containing spaces",
            r.operation
        ));
    }
    match r.operation.as_str() {
        "capabilities"|"checksum-algorithms"|"vault-list"=>{},
        "vault-put"|"vault-delete"=> {r.name=pos.first().ok_or("vault item ID required")?.clone();},
        _=>r.path=pos.first().ok_or("archive path required")?.clone(),
    }
    match r.operation.as_str() {
        "checksum" if pos.len() > 1 => { r.operation = "checksum-files".into(); r.inputs = pos; }
        "extract"|"repair"|"repair-rar"|"salvage-zip"=>r.dest=pos.get(1).ok_or("destination required")?.clone(),
        "create"|"add"|"delete"|"rename"=>r.inputs=pos.into_iter().skip(1).collect(),
        "preview"=>{r.name=pos.get(1).ok_or("entry name required")?.clone();},
        _=>{},
    }
    print_operation(r)
}
