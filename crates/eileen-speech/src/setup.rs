//! `eileen-speech setup` (BUILD.md section 4.2, step 3): says which models of `models.toml` are
//! missing, from where they come, how large they are and under which license, asks once, and
//! fetches them into the data folder's `models` folder.
//!
//! Nothing is asked of the network, and no folder is made, before the user has said yes, on the
//! terminal or with `--yes`. A license that asks for the user's acceptance needs its own yes, or
//! `--accept-license` with its name: `--yes` is not one.
//!
//! # Prior art
//!
//! Read: rustup's `src/download/mod.rs` and `src/dist/download.rs` (rust-lang/rustup, 8a581713),
//! Ollama's `server/download.go` and `transfer/redirect.go` (ollama/ollama, 8a71c43b), and
//! `huggingface_hub`'s `file_download.py` (be0facfc). Ideas only; no
//! code was copied.
//!
//! - From rustup: hashing the partial file again before going on, a fresh start when a resumed file
//!   has the wrong hash, and 1 MiB as the progress a try has to make. rustup does not count a try
//!   that made it. Here the count starts again, except for the tries that threw bytes away, so a
//!   server that has to start over each time is given up. From Ollama: refusing a redirect before
//!   following it, and giving up a silent connection.
//! - Better here: the size is known before the first byte, so a wrong one is refused then and no
//!   more than it is ever written. The hosts a model may come from are in its entry, where rustup
//!   and `huggingface_hub` follow a redirect to any host. A connection that takes over 64 s for a
//!   MiB is given up, not only a silent one. And a license that asks for acceptance is never
//!   accepted by a general yes.

use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::ffi::OsString;
use std::io::{self, BufRead, IsTerminal as _, Write};
use std::path::PathBuf;

use crate::cli::SetupArgs;
use crate::models::{self, Model, ModelError};

mod curl;
mod fetch;
#[cfg(test)]
mod testing;

use curl::Curl;
pub(crate) use fetch::Head;
use fetch::{FetchError, Fetched, Fetcher, Transport, Waits};

/// A file at least this large says each tenth of it that has come.
const SAY_PROGRESS: u64 = 20_000_000;

/// Why setup did not put every model in place.
#[derive(Debug, thiserror::Error)]
pub(crate) enum SetupError {
    #[error("cannot find Eileen's data folder: set EILEEN_DATA_DIR to the one Eileen starts with")]
    NoDataFolder,
    #[error("{0}")]
    List(#[from] ModelError),
    #[error("the process could not start its threads: {0}")]
    Runtime(io::Error),
    #[error("the terminal could not be read or written: {0}")]
    Terminal(#[from] io::Error),
    #[error("{0}")]
    Folder(#[from] FetchError),
    #[error("{0} of the models could not be fetched")]
    Failed(usize),
    #[error("nothing was fetched: there is no terminal to ask on, so say yes with --yes")]
    NoTerminal,
    #[error("nothing was fetched")]
    Declined,
    #[error("a license was not accepted: read it, then accept it here or with --accept-license")]
    NotAccepted,
}

impl SetupError {
    /// Whether all that is missing is the user's yes.
    pub(crate) const fn needs_a_yes(&self) -> bool {
        matches!(self, Self::NoTerminal | Self::Declined | Self::NotAccepted)
    }
}

/// Runs `eileen-speech setup`.
pub(crate) fn run(args: &SetupArgs) -> Result<(), SetupError> {
    let var = |name: &str| env::var_os(name);
    let fetcher = fetcher(var, Curl::new(var))?;
    let list = models::list()?;
    // On Windows a read of `curl`'s output that was given up holds a blocking thread until the
    // killed `curl` lets go of the pipe, so there is one more for the next.
    let runtime = eileen_rt::runtime::build("eileen-setup", Some(1), 2);
    let runtime = runtime.map_err(SetupError::Runtime)?;
    let mut stdin = io::stdin().lock();
    // A question that goes to a file is one nobody sees.
    let terminal = stdin.is_terminal() && io::stdout().is_terminal();
    let mut talk = Talk { out: &mut io::stdout(), answers: terminal.then_some(&mut stdin) };
    let ended = runtime.block_on(setup(&list, args, &fetcher, &mut talk));
    drop(stdin);
    runtime.shutdown_background();
    ended
}

/// What fetches through `transport` into the `models` folder of the data folder `var` gives.
fn fetcher<T>(
    var: impl Fn(&str) -> Option<OsString>,
    transport: T,
) -> Result<Fetcher<T>, SetupError> {
    let models = data_folder(var).ok_or(SetupError::NoDataFolder)?.join("models");
    Ok(Fetcher { transport, models, waits: Waits::default() })
}

/// Eileen's data folder (BUILD.md section 2.15), found as an `eileen run` without `--data-dir`
/// finds it: `EILEEN_DATA_DIR`, else `%LOCALAPPDATA%\eileen` on Windows; off Windows, where
/// `LOCALAPPDATA` is not read, in `XDG_DATA_HOME` when that is an absolute path, else in
/// `~/.local/share`. The two programs share no code, so
/// `it::process::setup_by_hand_and_a_run_find_the_same_data_folder` in `eileen-cli` holds one to
/// the other. One started by Eileen is always given the first variable.
pub(crate) fn data_folder(var: impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    let set = |name| var(name).filter(|value| !value.is_empty()).map(PathBuf::from);
    let base = || {
        if cfg!(windows) {
            return set("LOCALAPPDATA");
        }
        let absolute = |name| set(name).filter(|base| base.is_absolute());
        absolute("XDG_DATA_HOME").or_else(|| Some(absolute("HOME")?.join(".local/share")))
    };
    set("EILEEN_DATA_DIR").or_else(|| Some(base()?.join("eileen")))
}

/// The person at the terminal, if there is one.
struct Talk<'a> {
    out: &'a mut dyn Write,
    answers: Option<&'a mut dyn BufRead>,
}

impl Talk<'_> {
    /// Asks a question that only `y` or `yes` answers with yes. `None` when nobody is there.
    fn yes(&mut self, question: &str) -> io::Result<Option<bool>> {
        let Some(answers) = &mut self.answers else { return Ok(None) };
        write!(self.out, "{question} [y/N] ")?;
        self.out.flush()?;
        let mut typed = String::new();
        answers.read_line(&mut typed)?;
        Ok(Some(matches!(typed.trim().to_ascii_lowercase().as_str(), "y" | "yes")))
    }
}

/// Says what is missing, asks, and fetches it with `fetcher`.
async fn setup<T: Transport>(
    list: &BTreeMap<String, Model>,
    args: &SetupArgs,
    fetcher: &Fetcher<T>,
    talk: &mut Talk<'_>,
) -> Result<(), SetupError> {
    writeln!(talk.out, "Eileen's speech models go to {}", fetcher.models.display())?;
    let mut missing = Vec::new();
    for (name, model) in list {
        // A place that cannot be read is said when its own turn to be fetched comes.
        let in_place = fetcher.in_place(model).unwrap_or(false);
        let state = if in_place { " (in place)" } else { "" };
        writeln!(talk.out, "  {name}: {} MB, {}{state}", mb(model.size), model.license)?;
        if !in_place {
            writeln!(talk.out, "    from {}", model.url)?;
            for host in &model.redirects {
                writeln!(talk.out, "    by way of {host}")?;
            }
            missing.push((name, model));
        }
    }
    if missing.is_empty() {
        writeln!(talk.out, "Every model is in place.")?;
        return Ok(());
    }

    let refused = refused_licenses(&missing, args, talk)?;
    let asks = |model: &Model| model.terms.is_some() && refused.contains(model.license.as_str());
    let (waiting, wanted): (Vec<_>, Vec<_>) =
        missing.into_iter().partition(|(_, model)| asks(model));
    for (name, model) in &waiting {
        writeln!(talk.out, "{name}: not fetched, since the {} is not accepted", model.license)?;
    }
    if !wanted.is_empty() {
        let files = if wanted.len() == 1 { "file" } else { "files" };
        let size = mb(wanted.iter().map(|(_, model)| model.size).sum());
        let what = format!("{} {files}, {size} MB", wanted.len());
        if args.yes {
            writeln!(talk.out, "Fetching {what}.")?;
        } else {
            match talk.yes(&format!("Fetch {what}?"))? {
                Some(true) => {}
                Some(false) => return Err(SetupError::Declined),
                None => return Err(SetupError::NoTerminal),
            }
        }
        let failed = fetch_all(&wanted, fetcher, talk.out).await?;
        if failed > 0 {
            return Err(SetupError::Failed(failed));
        }
    }
    if waiting.is_empty() { Ok(()) } else { Err(SetupError::NotAccepted) }
}

/// The licenses among `missing` that ask for the user's acceptance and do not get it.
fn refused_licenses<'a>(
    missing: &[(&String, &'a Model)],
    args: &SetupArgs,
    talk: &mut Talk<'_>,
) -> io::Result<BTreeSet<&'a str>> {
    let asking = missing
        .iter()
        .filter_map(|(_, model)| Some((model.license.as_str(), model.terms.as_deref()?)));
    let mut refused = BTreeSet::new();
    for (license, terms) in asking.collect::<BTreeMap<&str, &str>>() {
        let accepted = args.accept_license.iter().any(|name| name == license)
            || talk.yes(&format!("Read the {license} at {terms}. Do you accept it?"))?
                == Some(true);
        if !accepted {
            refused.insert(license);
        }
    }
    Ok(refused)
}

/// Fetches one model after another and says how each went. Returns how many failed.
async fn fetch_all<T: Transport>(
    wanted: &[(&String, &Model)],
    fetcher: &Fetcher<T>,
    out: &mut dyn Write,
) -> Result<usize, SetupError> {
    let held = fetcher.hold()?;
    let mut failed = 0;
    for (name, model) in wanted {
        writeln!(out, "{name}: fetching")?;
        let mut told = 0;
        let mut progress = |len: u64| {
            let tenth = len.saturating_mul(10) / model.size.max(1);
            if model.size >= SAY_PROGRESS && tenth > told && tenth < 10 {
                told = tenth;
                // A terminal that is gone stops nothing: the next line of the results says so.
                drop(writeln!(out, "  {name}: {}% of {} MB", tenth * 10, mb(model.size)));
            }
        };
        match fetcher.fetch(&held, model, &mut progress).await {
            Ok(Fetched::Now) => writeln!(out, "{name}: fetched and checked")?,
            Ok(Fetched::Already) => writeln!(out, "{name}: in place")?,
            Err(error) => {
                failed += 1;
                writeln!(out, "{name}: not fetched: {error}")?;
            }
        }
    }
    Ok(failed)
}

/// Megabytes to a tenth, and never none.
fn mb(bytes: u64) -> String {
    let tenths = (bytes.saturating_add(50_000) / 100_000).max(1);
    format!("{}.{}", tenths / 10, tenths % 10)
}

#[cfg(test)]
mod tests;
