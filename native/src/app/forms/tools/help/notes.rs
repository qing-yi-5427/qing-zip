//! Render release notes only as GPUI text. No web content or link targets
//! from a release are ever used to create controls or open a page.
pub(super) fn plain(notes: &str) -> String {
    let mut out = String::with_capacity(notes.len());
    for line in notes.lines() {
        if !out.is_empty() {
            out.push('\n');
        }
        let line = line.trim_end();
        let heading = line.trim_start_matches('#');
        let line = if (1..=6).contains(&(line.len() - heading.len())) && heading.starts_with(' ') {
            heading.trim_start()
        } else {
            line
        };
        let line = if let Some(bullet) = line.strip_prefix("- ") {
            out.push_str("• ");
            bullet
        } else {
            line
        };
        labels(line, &mut out);
    }
    let mut text = out.replace("**", "").replace('`', "");
    // Keep line and tab spacing but remove embedded NUL and directional overrides.
    text.retain(|c| {
        matches!(c, '\n' | '\t')
            || !(c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
    });
    text.trim().to_owned()
}

fn labels(mut line: &str, out: &mut String) {
    while let Some((before, target)) = line.split_once("](") {
        let Some((prefix, label)) = before.rsplit_once('[') else {
            out.push_str(before);
            out.push_str("](");
            line = target;
            continue;
        };
        let Some((_, rest)) = target.split_once(')') else {
            break;
        };
        out.push_str(prefix.strip_suffix('!').unwrap_or(prefix));
        out.push_str(label);
        line = rest;
    }
    out.push_str(line);
}
