//! Password transport for the unmodified 7-Zip/NanaZip console engines.
//!
//! Read commands must omit `-p`: bare `-p` means an explicitly empty password
//! there. Update commands use bare `-p` to request stdin, never `-p{secret}`.
//! `-sccUTF-8` controls stdin decoding as well as console output. Both callbacks
//! cache the password; updating an encrypted archive can read once to open and
//! once to write. Neither callback requests password confirmation.
use std::{
    io::{self, Write},
    process::Child,
    sync::atomic::{compiler_fence, Ordering},
    thread::{self, JoinHandle},
};

/// Only retry authentication failures. A damaged volume, a conflict or a
/// publication error must never cause another extraction attempt.
pub fn password_error(error: &str) -> bool {
    let message = error.trim().to_ascii_lowercase();
    // File names can include phrases such as "wrong password". Also, the
    // console echoes its prompt on data and I/O errors following a valid login.
    if message.starts_with("archive engine failed (") || message.starts_with("stream decode/checksum failed (") {
        // The first diagnostic can follow the exit code directly. Both engines
        // can redraw progress with bare CR before printing the next diagnostic.
        let Some((_, output)) = message.split_once("):") else { return false; };
        return output.contains("wrong password?")
            || output.split(['\r', '\n']).any(|line| {
                let line = line.trim();
                matches!(line, "wrong password" | "error: wrong password")
                    || line.starts_with("error: wrong password :")
                    || line.starts_with("cannot open encrypted archive.")
            })
            || (message.starts_with("archive engine failed (255):")
                && output.contains("enter password (will not be echoed):"));
    }
    matches!(message.trim_end_matches(['.', '。', '?', ':']),
        "password required" | "password required for encrypted archive" | "password is required"
        | "aes crypt password required" | "alz password required" | "enter password"
        | "incorrect password or damaged encrypted archive" | "cannot open encrypted archive"
        | "wrong password" | "incorrect password" | "invalid password" | "password is incorrect"
        | "此压缩包需要密码" | "需要密码" | "请输入密码" | "密码错误" | "密码不正确")
}

pub fn validate(password: &str) -> Result<(), String> {
    if password.is_empty() {
        return Err("password must not be empty".into());
    }
    if password.contains(['\0', '\r', '\n']) {
        return Err("password contains invalid characters".into());
    }
    // Windows CRT text-mode stdin treats Ctrl+Z as EOF. Accepting it would
    // silently create an archive using only the password prefix.
    if password.contains('\u{1a}') {
        return Err("password contains Ctrl+Z, which the Windows engine cannot read safely".into());
    }
    Ok(())
}

pub(crate) fn needs_prompt_switch(command: &str) -> bool {
    matches!(command, "a" | "u" | "d" | "rn")
}

// This is only the temporary transport copy. EngineOptions owns the original.
struct SecretLine(Vec<u8>);
impl Drop for SecretLine {
    fn drop(&mut self) {
        for byte in &mut self.0 {
            // Prevent the compiler from removing the wipe before deallocation.
            unsafe { std::ptr::write_volatile(byte, 0) };
        }
        compiler_fence(Ordering::SeqCst);
    }
}

/// Owns the only stdin writer. The caller must reap/kill the child before
/// calling `finish`, including on cancellation and process-wait failures.
/// Writing on a separate thread keeps cancellation responsive even for a very
/// long password or a command (such as ZIP listing) that never reads stdin.
pub struct PasswordInput(JoinHandle<io::Result<()>>);

impl PasswordInput {
    pub fn spawn(child: &mut Child, password: &str) -> Result<Self, String> {
        validate(password)?;
        let stdin = child.stdin.take().ok_or("engine password pipe missing")?;
        Self::spawn_writer(stdin, password)
    }

    pub(crate) fn spawn_writer(mut stdin: impl Write + Send + 'static, password: &str) -> Result<Self, String> {
        validate(password)?;
        let mut line = SecretLine(Vec::with_capacity(password.len() + 1));
        line.0.extend_from_slice(password.as_bytes());
        line.0.push(b'\n');
        thread::Builder::new()
            .name("archive-password-input".into())
            .spawn(move || {
                // One read callback and one write callback at most: qing-zip
                // invokes one archive per engine process, without stdin data.
                for _ in 0..2 {
                    if let Err(error) = stdin.write_all(&line.0) {
                        // Listing unencrypted headers may exit without reading.
                        if error.kind() == io::ErrorKind::BrokenPipe {
                            return Ok(());
                        }
                        return Err(error);
                    }
                }
                Ok(())
            })
            .map(Self)
            .map_err(|_| "cannot start engine password input".into())
    }

    pub fn finish(self) -> Result<(), String> {
        match self.0.join() {
            Ok(Ok(())) => Ok(()),
            _ => Err("cannot send password to archive engine".into()),
        }
    }
}

/// `List.cpp` hard-codes its password prompt to stdout, independent of `-bso`.
/// Remove only that exact leading protocol prefix, once. Never filter lines in
/// the listing body: ambiguous filenames/metadata must still fail validation.
pub(crate) fn listing_payload(bytes: &[u8]) -> &[u8] {
    const CRLF: &[u8] = b"\r\nEnter password (will not be echoed):\r\n";
    const LF: &[u8] = b"\nEnter password (will not be echoed):\n";
    bytes.strip_prefix(CRLF).or_else(|| bytes.strip_prefix(LF)).unwrap_or(bytes)
}

pub(crate) fn stopped_at_prompt(stdout: &[u8], stderr: &[u8]) -> bool {
    fn has_line(output: &[u8], line: &[u8]) -> bool {
        output.split(|byte| *byte == b'\n')
            .any(|row| row.strip_suffix(b"\r").unwrap_or(row) == line)
    }
    let prompt = b"Enter password (will not be echoed):";
    has_line(stderr, b"Break signaled")
        && (has_line(stdout, prompt) || has_line(stderr, prompt))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transport_rejects_prompt_injection_and_preserves_unicode() {
        for value in ["", "a\0b", "a\rb", "a\nb", "a\u{1a}b"] {
            assert!(validate(value).is_err());
        }
        assert!(validate(" spaces 中文🔐 ").is_ok());
        for command in ["a", "u", "d", "rn"] {
            assert!(needs_prompt_switch(command));
        }
        for command in ["l", "t", "x", "e", "h", "i"] {
            assert!(!needs_prompt_switch(command));
        }
    }

    #[test]
    fn only_exact_leading_prompt_is_removed() {
        let listing = b"Path = Enter password (will not be echoed):\r\nSize = 7\r\n\r\n";
        assert_eq!(listing_payload(listing), listing);
        let mut with_prompt = b"\r\nEnter password (will not be echoed):\r\n".to_vec();
        with_prompt.extend(listing);
        assert_eq!(listing_payload(&with_prompt), listing);
        let malformed = b"Path = bad\r\nEnter password (will not be echoed):\r\n";
        assert_eq!(listing_payload(malformed), malformed);
        let unknown = b"\r\nEnter password:\r\nPath = bad\r\n";
        assert_eq!(listing_payload(unknown), unknown);
    }

    #[test]
    fn a_break_without_a_password_prompt_is_not_a_password_error() {
        let prompt = b"\r\nEnter password (will not be echoed):\r\n";
        let stopped = b"\r\nBreak signaled\r\n";
        assert!(stopped_at_prompt(prompt, stopped));
        assert!(!stopped_at_prompt(b"", stopped));
        assert!(!stopped_at_prompt(b"Path = Enter password (will not be echoed):\r\n", stopped));
    }

    #[test]
    fn password_diagnostics_survive_console_progress_updates() {
        let progress = "archive engine failed (2):    0M Scan sample\\\r        \r  0%\r    \r";
        let suffix = " : 最终文件.txt\r\n100% - 最终文件.txt\r        \r";
        assert!(password_error(&format!("{progress}ERROR: Wrong password{suffix}")));
        assert!(password_error("archive engine failed (2): ERROR: Wrong password : sample.txt"));
        assert!(!password_error(&format!("{progress}ERROR: CRC Failed{suffix}")));
        assert!(!password_error(&format!("{progress}ERROR: Data Error : Wrong password.txt\r")));
        assert!(!password_error(&format!("{progress}ERROR: CRC Failed : Wrong password\r")));
    }

    #[test]
    fn book_retry_requires_an_authentication_diagnostic() {
        for error in ["此压缩包需要密码", "password required for encrypted archive",
            "archive engine failed (2): ERROR: file.7z : Cannot open encrypted archive. Wrong password?",
            "stream decode/checksum failed (2): banner\r\nERROR: Wrong password : sample.txt",
            "incorrect password or damaged encrypted archive"] {
            assert!(password_error(error), "{error}");
        }
        for error in ["operation cancelled", "archive engine failed (2): Enter password (will not be echoed):\n CRC failed",
            "file already exists: Wrong password.txt", "missing archive volume: 密码错误.7z.001",
            "stream decode/checksum failed (2): ERROR: CRC Failed : Wrong password.txt",
            "disk full", "file already exists: password required"] {
            assert!(!password_error(error), "{error}");
        }
    }
}
