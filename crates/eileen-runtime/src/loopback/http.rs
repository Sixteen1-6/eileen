//! The loopback endpoint's HTTP/1.1 parser (BUILD.md sections 2.12 and 4.7, `http_request`):
//! one request per connection, read by Eileen's own code and refused at the first thing it
//! does not expect.
//!
//! - Only `GET` and `POST`, only `HTTP/1.1`, only an origin-form path of visible ASCII with no
//!   query, fragment or percent sign, so a path is matched as written and never decoded.
//! - Every line ends in CR LF; a lone CR or LF, a folded line, a header name outside the token
//!   characters or a value with a control character is refused.
//! - `Content-Length` is the only framing: `Transfer-Encoding` is refused, a `POST` must carry
//!   exactly one length, and a `GET` none but zero. `Host` must appear, as HTTP/1.1 asks, and
//!   it, `Authorization`, `X-Eileen-Session` and the length may each appear once; the server
//!   checks the host's value against its own address.
//! - The head stops at [`MAX_HEAD`] bytes and [`MAX_HEADERS`] lines, the body at [`MAX_BODY`].

use std::fmt;

/// The longest request head taken, request line and headers with their final empty line.
pub const MAX_HEAD: usize = 8 * 1024;

/// The most header lines taken.
pub const MAX_HEADERS: usize = 64;

/// The longest body taken. A `PreToolUse` body carries a whole `Write`'s content.
pub const MAX_BODY: usize = 8 * 1024 * 1024;

/// A request method the endpoint serves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    /// `GET`.
    Get,
    /// `POST`.
    Post,
}

/// A request's head, with only the headers the endpoint reads.
#[derive(Clone, PartialEq, Eq)]
pub struct Head {
    /// The method.
    pub method: Method,
    /// The path, as written.
    pub path: String,
    /// The token of an `Authorization: Bearer` header.
    pub bearer: Option<String>,
    /// The `X-Eileen-Session` header.
    pub session: Option<String>,
    /// The `Host` header.
    pub host: Option<String>,
    /// The body's length.
    pub content_length: usize,
}

impl fmt::Debug for Head {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Head")
            .field("method", &self.method)
            .field("path", &self.path)
            .field("bearer", &self.bearer.as_ref().map(|_| "<hidden>"))
            .field("session", &self.session)
            .field("host", &self.host)
            .field("content_length", &self.content_length)
            .finish()
    }
}

/// Why a request was refused, each with the status it is answered with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum HttpError {
    /// The head or a line in it breaks the grammar above.
    #[error("malformed request: {0}")]
    Malformed(&'static str),
    /// A method other than `GET` or `POST`.
    #[error("method not allowed")]
    Method,
    /// A version other than `HTTP/1.1`.
    #[error("HTTP version not supported")]
    Version,
    /// `Transfer-Encoding` in any form.
    #[error("transfer encodings are not served")]
    TransferEncoding,
    /// A `POST` with no `Content-Length`.
    #[error("length required")]
    LengthRequired,
    /// A head past [`MAX_HEAD`] or [`MAX_HEADERS`].
    #[error("request head too large")]
    HeadTooLarge,
    /// A body past [`MAX_BODY`].
    #[error("request body too large")]
    BodyTooLarge,
}

impl HttpError {
    /// The status the endpoint answers with.
    #[must_use]
    pub const fn status(self) -> Status {
        match self {
            Self::Malformed(_) => Status::BadRequest,
            Self::Method => Status::MethodNotAllowed,
            Self::Version => Status::VersionNotSupported,
            Self::TransferEncoding => Status::NotImplemented,
            Self::LengthRequired => Status::LengthRequired,
            Self::HeadTooLarge => Status::HeadTooLarge,
            Self::BodyTooLarge => Status::PayloadTooLarge,
        }
    }
}

/// The statuses the endpoint answers with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// 200.
    Ok,
    /// 400.
    BadRequest,
    /// 401.
    Unauthorized,
    /// 403.
    Forbidden,
    /// 404.
    NotFound,
    /// 405.
    MethodNotAllowed,
    /// 411.
    LengthRequired,
    /// 413.
    PayloadTooLarge,
    /// 431.
    HeadTooLarge,
    /// 500.
    InternalError,
    /// 501.
    NotImplemented,
    /// 503.
    Unavailable,
    /// 505.
    VersionNotSupported,
}

impl Status {
    /// The code and reason phrase.
    #[must_use]
    pub const fn line(self) -> (u16, &'static str) {
        match self {
            Self::Ok => (200, "OK"),
            Self::BadRequest => (400, "Bad Request"),
            Self::Unauthorized => (401, "Unauthorized"),
            Self::Forbidden => (403, "Forbidden"),
            Self::NotFound => (404, "Not Found"),
            Self::MethodNotAllowed => (405, "Method Not Allowed"),
            Self::LengthRequired => (411, "Length Required"),
            Self::PayloadTooLarge => (413, "Payload Too Large"),
            Self::HeadTooLarge => (431, "Request Header Fields Too Large"),
            Self::InternalError => (500, "Internal Server Error"),
            Self::NotImplemented => (501, "Not Implemented"),
            Self::Unavailable => (503, "Service Unavailable"),
            Self::VersionNotSupported => (505, "HTTP Version Not Supported"),
        }
    }
}

/// Parses the head at the start of `buf`. `Ok(None)` while the head has not ended and could
/// still fit; otherwise the head and the number of bytes it took, after which the body starts.
///
/// # Errors
///
/// The [`HttpError`] that refuses the request, once its head has ended or reached
/// [`MAX_HEAD`]. Until then nothing is refused, so the server's read deadline bounds a client
/// that never ends its head.
pub fn parse_head(buf: &[u8]) -> Result<Option<(Head, usize)>, HttpError> {
    let Some(end) = find_head_end(buf) else {
        return if buf.len() >= MAX_HEAD { Err(HttpError::HeadTooLarge) } else { Ok(None) };
    };
    if end > MAX_HEAD {
        return Err(HttpError::HeadTooLarge);
    }
    // The head without its final CR LF and the empty line's LF, so every line ends in CR.
    let text = buf.get(..end - 3).ok_or(HttpError::Malformed("head"))?;
    let mut lines = text.split(|&b| b == b'\n');
    let request_line = lines.next().ok_or(HttpError::Malformed("request line"))?;
    let (method, path) = request_line_parts(strip_cr(request_line)?)?;
    let mut head =
        Head { method, path, bearer: None, session: None, host: None, content_length: 0 };
    let mut length = None;
    let mut count = 0_usize;
    for line in lines {
        count += 1;
        if count > MAX_HEADERS {
            return Err(HttpError::HeadTooLarge);
        }
        let (name, value) = header(strip_cr(line)?)?;
        if name.eq_ignore_ascii_case("transfer-encoding") {
            return Err(HttpError::TransferEncoding);
        } else if name.eq_ignore_ascii_case("content-length") {
            once(&mut length, content_length(value)?)?;
        } else if name.eq_ignore_ascii_case("authorization") {
            once(&mut head.bearer, bearer(value)?)?;
        } else if name.eq_ignore_ascii_case("x-eileen-session") {
            once(&mut head.session, value.to_owned())?;
        } else if name.eq_ignore_ascii_case("host") {
            once(&mut head.host, value.to_owned())?;
        }
    }
    if head.host.is_none() {
        return Err(HttpError::Malformed("host"));
    }
    head.content_length = match (method, length) {
        (Method::Post, None) => return Err(HttpError::LengthRequired),
        (Method::Get, Some(n)) if n > 0 => return Err(HttpError::Malformed("a GET with a body")),
        (_, n) => n.unwrap_or(0),
    };
    Ok(Some((head, end)))
}

/// The response to send, closing the connection after it.
#[must_use]
pub fn response(status: Status, body: &[u8]) -> Vec<u8> {
    let (code, reason) = status.line();
    let mut out = format!(
        "HTTP/1.1 {code} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\
         Connection: close\r\nCache-Control: no-store\r\n\r\n",
        body.len()
    )
    .into_bytes();
    out.extend_from_slice(body);
    out
}

/// The end of the head, just past its empty line, if `buf` holds it.
fn find_head_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|w| w == b"\r\n\r\n").map(|at| at + 4)
}

/// A line without its CR, refusing a line with no CR before its LF or a CR anywhere else.
fn strip_cr(line: &[u8]) -> Result<&str, HttpError> {
    let line = line.strip_suffix(b"\r").ok_or(HttpError::Malformed("a line ends without CR"))?;
    if line.contains(&b'\r') {
        return Err(HttpError::Malformed("a lone CR"));
    }
    str::from_utf8(line).map_err(|_| HttpError::Malformed("not UTF-8"))
}

fn request_line_parts(line: &str) -> Result<(Method, String), HttpError> {
    let mut parts = line.split(' ');
    let (Some(method), Some(target), Some(version), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Err(HttpError::Malformed("request line"));
    };
    let method = match method {
        "GET" => Method::Get,
        "POST" => Method::Post,
        _ if !method.is_empty() && method.bytes().all(is_tchar) => return Err(HttpError::Method),
        _ => return Err(HttpError::Malformed("method")),
    };
    if version != "HTTP/1.1" {
        return if version.starts_with("HTTP/") {
            Err(HttpError::Version)
        } else {
            Err(HttpError::Malformed("version"))
        };
    }
    let plain = |b: u8| b.is_ascii_graphic() && !matches!(b, b'?' | b'#' | b'%');
    if !target.starts_with('/') || !target.bytes().all(plain) {
        return Err(HttpError::Malformed("path"));
    }
    Ok((method, target.to_owned()))
}

fn header(line: &str) -> Result<(&str, &str), HttpError> {
    let (name, value) = line.split_once(':').ok_or(HttpError::Malformed("header"))?;
    if name.is_empty() || !name.bytes().all(is_tchar) {
        return Err(HttpError::Malformed("header name"));
    }
    let value = value.trim_matches([' ', '\t']);
    if !value.bytes().all(|b| b == b' ' || b == b'\t' || b.is_ascii_graphic()) {
        return Err(HttpError::Malformed("header value"));
    }
    Ok((name, value))
}

/// RFC 9110's token characters.
const fn is_tchar(b: u8) -> bool {
    b.is_ascii_alphanumeric()
        || matches!(
            b,
            b'!' | b'#'
                | b'$'
                | b'%'
                | b'&'
                | b'\''
                | b'*'
                | b'+'
                | b'-'
                | b'.'
                | b'^'
                | b'_'
                | b'`'
                | b'|'
                | b'~'
        )
}

fn content_length(value: &str) -> Result<usize, HttpError> {
    if value.is_empty() || value.len() > 10 || !value.bytes().all(|b| b.is_ascii_digit()) {
        return Err(HttpError::Malformed("content length"));
    }
    let n: usize = value.parse().map_err(|_| HttpError::Malformed("content length"))?;
    if n > MAX_BODY { Err(HttpError::BodyTooLarge) } else { Ok(n) }
}

fn bearer(value: &str) -> Result<String, HttpError> {
    let (scheme, token) = value.split_once(' ').ok_or(HttpError::Malformed("authorization"))?;
    if !scheme.eq_ignore_ascii_case("bearer") || token.is_empty() || token.contains([' ', '\t']) {
        return Err(HttpError::Malformed("authorization"));
    }
    Ok(token.to_owned())
}

fn once<T>(slot: &mut Option<T>, value: T) -> Result<(), HttpError> {
    if slot.is_some() {
        return Err(HttpError::Malformed("a header repeated"));
    }
    *slot = Some(value);
    Ok(())
}
