//! Fetching over scripted answers on paused time, into a real folder.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::fs;
use std::future::ready;
use std::pin::Pin;
use std::task::{Context, Poll, ready as poll};

use tokio::io::{AsyncWriteExt as _, DuplexStream, ReadBuf, duplex};
use tokio::time::{Instant, Sleep};

use super::super::testing::{Folder, entry};
use super::*;

/// Answers in order, and what was asked for.
#[derive(Default)]
struct Script {
    answers: RefCell<VecDeque<Result<Answer, NoAnswer>>>,
    asked: RefCell<Vec<(String, u64)>>,
}

impl Transport for &Script {
    fn get(&self, url: &str, from: u64) -> impl Future<Output = Result<Answer, NoAnswer>> {
        self.asked.borrow_mut().push((url.to_owned(), from));
        ready(self.answers.borrow_mut().pop_front().expect("asked more often than expected"))
    }
}

impl Script {
    fn then(&self, head: Head, body: &[u8]) {
        let body = Box::new(io::Cursor::new(body.to_vec()));
        self.answers.borrow_mut().push_back(Ok(Answer { head, body }));
    }

    /// An answer that sends `body` and then nothing more, for as long as the end returned lives.
    async fn then_silence(&self, head: Head, body: &[u8]) -> DuplexStream {
        let (near, mut far) = duplex(4 * 1024 * 1024);
        far.write_all(body).await.unwrap();
        self.answers.borrow_mut().push_back(Ok(Answer { head, body: Box::new(near) }));
        far
    }

    fn asked_from(&self) -> Vec<u64> {
        self.asked.borrow().iter().map(|(_, from)| *from).collect()
    }
}

/// The answer with a whole file of `length` bytes.
fn whole(length: usize) -> Head {
    Head { status: 200, length: Some(length as u64), ..Head::default() }
}

/// The answer with the bytes of a file of `size` from `from` on.
fn rest(from: usize, size: usize) -> Head {
    let range = Some((from as u64, size as u64));
    Head { status: 206, length: Some((size - from) as u64), range, location: None }
}

fn status(status: u16) -> Head {
    Head { status, ..Head::default() }
}

fn sent_on(status: u16, to: &str) -> Head {
    Head { status, location: Some(to.to_owned()), ..Head::default() }
}

fn fetcher<'a>(script: &'a Script, folder: &Folder) -> Fetcher<&'a Script> {
    Fetcher { transport: script, models: folder.0.clone(), waits: Waits::default() }
}

/// Fetches `model` with the answers of `script`.
async fn fetch(script: &Script, folder: &Folder, model: &Model) -> Result<Fetched, FetchError> {
    let fetcher = fetcher(script, folder);
    let held = fetcher.hold()?;
    let ended = fetcher.fetch(&held, model, &mut |_| {}).await;
    assert!(script.answers.borrow().is_empty(), "an answer was not asked for");
    ended
}

const FILE: &[u8] = b"the model's bytes";
const URL: &str = "https://models.example/file.onnx";

#[tokio::test(start_paused = true)]
async fn a_checked_model_is_put_in_its_place_and_not_fetched_again() {
    let (script, folder, model) = (Script::default(), Folder::new("place"), entry(FILE));
    script.then(whole(FILE.len()), FILE);
    assert_eq!(fetch(&script, &folder, &model).await.unwrap(), Fetched::Now);
    assert_eq!(model.read(&folder.0).unwrap().bytes(), FILE);
    assert_eq!(folder.files(), [".setup.lock", "test/file.onnx"]);
    // The script has no second answer, so asking again would fail the test.
    assert_eq!(fetch(&script, &folder, &model).await.unwrap(), Fetched::Already);
    assert_eq!(*script.asked.borrow(), [(URL.to_owned(), 0)]);
}

#[tokio::test(start_paused = true)]
async fn a_file_in_place_with_other_bytes_is_replaced_only_by_the_right_one() {
    let (folder, model) = (Folder::new("replaced"), entry(FILE));
    for wrong in [&b"another file's by"[..], b"short", b"far longer than the model's own bytes"] {
        folder.write("test/file.onnx", wrong);
        let script = Script::default();
        script.then(status(404), b"");
        assert!(matches!(fetch(&script, &folder, &model).await, Err(FetchError::Status(404))));
        assert_eq!(folder.read("test/file.onnx"), wrong);
        script.then(whole(FILE.len()), FILE);
        assert_eq!(fetch(&script, &folder, &model).await.unwrap(), Fetched::Now);
        assert_eq!(folder.read("test/file.onnx"), FILE);
    }
}

#[tokio::test(start_paused = true)]
async fn a_cut_download_goes_on_where_it_stopped() {
    let (script, folder, model) = (Script::default(), Folder::new("cut"), entry(FILE));
    script.then(whole(FILE.len()), &FILE[..5]);
    script.then(rest(5, FILE.len()), &FILE[5..9]);
    script.then(rest(9, FILE.len()), &FILE[9..]);
    assert_eq!(fetch(&script, &folder, &model).await.unwrap(), Fetched::Now);
    assert_eq!(script.asked_from(), [0, 5, 9]);
    assert_eq!(folder.files(), [".setup.lock", "test/file.onnx"]);
}

#[tokio::test(start_paused = true)]
async fn a_later_run_goes_on_from_the_partial_file() {
    let (folder, model) = (Folder::new("later"), entry(FILE));
    let first = Script::default();
    first.then(whole(FILE.len()), &FILE[..5]);
    first.then(status(404), b"");
    assert!(matches!(fetch(&first, &folder, &model).await, Err(FetchError::Status(404))));
    assert_eq!(folder.files(), [".setup.lock", "test/file.onnx.part"]);

    let second = Script::default();
    second.then(rest(5, FILE.len()), &FILE[5..]);
    assert_eq!(fetch(&second, &folder, &model).await.unwrap(), Fetched::Now);
    assert_eq!(second.asked_from(), [5]);

    // A run stopped between the last byte and the rename needs no server at all.
    fs::remove_file(folder.0.join("test/file.onnx")).unwrap();
    folder.write("test/file.onnx.part", FILE);
    assert_eq!(fetch(&Script::default(), &folder, &model).await.unwrap(), Fetched::Now);
}

#[tokio::test(start_paused = true)]
async fn a_partial_file_of_other_bytes_is_fetched_once_more_from_the_start() {
    let model = entry(FILE);
    for spoiled in [&b"other"[..], b"another file's by"] {
        let (script, folder) = (Script::default(), Folder::new("spoiled"));
        folder.write("test/file.onnx.part", spoiled);
        if spoiled.len() < FILE.len() {
            script.then(rest(spoiled.len(), FILE.len()), &FILE[spoiled.len()..]);
        }
        script.then(whole(FILE.len()), FILE);
        assert_eq!(fetch(&script, &folder, &model).await.unwrap(), Fetched::Now);
        assert_eq!(folder.read("test/file.onnx"), FILE);
    }
    // One longer than the model is not worth asking about.
    let (script, folder) = (Script::default(), Folder::new("spoiled"));
    folder.write("test/file.onnx.part", b"far longer than the model's own bytes");
    script.then(whole(FILE.len()), FILE);
    assert_eq!(fetch(&script, &folder, &model).await.unwrap(), Fetched::Now);
    assert_eq!(script.asked_from(), [0]);
}

#[tokio::test(start_paused = true)]
async fn a_server_that_sends_the_wrong_part_is_asked_from_the_start() {
    let model = entry(FILE);
    let size = FILE.len();
    // The whole file in place of the rest is taken as it is.
    let (script, folder) = (Script::default(), Folder::new("part"));
    folder.write("test/file.onnx.part", &FILE[..5]);
    script.then(whole(size), FILE);
    assert_eq!(fetch(&script, &folder, &model).await.unwrap(), Fetched::Now);
    assert_eq!(script.asked_from(), [5]);

    let no_range = Head { range: None, ..rest(5, size) };
    for other in [rest(4, size), rest(5, size + 1), no_range, status(416)] {
        let (script, folder) = (Script::default(), Folder::new("part"));
        folder.write("test/file.onnx.part", &FILE[..5]);
        script.then(other, &FILE[5..]);
        script.then(whole(size), FILE);
        assert_eq!(fetch(&script, &folder, &model).await.unwrap(), Fetched::Now);
        assert_eq!(script.asked_from(), [5, 0]);
    }
}

#[tokio::test(start_paused = true)]
async fn a_file_with_another_hash_is_deleted_and_not_asked_for_again() {
    let (script, folder, model) = (Script::default(), Folder::new("hash"), entry(FILE));
    script.then(whole(FILE.len()), b"another file's by");
    assert!(matches!(fetch(&script, &folder, &model).await, Err(FetchError::WrongHash)));
    assert_eq!(folder.files(), [".setup.lock"]);

    // Bytes an earlier run left are given one fresh start, and no second one.
    let (script, folder) = (Script::default(), Folder::new("hash"));
    folder.write("test/file.onnx.part", &FILE[..5]);
    script.then(rest(5, FILE.len()), b"r file's by.");
    script.then(whole(FILE.len()), b"another file's by");
    assert!(matches!(fetch(&script, &folder, &model).await, Err(FetchError::WrongHash)));
    assert_eq!(script.asked_from(), [5, 0]);
    assert_eq!(folder.files(), [".setup.lock"]);
}

#[tokio::test(start_paused = true)]
async fn an_answer_that_names_no_length_is_refused_before_its_first_byte() {
    let (script, folder, model) = (Script::default(), Folder::new("no-length"), entry(FILE));
    folder.write("test/file.onnx.part", &FILE[..5]);
    script.then(status(200), b"<p>Sign in to this network</p>");
    let refused = fetch(&script, &folder, &model).await.unwrap_err();
    assert_eq!(refused.to_string(), "the server does not say how many bytes it has to send");
    assert_eq!(folder.read("test/file.onnx.part"), &FILE[..5], "what was there is kept");
}

#[tokio::test(start_paused = true)]
async fn a_file_of_another_size_is_refused_before_its_first_byte() {
    for size in [FILE.len() - 1, FILE.len() + 1] {
        let (script, folder, model) = (Script::default(), Folder::new("size"), entry(FILE));
        folder.write("test/file.onnx.part", &FILE[..5]);
        script.then(whole(size), &vec![0; size]);
        let refused = fetch(&script, &folder, &model).await;
        let sizes = (size as u64, FILE.len() as u64);
        assert!(matches!(refused, Err(FetchError::WrongSize(a, b)) if (a, b) == sizes));
        assert_eq!(folder.read("test/file.onnx.part"), &FILE[..5], "what was there is kept");
    }
}

#[tokio::test(start_paused = true)]
async fn no_more_than_the_listed_bytes_are_taken() {
    // `curl` writes a chunked answer's trailer after the file, whatever length the head names.
    for size in [FILE.len(), PIECE] {
        let file = vec![7; size];
        let (script, folder, model) = (Script::default(), Folder::new("long"), entry(&file));
        script.then(whole(size), &[&file[..], b"X-Trailer: hello\r\n"].concat());
        let mut most = 0;
        let fetcher = fetcher(&script, &folder);
        let held = fetcher.hold().unwrap();
        let ended = fetcher.fetch(&held, &model, &mut |len| most = len).await;
        assert_eq!(ended.unwrap(), Fetched::Now);
        assert_eq!(most, size as u64);
        assert_eq!(folder.read("test/file.onnx"), file);
    }
}

#[tokio::test(start_paused = true)]
async fn a_silent_server_is_given_up_after_five_tries() {
    let (script, folder, model) = (Script::default(), Folder::new("silent"), entry(FILE));
    let mut open = vec![script.then_silence(whole(FILE.len()), &FILE[..5]).await];
    for _ in 1..TRIES {
        open.push(script.then_silence(rest(5, FILE.len()), b"").await);
    }
    let start = Instant::now();
    assert!(matches!(fetch(&script, &folder, &model).await, Err(FetchError::Stalled)));
    // Five times 64 s for a MiB, and the pauses of 1, 2, 3 and 4 s between them.
    assert_eq!(start.elapsed().as_secs(), 5 * 64 + 10);
    assert_eq!(folder.read("test/file.onnx.part"), &FILE[..5], "the next run goes on from here");
}

#[tokio::test(start_paused = true)]
async fn a_server_that_keeps_cutting_the_connection_is_given_up_too() {
    let (script, folder, model) = (Script::default(), Folder::new("cutting"), entry(FILE));
    script.then(whole(FILE.len()), &FILE[..5]);
    for _ in 1..TRIES {
        script.then(rest(5, FILE.len()), b"");
    }
    let start = Instant::now();
    assert!(matches!(fetch(&script, &folder, &model).await, Err(FetchError::Cut(5, 17))));
    assert_eq!(start.elapsed().as_secs(), 10, "the pauses between five tries");
}

#[tokio::test(start_paused = true)]
async fn bytes_that_are_fetched_again_are_no_progress() {
    let mib = usize::try_from(PROGRESS).unwrap();
    let file = vec![7; 8 * mib];
    let model = entry(&file);
    // The MiB from the file's start that each answer brings before it is cut, 0 for a server that
    // does not go on from there. The script fails a request more, and one less.
    for cuts in [&[1, 2, 3, 4, 5][..], &[1, 3, 1, 3, 1], &[2, 0, 2, 0, 2, 0, 2, 0]] {
        let (script, folder) = (Script::default(), Folder::new("again"));
        for cut in cuts {
            let head = if *cut == 0 { status(416) } else { whole(file.len()) };
            script.then(head, &file[..cut * mib]);
        }
        let gone = fetch(&script, &folder, &model).await;
        assert!(matches!(gone, Err(FetchError::Cut(..) | FetchError::Range)), "{gone:?}");
    }
}

#[tokio::test(start_paused = true)]
async fn tries_that_each_bring_too_little_are_given_up_though_they_add_up() {
    // What `curl` leaves of a steady 11 KiB/s, which it cuts after 30 s.
    let (step, size) = (330 * 1024, 8 * 1024 * 1024);
    let file = vec![7; size];
    let (script, folder, model) = (Script::default(), Folder::new("little"), entry(&file));
    script.then(whole(size), &file[..step]);
    for tried in 1..5 {
        script.then(rest(tried * step, size), &file[..step]);
    }
    let gone = fetch(&script, &folder, &model).await;
    assert!(matches!(gone, Err(FetchError::Cut(..))), "{gone:?}");
    assert_eq!(
        folder.read("test/file.onnx.part").len(),
        5 * step,
        "the next run goes on from here"
    );
}

/// Sends a piece of its file every few seconds, and is never silent for long.
struct Slow {
    size: usize,
    every: Duration,
}

impl Transport for Slow {
    fn get(&self, _: &str, from: u64) -> impl Future<Output = Result<Answer, NoAnswer>> {
        let from = usize::try_from(from).unwrap();
        let head = if from == 0 { whole(self.size) } else { rest(from, self.size) };
        let body = Box::new(Pieces { every: self.every, next: Box::pin(sleep(self.every)) });
        ready(Ok(Answer { head, body }))
    }
}

struct Pieces {
    every: Duration,
    next: Pin<Box<Sleep>>,
}

impl AsyncRead for Pieces {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        poll!(self.next.as_mut().poll(cx));
        self.next = Box::pin(sleep(self.every));
        buf.put_slice(&vec![7; buf.remaining()]);
        Poll::Ready(Ok(()))
    }
}

#[tokio::test(start_paused = true)]
async fn a_server_is_given_up_when_a_mib_takes_too_long_and_not_when_the_file_does() {
    let file = vec![7; 4 * usize::try_from(PROGRESS).unwrap()];
    // 64 KiB every 25 s is 2.6 KiB/s, and every 3 s it is 21 KiB/s.
    for (every, fetched, took) in [(25, false, 5 * 64 + 10), (3, true, 64 * 3)] {
        let (folder, model) = (Folder::new("slow"), entry(&file));
        let transport = Slow { size: file.len(), every: Duration::from_secs(every) };
        let fetcher = Fetcher { transport, models: folder.0.clone(), waits: Waits::default() };
        let held = fetcher.hold().unwrap();
        let start = Instant::now();
        let ended = fetcher.fetch(&held, &model, &mut |_| {}).await;
        assert!(matches!(ended, Ok(_) | Err(FetchError::Stalled)), "{ended:?}");
        assert_eq!((ended.is_ok(), start.elapsed().as_secs()), (fetched, took));
    }
}

/// Never answers.
struct Nobody;

impl Transport for Nobody {
    async fn get(&self, _: &str, _: u64) -> Result<Answer, NoAnswer> {
        std::future::pending().await
    }
}

#[tokio::test(start_paused = true)]
async fn a_server_that_never_answers_is_given_up() {
    let (folder, model) = (Folder::new("nobody"), entry(FILE));
    let fetcher = Fetcher { transport: Nobody, models: folder.0.clone(), waits: Waits::default() };
    let held = fetcher.hold().unwrap();
    let start = Instant::now();
    let gone = fetcher.fetch(&held, &model, &mut |_| {}).await;
    assert!(matches!(gone, Err(FetchError::Stalled)), "{gone:?}");
    assert_eq!(start.elapsed().as_secs(), 5 * 30 + 10);
}

#[tokio::test(start_paused = true)]
async fn a_download_that_keeps_getting_on_is_not_given_up() {
    let progress = usize::try_from(PROGRESS).unwrap();
    let file: Vec<u8> = (0..progress * 8).map(|at| (at / 251).to_le_bytes()[0]).collect();
    let model = entry(&file);
    // Nor when it starts afresh because an earlier run left other bytes.
    for spoiled in [0, progress * 7] {
        let (script, folder) = (Script::default(), Folder::new("on"));
        if spoiled > 0 {
            folder.write("test/file.onnx.part", &vec![1; spoiled]);
            script.then(rest(spoiled, file.len()), &file[spoiled..]);
        }
        // Four tries that bring nothing throw nothing away either.
        for _ in 1..TRIES {
            script.then(whole(file.len()), b"");
        }
        script.then(whole(file.len()), &file[..progress]);
        for step in 1..8 {
            let from = step * progress;
            script.then(rest(from, file.len()), &file[from..from + progress]);
        }
        assert_eq!(fetch(&script, &folder, &model).await.unwrap(), Fetched::Now);
    }
}

#[tokio::test(start_paused = true)]
async fn only_what_can_pass_is_asked_again() {
    for (code, passes) in [(404, false), (403, false), (408, true), (429, true), (503, true)] {
        let (script, folder, model) = (Script::default(), Folder::new("status"), entry(FILE));
        script.then(status(code), b"an error page, never the model");
        if passes {
            script.then(whole(FILE.len()), FILE);
        }
        let fetched = fetch(&script, &folder, &model).await;
        assert_eq!(fetched.is_ok(), passes, "{code}: {fetched:?}");
        assert!(!folder.0.join("test/file.onnx.part").exists(), "{code}");
    }
    for passes in [false, true] {
        let (script, folder, model) = (Script::default(), Folder::new("status"), entry(FILE));
        let why = "no \u{1b}[31mroute".to_owned();
        script.answers.borrow_mut().push_back(Err(NoAnswer { why, passes }));
        if passes {
            script.then(whole(FILE.len()), FILE);
        }
        let fetched = fetch(&script, &folder, &model).await;
        assert_eq!(fetched.is_ok(), passes, "{fetched:?}");
        if let Err(error) = fetched {
            assert_eq!(error.to_string(), r"no answer: no \u{1b}[31mroute");
        }
    }
}

#[tokio::test(start_paused = true)]
async fn a_redirect_goes_only_where_the_list_allows() {
    let model = Model { redirects: vec!["cdn.example".to_owned()], ..entry(FILE) };
    let (script, folder) = (Script::default(), Folder::new("redirect"));
    script.then(sent_on(302, "https://cdn.example/a?signed=1"), b"moved");
    script.then(sent_on(302, "https://models.example/b"), b"moved");
    script.then(whole(FILE.len()), FILE);
    assert_eq!(fetch(&script, &folder, &model).await.unwrap(), Fetched::Now);
    let to: Vec<_> = script.asked.borrow().iter().map(|(url, _)| url.clone()).collect();
    assert_eq!(to, [URL, "https://cdn.example/a?signed=1", "https://models.example/b"]);
    for status in [301, 302, 303, 307, 308] {
        let (script, folder) = (Script::default(), Folder::new("redirect"));
        script.then(sent_on(status, "https://cdn.example/a"), b"moved");
        script.then(whole(FILE.len()), FILE);
        assert_eq!(fetch(&script, &folder, &model).await.unwrap(), Fetched::Now, "{status}");
    }

    let long = format!("https://cdn.example/{}", "a".repeat(MAX_URL));
    for to in [
        "https://other.example/file.onnx",
        "https://evil.cdn.example/file.onnx",
        "https://cdn.example.evil/file.onnx",
        "http://cdn.example/file.onnx",
        "https://user@cdn.example/file.onnx",
        "https://cdn.example:8443/file.onnx",
        r"https://other.example\@cdn.example/file.onnx",
        "https://cdn.example/a b",
        "https://cdn.example/\u{1b}[31m",
        "//cdn.example/file.onnx",
        "/file.onnx",
        "file:///etc/hosts",
        "--output=/etc/hosts",
        "",
        &long,
    ] {
        let (script, folder) = (Script::default(), Folder::new("redirect"));
        script.then(sent_on(302, to), b"moved");
        let refused = fetch(&script, &folder, &model).await.unwrap_err();
        assert!(matches!(refused, FetchError::NotAllowed(_)), "{to}: {refused:?}");
        assert!(refused.to_string().len() < 400, "{refused}");
        assert!(!refused.to_string().contains('\u{1b}'), "{refused}");
    }

    let (script, folder) = (Script::default(), Folder::new("redirect"));
    for _ in 0..=REDIRECTS {
        script.then(sent_on(302, URL), b"moved");
    }
    assert!(matches!(fetch(&script, &folder, &model).await, Err(FetchError::Redirects)));
    assert_eq!(script.asked.borrow().len(), 4, "the listed address and three more");
}

#[tokio::test(start_paused = true)]
async fn a_second_run_leaves_the_first_ones_files_alone() {
    let (script, folder, model) = (Script::default(), Folder::new("second"), entry(FILE));
    let first = fetcher(&script, &folder);
    let held = first.hold().unwrap();
    folder.write("test/file.onnx.part", &FILE[..5]);
    let second = Script::default();
    assert!(matches!(fetch(&second, &folder, &model).await, Err(FetchError::Busy)));
    assert!(second.asked.borrow().is_empty());
    assert_eq!(folder.read("test/file.onnx.part"), &FILE[..5]);
    drop(held);
    script.then(rest(5, FILE.len()), &FILE[5..]);
    assert_eq!(fetch(&script, &folder, &model).await.unwrap(), Fetched::Now);
}

#[test]
fn a_partial_file_is_hashed_as_the_whole_would_be() {
    let folder = Folder::new("hashed");
    let bytes: Vec<u8> = (0..200_000_u32).map(|at| (at % 253) as u8).collect();
    folder.write("a.part", &bytes[..150_000]);
    let mut part = Part::open(folder.0.join("a.part"), 200_000).unwrap();
    assert_eq!(part.len(), 150_000);
    part.add(&bytes[150_000..]).unwrap();
    assert_eq!(part.sha256(), hex(&Sha256::digest(&bytes)));
    assert_eq!(folder.read("a.part"), bytes);
}
