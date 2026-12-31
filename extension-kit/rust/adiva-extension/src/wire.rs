//! Packets: headers, an empty line and a JSON text of `Content-Length` bytes,
//! as in the Language Server Protocol. With the header `Stream: 3` the bytes
//! are no JSON, but the next ones of stream 3. `Content-Length` comes first.
//!
//! What is no packet does not end the conversation: a library that prints a
//! line to stdout writes between two of them, and the reader gives that line
//! and goes on with the next packet.

use std::io::{self, BufRead, BufReader, Read, Write};

use crate::limits;

const LENGTH: &str = "content-length:";
const STREAM: &str = "stream:";
/// The longest line that can be a header. Of a longer one this much is read
/// at a time.
const LINE: u64 = 4 * 1024;

/// What was read.
#[derive(Debug, PartialEq, Eq)]
pub enum Packet {
    /// The body of a message.
    Message(Vec<u8>),
    /// The next bytes of a stream.
    Piece { stream: u64, bytes: Vec<u8> },
    /// A line, or a part of a long one, that belongs to no message.
    Line(String),
    /// A packet of this many bytes was passed over: a message larger than
    /// [`limits::MESSAGE`], or a piece larger than [`limits::STREAM_PIECE`].
    TooLarge(u64),
}

/// The packets that come from `R`.
pub struct Packets<R> {
    from: BufReader<R>,
    /// The length of the packet whose headers are being read.
    length: Option<u64>,
    /// Its stream; an error for a header that names none.
    stream: Option<Result<u64, ()>>,
}

impl<R: Read> Packets<R> {
    pub fn new(from: R) -> Self {
        Self { from: BufReader::with_capacity(64 * 1024, from), length: None, stream: None }
    }

    /// Waits for the next packet. `None` when the other side has ended
    /// between two of them; an end inside one is an error.
    pub fn read(&mut self) -> io::Result<Option<Packet>> {
        loop {
            let mut line = Vec::new();
            (&mut self.from).take(LINE).read_until(b'\n', &mut line)?;
            if line.is_empty() {
                return match self.length {
                    Some(_) => Err(io::ErrorKind::UnexpectedEof.into()),
                    None => Ok(None),
                };
            }
            let text = String::from_utf8_lossy(&line);
            let text = text.trim_end_matches(['\r', '\n']);
            if let Some(length) = self.length {
                if text.is_empty() {
                    self.length = None;
                    return self.body(length).map(Some);
                }
                let header = text.to_ascii_lowercase();
                if let Some(stream) = header.strip_prefix(STREAM) {
                    self.stream = Some(stream.trim().parse().map_err(|_| ()));
                }
                continue;
            }
            // Lower case in ASCII keeps every byte in its place.
            let found = text.to_ascii_lowercase().rfind(LENGTH);
            let before = match found {
                Some(at) => {
                    let value = text[at + LENGTH.len()..].trim();
                    self.length = value.parse().ok();
                    if self.length.is_some() { &text[..at] } else { text }
                }
                None if text.to_ascii_lowercase().starts_with("content-type:") => "",
                None => text,
            };
            if !before.is_empty() {
                return Ok(Some(Packet::Line(before.to_owned())));
            }
        }
    }

    fn body(&mut self, length: u64) -> io::Result<Packet> {
        let stream = self.stream.take();
        let most = if stream.is_some() { limits::STREAM_PIECE } else { limits::MESSAGE };
        if length > most as u64 {
            if io::copy(&mut (&mut self.from).take(length), &mut io::sink())? < length {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            return Ok(Packet::TooLarge(length));
        }
        let mut body = vec![0; length as usize];
        self.from.read_exact(&mut body)?;
        Ok(match stream {
            None => Packet::Message(body),
            Some(Ok(stream)) => Packet::Piece { stream, bytes: body },
            Some(Err(())) => Packet::Line("a piece of a stream without its number".into()),
        })
    }
}

/// The packet of a message's body.
pub fn packet(body: &[u8]) -> Vec<u8> {
    let mut packet = format!("Content-Length: {}\r\n\r\n", body.len()).into_bytes();
    packet.extend_from_slice(body);
    packet
}

/// The packet of the next bytes of a stream.
pub fn piece(stream: u64, bytes: &[u8]) -> Vec<u8> {
    let headers = format!("Content-Length: {}\r\nStream: {stream}\r\n\r\n", bytes.len());
    [headers.as_bytes(), bytes].concat()
}

/// Writes a packet, and lets it go at once.
pub fn write(to: &mut impl Write, body: &[u8]) -> io::Result<()> {
    to.write_all(&packet(body))?;
    to.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(bytes: &[u8]) -> (Vec<Packet>, Option<io::ErrorKind>) {
        let mut packets = Packets::new(bytes);
        let mut read = Vec::new();
        loop {
            match packets.read() {
                Ok(Some(packet)) => read.push(packet),
                Ok(None) => return (read, None),
                Err(error) => return (read, Some(error.kind())),
            }
        }
    }

    fn message(body: &str) -> Packet {
        Packet::Message(body.into())
    }

    fn line(text: &str) -> Packet {
        Packet::Line(text.into())
    }

    #[test]
    fn what_is_written_is_read_again() {
        let mut bytes = Vec::new();
        write(&mut bytes, b"{}").unwrap();
        write(&mut bytes, "\"é\r\n\"".as_bytes()).unwrap();
        assert_eq!(read(&bytes), (vec![message("{}"), message("\"é\r\n\"")], None));
        let other = b"content-type: text\r\ncontent-length:2\nX-Other: 5\n\n{}";
        assert_eq!(read(other), (vec![message("{}")], None));
    }

    #[test]
    fn a_piece_of_a_stream_is_no_message() {
        let mut bytes = piece(3, b"\0\r\n\r\n");
        bytes.extend(b"Content-Length: 2\r\nstream: x\r\n\r\n{}");
        bytes.extend(piece(5, b""));
        bytes.extend(packet(b"{}"));
        bytes.extend(piece(7, &vec![0; limits::STREAM_PIECE + 1]));
        let expected = vec![
            Packet::Piece { stream: 3, bytes: b"\0\r\n\r\n".into() },
            line("a piece of a stream without its number"),
            Packet::Piece { stream: 5, bytes: vec![] },
            message("{}"),
            Packet::TooLarge(limits::STREAM_PIECE as u64 + 1),
        ];
        assert_eq!(read(&bytes), (expected, None));
    }

    #[test]
    fn what_a_library_prints_is_a_line_and_the_messages_go_on() {
        let bytes = b"hello: world\n\nContent-Length: x\nloading...Content-Length: 2\r\n\r\n{}bye";
        let expected = ["hello: world", "Content-Length: x", "loading..."].map(line);
        let (packets, end) = read(bytes);
        assert_eq!(packets[..3], expected);
        assert_eq!((&packets[3..], end), (&[message("{}"), line("bye")][..], None));
    }

    #[test]
    fn an_endless_line_is_read_in_parts() {
        let (packets, end) = read(&vec![b'x'; 2 * LINE as usize + 1]);
        let lengths = packets.iter().map(|packet| match packet {
            Packet::Line(line) => line.len() as u64,
            other => panic!("{other:?}"),
        });
        assert_eq!((lengths.collect::<Vec<_>>(), end), (vec![LINE, LINE, 1], None));
    }

    #[test]
    fn a_message_that_is_too_large_is_passed_over() {
        let mut bytes = Vec::new();
        let large = limits::MESSAGE + 1;
        write(&mut bytes, &vec![b'x'; large]).unwrap();
        write(&mut bytes, b"{}").unwrap();
        assert_eq!(read(&bytes), (vec![Packet::TooLarge(large as u64), message("{}")], None));
    }

    #[test]
    fn an_end_inside_a_message_is_an_error() {
        for bytes in [
            "Content-Length: 5\r\n",
            "Content-Length: 5\r\n\r\n{}",
            "Content-Length: 99999999\n\n{",
        ] {
            assert_eq!(read(bytes.as_bytes()), (vec![], Some(io::ErrorKind::UnexpectedEof)));
        }
    }
}
