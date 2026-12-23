//! The two blocking loops between stdio and the session.

use std::io::{self, Read};
use std::num::NonZeroUsize;

use eileen_rt::channel::bounded;
use eileen_rt::task::spawn_blocking;

use super::{QUEUED, read_lines, write_lines};

async fn lines_of(input: impl Read + Send + 'static) -> Vec<String> {
    let (lines, mut taken) = bounded("test.lines", NonZeroUsize::MIN);
    let reading = spawn_blocking("test.stdin", move || read_lines(input, &lines));
    let mut all = Vec::new();
    while let Some(line) = taken.recv().await {
        all.push(line);
    }
    reading.await.unwrap();
    all
}

/// Gives one byte a read, with an interruption before each.
struct Slow(Vec<u8>, bool);

impl Read for Slow {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.1 = !self.1;
        if self.1 {
            return Err(io::ErrorKind::Interrupted.into());
        }
        let Some((&first, rest)) = self.0.split_first() else { return Ok(0) };
        buf[0] = first;
        self.0 = rest.to_vec();
        Ok(1)
    }
}

#[tokio::test]
async fn every_line_is_passed_on_without_blank_ones_however_it_arrives() {
    let input = b"{\"id\":1}\r\n\n  \n{\"id\":\xff}\nlast\ncut short".to_vec();
    let expected = ["{\"id\":1}", "{\"id\":\u{FFFD}}", "last"];
    assert_eq!(lines_of(io::Cursor::new(input.clone())).await, expected);
    assert_eq!(lines_of(Slow(input, false)).await, expected);
}

#[tokio::test]
async fn a_line_longer_than_the_protocol_has_ends_the_session() {
    let mut input = b"first\n".to_vec();
    input.resize(17 * 1024 * 1024, b'x');
    input.extend_from_slice(b"\nafter\n");
    assert_eq!(lines_of(io::Cursor::new(input)).await, ["first"]);
}

#[tokio::test]
async fn each_reply_is_one_line_and_is_flushed() {
    let (replies, given) = bounded("test.replies", QUEUED);
    let writing = spawn_blocking("test.stdout", move || {
        let mut output = io::BufWriter::with_capacity(1024, Vec::new());
        write_lines(given, &mut output);
        assert!(output.buffer().is_empty(), "flushed");
        output.into_inner().unwrap()
    });
    replies.send("{\"id\":1}".to_owned()).await.unwrap();
    replies.send("{\"id\":2}".to_owned()).await.unwrap();
    drop(replies);
    assert_eq!(writing.await.unwrap(), b"{\"id\":1}\n{\"id\":2}\n");
}
