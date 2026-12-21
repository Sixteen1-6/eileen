//! The real `curl` against a small HTTP server on this machine, which sends made-up bytes.

use std::cell::RefCell;
use std::io::ErrorKind;
use std::time::Duration;

use tokio::io::AsyncWriteExt as _;
use tokio::net::{TcpListener, TcpStream};
use tokio::time::timeout;

use super::super::fetch::{FetchError, Fetched, Fetcher, Waits};
use super::super::testing::{Folder, entry};
use super::*;
use crate::models::Model;

/// A guard against a hang, never a measurement. It is shorter than [`PATIENCE`].
const HANG: Duration = Duration::from_secs(25);

/// What the server does once it has sent an answer.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Then {
    Close,
    GoSilent,
}

struct Server {
    listener: TcpListener,
    at: String,
    /// Each request's head, as it came.
    requests: RefCell<Vec<String>>,
}

impl Server {
    async fn new() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = listener.local_addr().unwrap().to_string();
        Self { listener, at, requests: RefCell::default() }
    }

    /// Answers one connection after another, then listens and never answers.
    async fn serve(&self, answers: &[(Vec<u8>, Then)]) {
        let mut open: Vec<TcpStream> = Vec::new();
        for (answer, then) in answers {
            let (mut stream, _) = self.listener.accept().await.unwrap();
            let mut request = Vec::new();
            while !request.ends_with(b"\r\n\r\n") {
                request.push(stream.read_u8().await.unwrap());
            }
            self.requests.borrow_mut().push(String::from_utf8(request).unwrap());
            stream.write_all(answer).await.unwrap();
            match then {
                Then::Close => stream.shutdown().await.unwrap(),
                Then::GoSilent => open.push(stream),
            }
        }
        std::future::pending::<()>().await;
    }

    /// Whether anyone has connected and not been answered.
    fn was_asked(self) -> bool {
        let listener = self.listener.into_std().unwrap();
        !matches!(listener.accept(), Err(error) if error.kind() == ErrorKind::WouldBlock)
    }
}

/// The environment without its proxies: every server here is on this machine.
fn no_proxy(name: &str) -> Option<OsString> {
    std::env::var_os(name).filter(|_| !name.to_ascii_lowercase().contains("proxy"))
}

/// `curl` allowed plain HTTP, which is all the test's server speaks.
fn plain() -> Curl {
    Curl { scheme: "http://", ..Curl::new(no_proxy) }
}

/// A file with every byte value, line ends and Windows' end-of-file mark among them.
fn file() -> Vec<u8> {
    (0..300_000_u32).map(|at| (at ^ (at >> 8)).to_le_bytes()[0]).collect()
}

fn model(server: &Server, file: &[u8]) -> Model {
    Model { url: format!("http://{}/file.onnx", server.at), ..entry(file) }
}

fn answer(head: &str, body: &[u8]) -> Vec<u8> {
    [head.replace('\n', "\r\n").as_bytes(), b"\r\n", body].concat()
}

fn whole(length: usize, body: &[u8]) -> Vec<u8> {
    answer(&format!("HTTP/1.1 200 OK\nContent-Length: {length}\n"), body)
}

/// Fetches `model` from `server` with one try for each answer that breaks off.
async fn fetch(
    server: &Server,
    answers: &[(Vec<u8>, Then)],
    folder: &Folder,
    model: &Model,
) -> Result<Fetched, FetchError> {
    // Only a server that goes silent is waited for in vain.
    let silent = answers.iter().any(|(_, then)| *then == Then::GoSilent);
    let progress = if silent { Duration::from_millis(500) } else { HANG };
    let waits = Waits { answer: HANG, progress, pause: Duration::ZERO };
    let fetcher = Fetcher { transport: plain(), models: folder.0.clone(), waits };
    let held = fetcher.hold().unwrap();
    let mut progress = |_| {};
    tokio::select! {
        ended = fetcher.fetch(&held, model, &mut progress) => ended,
        () = server.serve(answers) => unreachable!(),
    }
}

#[tokio::test]
async fn a_model_comes_over_http_and_the_request_says_nothing_of_the_user() {
    let (server, folder, file) = (Server::new().await, Folder::new("http"), file());
    let model = model(&server, &file);
    let moved = format!("HTTP/1.1 302 Found\nLocation: http://{}/b?c=[1-2]{{d}}\n", server.at);
    let interim = answer("HTTP/1.1 103 Early Hints\nLink: </a>\n", b"");
    let answers = [
        (answer(&moved, b"moved"), Then::Close),
        ([interim, whole(file.len(), &file)].concat(), Then::Close),
    ];
    assert_eq!(fetch(&server, &answers, &folder, &model).await.unwrap(), Fetched::Now);
    assert_eq!(folder.read("test/file.onnx"), file);
    let said = |path: &str| {
        format!(
            "GET {path} HTTP/1.1\r\nHost: {}\r\nUser-Agent: eileen-setup\r\nAccept: */*\r\n\r\n",
            server.at
        )
    };
    assert_eq!(*server.requests.borrow(), [said("/file.onnx"), said("/b?c=[1-2]{d}")]);
}

#[tokio::test]
async fn a_cut_connection_is_picked_up_where_it_broke() {
    let (server, folder, file) = (Server::new().await, Folder::new("http-cut"), file());
    let model = model(&server, &file);
    let at = 100_000;
    let rest = format!(
        "HTTP/1.1 206 Partial Content\nContent-Length: {}\nContent-Range: bytes {at}-{}/{}\n",
        file.len() - at,
        file.len() - 1,
        file.len()
    );
    let answers =
        [(whole(file.len(), &file[..at]), Then::Close), (answer(&rest, &file[at..]), Then::Close)];
    assert_eq!(fetch(&server, &answers, &folder, &model).await.unwrap(), Fetched::Now);
    assert_eq!(folder.read("test/file.onnx"), file);
    let requests = server.requests.borrow();
    assert!(!requests[0].contains("Range"), "{}", requests[0]);
    assert!(requests[1].contains("\r\nRange: bytes=100000-\r\n"), "{}", requests[1]);
}

#[tokio::test]
async fn a_wrong_size_or_hash_over_http_leaves_no_file() {
    let file = file();
    let wrong: Vec<u8> = file.iter().map(|byte| !byte).collect();
    let no_length = answer("HTTP/1.1 200 OK\nConnection: close\n", &[&file[..], b"!"].concat());
    for (sent, kind) in [
        (whole(9, b"too short"), "WrongSize"),
        (whole(file.len(), &wrong), "WrongHash"),
        (no_length, "NoLength"),
    ] {
        let (server, folder) = (Server::new().await, Folder::new("http-wrong"));
        let model = model(&server, &file);
        let refused = fetch(&server, &[(sent, Then::Close)], &folder, &model).await.unwrap_err();
        assert!(format!("{refused:?}").starts_with(kind), "{kind}: {refused:?}");
        assert_eq!(folder.files(), [".setup.lock"], "{kind}");
    }
}

#[tokio::test]
async fn a_server_that_goes_silent_is_left() {
    let (server, folder, file) = (Server::new().await, Folder::new("http-silent"), file());
    let model = model(&server, &file);
    // Some bytes come each time, since `curl` holds a head back until the first of them.
    let answers = vec![(whole(file.len(), &file[..70_000]), Then::GoSilent); 5];
    let gone = fetch(&server, &answers, &folder, &model).await;
    assert!(matches!(gone, Err(FetchError::Stalled)), "{gone:?}");
    assert_eq!(server.requests.borrow().len(), 5);
    assert!(!folder.0.join("test/file.onnx").exists());
}

#[tokio::test]
async fn a_redirect_to_another_host_reaches_nobody() {
    let (server, other) = (Server::new().await, Server::new().await);
    let (folder, file) = (Folder::new("http-other"), file());
    let model = model(&server, &file);
    let moved = format!("HTTP/1.1 302 Found\nLocation: http://{}/file.onnx\n", other.at);
    let refused = fetch(&server, &[(answer(&moved, b""), Then::Close)], &folder, &model).await;
    assert!(matches!(refused, Err(FetchError::NotAllowed(_))), "{refused:?}");
    assert!(!other.was_asked(), "the other host was asked");
}

#[tokio::test]
async fn the_products_curl_speaks_https_only() {
    let server = Server::new().await;
    let curl = Curl::new(no_proxy);
    assert_eq!(curl.scheme(), "https://");
    let url = format!("http://{}/file.onnx", server.at);
    let refused = curl.get(&url, 0).await.map(|_| ()).unwrap_err();
    assert!(refused.why.contains("curl: (1)") && !refused.passes, "{refused:?}");
    // Nor does a server that is not the one named get a byte over TLS.
    let url = format!("https://{}/file.onnx", server.at);
    let refused = tokio::select! {
        answer = curl.get(&url, 0) => answer.map(|_| ()).unwrap_err(),
        () = async {
            let (mut stream, _) = server.listener.accept().await.unwrap();
            stream.write_all(&whole(4, b"file")).await.unwrap();
            stream.shutdown().await.unwrap();
            std::future::pending::<()>().await;
        } => unreachable!(),
    };
    assert!(refused.why.starts_with("curl: ("), "{refused:?}");
}

#[tokio::test]
async fn a_curl_that_fails_says_why_and_whether_it_can_pass() {
    // A port that was just let go has nobody behind it.
    let server = Server::new().await;
    let url = format!("http://{}/", server.at);
    drop(server);
    let refused = plain().get(&url, 0).await.map(|_| ()).unwrap_err();
    assert!(refused.why.starts_with("curl: (7)") && refused.passes, "{refused:?}");

    let missing = Curl { program: PathBuf::from("/no/such/curl"), ..plain() };
    let refused = missing.get("http://127.0.0.1/", 0).await.map(|_| ()).unwrap_err();
    assert!(refused.why.contains("/no/such/curl") && !refused.passes, "{refused:?}");
}

#[test]
fn what_curl_says_is_shown_to_its_first_line_end() {
    let said = b"curl: (60) SSL certificate problem: self signed certificate\n\
        More details here: https://curl.example/docs/sslcerts.html\n\ncurl failed to verify the";
    let why = "curl: (60) SSL certificate problem: self signed certificate".to_owned();
    assert_eq!(NoAnswer::from_curl(said, Some(60)), NoAnswer { why, passes: false });
    // No name, no connection, a cut, a timeout, a broken handshake and an empty answer can pass.
    // A wrong address, an unknown certificate and too large a head stay.
    for (codes, passes) in
        [(&[5, 6, 7, 18, 28, 35, 52, 55, 56][..], true), (&[1, 3, 23, 60, 77, 100][..], false)]
    {
        for code in codes {
            let why = format!("curl ended with code {code}");
            assert_eq!(NoAnswer::from_curl(b" \r\n", Some(*code)), NoAnswer { why, passes });
        }
    }
    let why = "curl was stopped".to_owned();
    assert_eq!(NoAnswer::from_curl(b"", None), NoAnswer { why, passes: false });
}

#[tokio::test]
async fn a_curl_nobody_stops_ends_by_itself() {
    // The server takes the connection and never says a word, not even over TLS.
    for scheme in ["http://", "https://"] {
        let server = Server::new().await;
        let curl = Curl { scheme, patience: 1, ..plain() };
        let url = format!("{scheme}{}/", server.at);
        let gone = timeout(HANG, curl.get(&url, 0)).await.expect("a hang").map(|_| ()).unwrap_err();
        assert!(gone.why.starts_with("curl: (28)") && gone.passes, "{gone:?}");
    }
}

#[tokio::test]
async fn a_proxys_yes_is_not_taken_for_the_servers_answer() {
    let server = Server::new().await;
    let mut curl = Curl::new(no_proxy);
    curl.env.push(("https_proxy".into(), format!("http://{}", server.at).into()));
    // The proxy says it has the connection, and then no server speaks.
    let answers = [(answer("HTTP/1.1 200 Connection established\n", b""), Then::Close)];
    let refused = tokio::select! {
        answer = curl.get("https://models.example/file.onnx", 0) => answer.map(|_| ()).unwrap_err(),
        () = server.serve(&answers) => unreachable!(),
    };
    assert!(refused.why.starts_with("curl: ("), "{refused:?}");
    let requests = server.requests.borrow();
    assert!(requests[0].starts_with("CONNECT models.example:443 "), "{}", requests[0]);
}

#[tokio::test]
async fn an_answer_that_is_not_http_or_never_ends_its_head_is_refused() {
    // Over our limit, and under those of every `curl`: 5,000 lines and 300 KB.
    let line = [&b"X: "[..], &[b'y'; 1_000], b"\r\n"].concat();
    let endless = [&b"HTTP/1.1 200 OK\r\n"[..], &line.repeat(150)].concat();
    // `curl` itself refuses the second as HTTP/0.9.
    for (sent, why) in
        [(endless, "does not read as HTTP"), (b"SSH-2.0-OpenSSH_9.9\r\n\r\n".to_vec(), "curl: (1)")]
    {
        let server = Server::new().await;
        let url = format!("http://{}/", server.at);
        let curl = plain();
        let answers = [(sent, Then::Close)];
        let refused = tokio::select! {
            answer = curl.get(&url, 0) => answer.map(|_| ()).unwrap_err(),
            () = server.serve(&answers) => unreachable!(),
        };
        assert!(refused.why.contains(why) && !refused.passes, "{refused:?}");
    }
}

#[tokio::test]
async fn the_users_own_curl_settings_are_not_read() {
    let (server, folder) = (Server::new().await, Folder::new("http-settings"));
    folder.write(".curlrc", b"header = \"X-Mine: a-secret\"\n");
    let mut curl = plain();
    curl.env.push(("CURL_HOME".into(), folder.0.clone().into()));
    let url = format!("http://{}/", server.at);
    let answers = [(whole(4, b"file"), Then::Close)];
    tokio::select! {
        answer = curl.get(&url, 0) => assert_eq!(answer.map(|_| ()), Ok(())),
        () = server.serve(&answers) => unreachable!(),
    }
    let requests = server.requests.borrow();
    assert!(!requests[0].contains("a-secret"), "{}", requests[0]);
}

#[test]
fn the_products_curl_is_run_with_these_arguments() {
    let args = Curl::new(no_proxy).spec("https://models.example/", 5).args;
    let expected = [
        &["--disable", "--silent", "--show-error", "--globoff", "--include"][..],
        &["--suppress-connect-headers", "--http1.1", "--tlsv1.2", "--proto", "=https"],
        &["--user-agent", "eileen-setup", "--connect-timeout", "30", "--speed-time", "30"],
        &["--speed-limit", "16384", "--range", "5-", "--url", "https://models.example/"],
    ];
    assert_eq!(args, expected.concat());
}

#[test]
fn curl_gets_the_proxy_and_no_token() {
    let curl = Curl::new(|name| Some(name.into()));
    let names: Vec<_> = curl.env.iter().map(|(name, _)| name.to_str().unwrap()).collect();
    let expected = [
        "SystemRoot",
        "SystemDrive",
        "windir",
        "HTTPS_PROXY",
        "https_proxy",
        "ALL_PROXY",
        "all_proxy",
        "NO_PROXY",
        "no_proxy",
        "CURL_CA_BUNDLE",
        "SSL_CERT_FILE",
    ];
    assert_eq!(names, expected);
    assert!(curl.spec("https://models.example/", 0).env_clear, "and nothing else");
    assert!(curl.program.is_absolute() || cfg!(windows), "{:?}", curl.program);
    let end = if cfg!(windows) { "curl.exe" } else { "/usr/bin/curl" };
    assert!(curl.program.ends_with(end), "{:?}", curl.program);
}

#[test]
fn a_head_reads_as_far_as_it_is_used() {
    let read = |text: &str| Head::parse(text.replace('\n', "\r\n").as_bytes());
    let found = |status| Some(Head { status, ..Head::default() });
    assert_eq!(read("HTTP/1.1 200 OK\n\n"), found(200));
    assert_eq!(read("HTTP/2 404 \n\n"), found(404));
    assert_eq!(read("HTTP/1.1 200\n\n"), found(200), "no reason");
    assert_eq!(Head::parse(b"HTTP/1.1 503\n\n"), found(503), "bare line ends");
    assert_eq!(
        read("HTTP/1.1 206 Partial\nCONTENT-LENGTH:7\ncontent-range: bytes 5-11/12\n\n"),
        Some(Head { status: 206, length: Some(7), range: Some((5, 12)), location: None })
    );
    assert_eq!(
        read("HTTP/1.1 302 Found\nServer: a: b\nLocation:  https://a.example/b:c \n\n"),
        Some(Head {
            status: 302,
            location: Some("https://a.example/b:c".to_owned()),
            ..Head::default()
        })
    );
    // What does not read is as if it were not there; the bytes are counted in any case.
    for odd in [
        "Content-Length: -1",
        "Content-Length: +7",
        "Content-Length: 99999999999999999999",
        "Content-Range: bytes */12",
        "Content-Range: bytes 5-11/*",
        "Content-Range: lines 5-11/12",
        "Content-Range: bytes 511/12",
        "no colon",
    ] {
        assert_eq!(read(&format!("HTTP/1.1 200 OK\n{odd}\n\n")), found(200), "{odd}");
    }
    for bad in [
        "",
        "\n",
        "HTTP/1.1 200 OK\n",
        "HTTP/1.1\n\n",
        "HTTP/1.1 20\n\n",
        "HTTP/1.1 +20 \n\n",
        "HTTP/1.1 099 \n\n",
        "HTTP/1.1 2000\n\n",
        "SSH-2.0 200 \n\n",
    ] {
        assert_eq!(read(bad), None, "{bad:?}");
    }
}
