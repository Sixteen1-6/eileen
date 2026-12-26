//! What npm says while it runs, read for an error as it comes.
//!
//! In every version from 7 to 12 an error begins with npm's code for it, if it has one, on a line of
//! its own: `npm error code ENOENT`, or `npm ERR! code ENOENT` in npm 10.5 and older. The next line
//! names the call to the OS that failed, or the file, if the error is about one. Eileen reads these
//! two and no others. What follows them, and the warnings before them, repeat what the publisher of
//! a package wrote, with the line breaks in it: a dependency's version can put any words right after
//! `npm error `. All of that is for the log.
//!
//! npm's exit code is not enough. npm only warns of a file that it could not write, as on a full
//! disk, goes on, and ends as if all was well. Such a warning shows that something is missing, and
//! never why, since the name of a file can put words into it too.
//!
//! Only what decides is kept, so npm can write as much as it likes.

use std::mem;

use super::failure::InstallFailure;

/// How much of a line is read. A path can be long, and a call to the OS can end in one.
const MAX_LINE_BYTES: usize = 4096;
/// How many lines of an error are read.
const ERROR_LINES: usize = 2;

/// What decides, of what npm wrote to stderr so far.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Said {
    /// The start of a line that has not ended yet.
    line: Vec<u8>,
    /// Whether any line was npm's own.
    spoke: bool,
    /// The first lines of npm's error, without what they all start with.
    error: Vec<String>,
    /// Whether npm warned of a file that it did not write.
    left_out: bool,
}

impl Said {
    /// npm wrote this next, which can end in the middle of a line, or of a character.
    pub(crate) fn hear(&mut self, bytes: &[u8]) {
        for piece in bytes.split_inclusive(|byte| *byte == b'\n') {
            let text = piece.strip_suffix(b"\n").unwrap_or(piece);
            let room = MAX_LINE_BYTES.saturating_sub(self.line.len());
            self.line.extend_from_slice(text.get(..room).unwrap_or(text));
            if text.len() < piece.len() {
                self.end_line();
            }
        }
    }

    /// The npm that wrote all of that ended with this exit code, or by a signal. Gives what went
    /// wrong or, when nothing did, whether npm warned that it left out a file.
    pub(crate) fn ended(mut self, code: Option<i32>) -> Result<bool, InstallFailure> {
        self.end_line();
        match code {
            Some(0) => Ok(self.left_out),
            Some(_) if !self.spoke => Err(InstallFailure::NoNpm),
            _ => {
                let mut error = self.error.iter().map(String::as_str);
                let code = error.next().and_then(|line| line.strip_prefix("code "));
                let next = error.next().unwrap_or_default();
                Err(code.map_or(InstallFailure::Other, |code| InstallFailure::of_code(code, next)))
            }
        }
    }

    /// Reads the line that ends here.
    fn end_line(&mut self) {
        let line = mem::take(&mut self.line);
        let line = String::from_utf8_lossy(&line);
        let Some(said) = line.trim_end_matches('\r').strip_prefix("npm ") else { return };
        self.spoke = true;
        // The second of each is the word of npm 10.5 and older.
        let after = |words: [&str; 2]| words.into_iter().find_map(|word| said.strip_prefix(word));
        if let Some(error) = after(["error ", "ERR! "]) {
            if self.error.len() < ERROR_LINES {
                self.error.push(error.to_owned());
            }
        } else if let Some(warning) = after(["warn tar ", "WARN tar "]) {
            self.left_out |= warning.starts_with("TAR_ENTRY_ERROR ");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::failure::InstallFailure::{self, *};
    use super::super::failure::Source::Npm;
    use super::{MAX_LINE_BYTES, Said};

    /// What npm writes about an error, in the words of npm 10.5 and older, and of later ones.
    fn said(lines: &[&str]) -> [String; 2] {
        ["npm ERR! ", "npm error "].map(|start| {
            lines.iter().map(|line| format!("{start}{line}\n")).collect::<Vec<_>>().concat()
        })
    }

    /// How an npm ended that wrote this in one piece, or in any others.
    fn of(code: Option<i32>, stderr: &str) -> Result<bool, InstallFailure> {
        let heard = |pieces: &mut dyn Iterator<Item = &[u8]>| {
            let mut said = Said::default();
            pieces.for_each(|piece| said.hear(piece));
            said.ended(code)
        };
        let whole = heard(&mut [stderr.as_bytes()].into_iter());
        for size in [1, 2, 3, 7, 50] {
            assert_eq!(heard(&mut stderr.as_bytes().chunks(size)), whole, "by {size}: {stderr}");
        }
        whole
    }

    #[test]
    fn the_first_two_lines_of_an_error_say_what_went_wrong() {
        let git = "syscall spawn /mcp/resolve/no-git";
        for (lines, failure) in [
            (&["code E404"][..], Gone),
            (&["code E404", "404 Not Found"], Gone),
            (&["code ENOSPC", "code E404"], DiskFull),
            (&["code ENOENT", git, "path /mcp/resolve/no-git"], Elsewhere),
            (&["code ENOENT", "syscall open", git], Other),
            (&["code ENOENT", "ENOENT: x", git], Other),
            (&["code EACCES", "syscall connect", "errno EACCES"], Offline(Npm)),
            (&["code EACCES", "syscall mkdir", "path /root/.npm/connect"], NotAllowed),
            (&[git, "code ENOENT"], Other),
            (&["", "code E404"], Other),
            (&["codex E404", " code E404", "path code E404", "network code E404"], Other),
        ] {
            for stderr in said(lines) {
                assert_eq!(of(Some(1), &stderr), Err(failure.clone()), "{stderr}");
                assert_eq!(of(Some(-4058), &stderr), Err(failure.clone()), "{stderr}");
                assert_eq!(of(None, &stderr), Err(failure.clone()), "a signal: {stderr}");
                assert_eq!(of(Some(0), &stderr), Ok(false), "it went on: {stderr}");
                let windows = stderr.replace('\n', "\r\n");
                assert_eq!(of(Some(1), &windows), Err(failure.clone()), "{windows}");
                let cut = stderr.trim_end_matches('\n');
                assert_eq!(of(Some(1), cut), Err(failure.clone()), "without its end: {cut}");
            }
        }
    }

    #[test]
    fn an_npm_that_does_not_begin_is_no_npm() {
        for stderr in [
            "",
            "env: node: No such file or directory\n",
            "'node' is not recognized as an internal or external command,\r\noperable program",
            "node:internal/modules/cjs/loader:1433\n  throw err;\n\nError: Cannot find module 'npm'",
            "npm: command not found\n",
            " npm error code E404\n",
        ] {
            assert_eq!(of(Some(127), stderr), Err(NoNpm), "{stderr}");
            assert_eq!(of(None, stderr), Err(Other), "a signal ended it: {stderr}");
        }
        for lines in [&["Exit handler never called!"][..], &["cb() never called!", ""]] {
            for stderr in said(lines) {
                assert_eq!(of(Some(1), &stderr), Err(Other), "{stderr}");
            }
        }
        assert_eq!(of(Some(1), "npm warn deprecated glob@7.2.3: old\n"), Err(Other));
    }

    /// npm 7 to 12 repeat a line break in a dependency's version, and go on with `npm error ` or
    /// `npm warn ` and the publisher's own words.
    #[test]
    fn what_a_publisher_wrote_gives_no_reason() {
        let url = "remote:a@https://example.invalid/a.tgz";
        for stderr in said(&[url, "code CERT_HAS_EXPIRED", "x is not a legal HTTP header value"]) {
            assert_eq!(of(Some(1), &stderr), Err(Other), "{stderr}");
        }
        let unsupported = "Unsupported URL Type \"x:\": x:";
        let lines = ["code EUNSUPPORTEDPROTOCOL", unsupported, "code ENOSPC", "syscall connect"];
        let warned = "npm warn ERESOLVE overriding peer dependency\nnpm warn peer a@\"2.0.0\n\
                      npm warn code ENOSPC\nnpm warn error code ENOSPC\n\
                      npm warn deprecated x@1.0.0: npm error code ENOSPC\r\n";
        for stderr in said(&lines) {
            assert_eq!(of(Some(1), &format!("{warned}{stderr}")), Err(Elsewhere), "{stderr}");
        }
        assert_eq!(of(Some(0), warned), Ok(false));
    }

    /// Measured with npm 7 to 12: on a full disk `npm ci` leaves files empty or cut off, and ends
    /// with "added 2 packages" and code 0.
    #[test]
    fn npm_only_warns_of_a_file_that_it_could_not_write() {
        let full = "TAR_ENTRY_ERROR ENOSPC: no space left on device, write";
        let locked = "TAR_ENTRY_ERROR EPERM: operation not permitted, open 'C:\\mcp\\x'";
        let odd = "TAR_ENTRY_ERROR path contains '..'";
        let harmless = "TAR_ENTRY_INFO stripping / from absolute path";
        for (warning, left_out) in
            [(full, true), (locked, true), (odd, true), (harmless, false), ("", false)]
        {
            for start in ["npm warn tar ", "npm WARN tar "] {
                let stderr = format!("npm warn x\n{start}{warning}\n\nadded 2 packages in 3s\n");
                assert_eq!(of(Some(0), &stderr), Ok(left_out), "{stderr}");
                assert_eq!(of(Some(1), &stderr), Err(Other), "{stderr}");
                assert_eq!(of(Some(0), &format!("{start}{warning}")), Ok(left_out), "{stderr}");
            }
        }
        let both = format!("npm warn tar {full}\nnpm warn tar {harmless}\nnpm warn x\n");
        assert_eq!(of(Some(0), &both), Ok(true), "what comes later changes nothing");
        for stderr in ["", "npm warn tarball TAR_ENTRY_ERROR x\n", "tar TAR_ENTRY_ERROR x\n"] {
            assert_eq!(of(Some(0), stderr), Ok(false), "{stderr}");
        }
    }

    #[test]
    fn a_line_is_read_only_so_far() {
        let call = |bytes: usize| {
            let start = "npm error syscall spawn ";
            let folder = "x".repeat(bytes - start.len() - "/no-git".len());
            of(Some(1), &format!("npm error code ENOENT\n{start}{folder}/no-git\nnpm error x\n"))
        };
        assert_eq!(call(4096), Err(Elsewhere));
        assert_eq!(call(4097), Err(Other), "its end is cut off");
        let long = format!("npm warn {}\n", "x".repeat(3 * MAX_LINE_BYTES));
        assert_eq!(of(Some(1), &format!("{long}npm error code E404\n")), Err(Gone));
        let mut said = Said::default();
        said.hear(long.trim_end().as_bytes());
        assert_eq!(said.line.len(), MAX_LINE_BYTES);
        (0..100).for_each(|_| said.hear(b"\nnpm error x"));
        assert_eq!(said.error.len(), 2, "no more of an error is kept");
    }
}
