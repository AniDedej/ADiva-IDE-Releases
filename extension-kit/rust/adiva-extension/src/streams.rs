//! Streams: bytes beside the messages, in pieces, so that nothing large holds
//! up a click. The same code is behind a program's streams and ADiva's.
//!
//! A stream of bytes is a connection with two directions. What a side has not
//! read yet has a limit, [`limits::STREAM_CREDIT`], and the other side waits
//! there. A stream of pictures has one direction and brings a picture when it
//! was asked for.

use std::collections::{HashMap, VecDeque};
use std::fmt;
use std::future::poll_fn;
use std::io::{self, Read, Write};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll, Waker};
use std::time::{Duration, Instant};

use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::limits;
use crate::messages::{CloseStream, Format, Frame, OpenStream, StreamCredit, StreamEnd, notice};

/// What brings messages and pieces to the other side.
pub trait Carrier: Send + Sync {
    /// Sends the body of a message, before the pieces that wait.
    fn message(&self, body: Vec<u8>);
    /// Sends the next bytes of a stream.
    fn piece(&self, stream: u64, bytes: &[u8]);
    /// Sends the body of a message once the pieces that wait are gone.
    fn after_pieces(&self, body: Vec<u8>);
}

impl<T: Carrier + ?Sized> Carrier for Arc<T> {
    fn message(&self, body: Vec<u8>) {
        (**self).message(body);
    }

    fn piece(&self, stream: u64, bytes: &[u8]) {
        (**self).piece(stream, bytes);
    }

    fn after_pieces(&self, body: Vec<u8>) {
        (**self).after_pieces(body);
    }
}

/// Who speaks: each side has numbers of its own for the streams it opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Adiva,
    Program,
}

impl Side {
    fn owns(self, stream: u64) -> bool {
        stream != 0 && stream.is_multiple_of(2) == (self == Self::Adiva)
    }
}

/// The streams that are open with the other side.
#[derive(Clone)]
pub struct Streams(Arc<Table>);

struct Table {
    side: Side,
    carrier: Box<dyn Carrier>,
    open: Mutex<Open>,
}

#[derive(Default)]
struct Open {
    /// How many this side has opened.
    opened: u64,
    pipes: HashMap<u64, Arc<Pipe>>,
    /// The other side has ended.
    is_over: bool,
}

struct Pipe {
    number: u64,
    is_pictures: bool,
    flow: Mutex<Flow>,
    changed: Condvar,
}

struct Flow {
    /// Bytes may go to the other side: neither has closed this direction.
    is_writable: bool,
    /// How many bytes it takes now.
    credit: usize,
    /// More may come from the other side.
    is_readable: bool,
    /// What came and was not read.
    arrived: VecDeque<u8>,
    /// How many more bytes the other side may send.
    promised: usize,
    /// How many were read since it was told of the last.
    read: usize,
    /// It ended with the other side.
    is_broken: bool,
    /// Someone on this side has it.
    is_taken: bool,
    /// Of pictures: one was asked for, is on its way, is here.
    is_asked: bool,
    coming: Option<Picture>,
    here: Option<Picture>,
    waker: Option<Waker>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl fmt::Debug for Streams {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Streams").field("side", &self.0.side).finish_non_exhaustive()
    }
}

impl fmt::Debug for Pipe {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Pipe").field(&self.number).finish()
    }
}

impl Streams {
    pub fn new(side: Side, carrier: impl Carrier + 'static) -> Self {
        Self(Arc::new(Table { side, carrier: Box::new(carrier), open: Mutex::default() }))
    }

    /// Opens a stream of bytes. A message then names its number to the other
    /// side. When the other side has ended, so has the stream.
    pub fn open(&self) -> Stream {
        self.stream(self.start(false))
    }

    /// Opens a stream of pictures.
    pub fn open_pictures(&self) -> PictureWriter {
        PictureWriter { pipe: self.start(true), streams: self.clone() }
    }

    fn start(&self, pictures: bool) -> Arc<Pipe> {
        let mut open = lock(&self.0.open);
        open.opened += 1;
        let stream = open.opened * 2 - u64::from(self.0.side == Side::Program);
        let pipe = Pipe::new(stream, pictures, true);
        if open.is_over {
            pipe.end_with_the_other_side();
            return pipe;
        }
        open.pipes.insert(stream, pipe.clone());
        drop(open);
        self.tell(OpenStream::METHOD, &OpenStream { stream, pictures });
        pipe
    }

    /// The stream of bytes with this number that the other side opened. Once
    /// only; none when it is closed already.
    pub fn take(&self, stream: u64) -> Option<Stream> {
        self.taken(stream, false).map(|pipe| self.stream(pipe))
    }

    /// The same for a stream of pictures.
    pub fn take_pictures(&self, stream: u64) -> Option<Pictures> {
        let pipe = self.taken(stream, true)?;
        Some(Pictures { pipe, streams: self.clone() })
    }

    fn taken(&self, stream: u64, pictures: bool) -> Option<Arc<Pipe>> {
        let pipe = self.find(stream).filter(|pipe| pipe.is_pictures == pictures)?;
        let was_taken = std::mem::replace(&mut lock(&pipe.flow).is_taken, true);
        (!was_taken).then_some(pipe)
    }

    fn stream(&self, pipe: Arc<Pipe>) -> Stream {
        let reader = StreamReader { pipe: pipe.clone(), streams: self.clone() };
        Stream { reader, writer: StreamWriter { pipe, streams: self.clone() } }
    }

    fn find(&self, stream: u64) -> Option<Arc<Pipe>> {
        lock(&self.0.open).pipes.get(&stream).cloned()
    }

    /// Takes a message about a stream. `None` when `method` is no such
    /// message; an error says what the other side did wrong, and that stream is
    /// closed.
    pub fn message(&self, method: &str, params: &str) -> Option<Result<(), String>> {
        Some(match method {
            OpenStream::METHOD => read(params).and_then(|open| self.opened(&open)),
            StreamCredit::METHOD => read(params).map(|credit| self.credited(&credit)),
            CloseStream::METHOD => read(params).map(|close| self.closed(&close)),
            Frame::METHOD => read(params).and_then(|frame| self.announced(frame)),
            _ => return None,
        })
    }

    fn opened(&self, &OpenStream { stream, pictures }: &OpenStream) -> Result<(), String> {
        let side = self.0.side;
        let mut open = lock(&self.0.open);
        if stream == 0 || side.owns(stream) || open.pipes.contains_key(&stream) {
            return Err(format!("{stream} cannot be the number of a new stream"));
        }
        if open.pipes.keys().filter(|number| !side.owns(**number)).count() >= limits::STREAMS {
            drop(open);
            self.close(stream, StreamEnd::Both);
            return Err(format!("there are {} streams already", limits::STREAMS));
        }
        if !open.is_over {
            open.pipes.insert(stream, Pipe::new(stream, pictures, false));
        }
        Ok(())
    }

    fn credited(&self, credit: &StreamCredit) {
        // One that is not there was closed while this was on its way.
        let Some(pipe) = self.find(credit.stream) else { return };
        let bytes = usize::try_from(credit.bytes).unwrap_or(usize::MAX);
        let mut flow = lock(&pipe.flow);
        flow.credit = if pipe.is_pictures { bytes } else { flow.credit.saturating_add(bytes) };
        pipe.changed.notify_all();
    }

    fn closed(&self, close: &CloseStream) {
        let Some(pipe) = self.find(close.stream) else { return };
        let mut flow = lock(&pipe.flow);
        flow.is_readable &= close.end == StreamEnd::Reading;
        flow.is_writable &= close.end == StreamEnd::Writing;
        self.settle(&pipe, flow);
    }

    fn announced(&self, frame: Frame) -> Result<(), String> {
        let Some(pipe) = self.find(frame.stream) else { return Ok(()) };
        let checked = frame.check();
        let mut flow = lock(&pipe.flow);
        if !flow.is_readable {
            return Ok(());
        }
        let wrong = match checked {
            Err(why) => Some(why),
            Ok(()) if !pipe.is_pictures => Some("it carries no pictures".into()),
            Ok(()) if !flow.is_asked => Some("no picture was asked for".into()),
            Ok(()) => None,
        };
        if let Some(why) = wrong {
            drop(flow);
            return Err(self.fault(&pipe, &why));
        }
        flow.is_asked = false;
        // Pictures are the same whichever stream brought them.
        let picture = Frame { stream: 0, ..frame };
        flow.coming =
            Some(Picture { frame: picture, bytes: Vec::with_capacity(frame.bytes as usize) });
        pipe.picture_came(&mut flow);
        Ok(())
    }

    /// Takes the next bytes of a stream; as [`message`](Self::message).
    pub fn piece(&self, stream: u64, bytes: &[u8]) -> Result<(), String> {
        let Some(pipe) = self.find(stream) else { return Ok(()) };
        let mut flow = lock(&pipe.flow);
        if !flow.is_readable {
            return Ok(());
        }
        if pipe.is_pictures {
            let room = flow
                .coming
                .as_ref()
                .map_or(0, |picture| picture.frame.bytes as usize - picture.bytes.len());
            if bytes.len() <= room {
                flow.coming.iter_mut().for_each(|picture| picture.bytes.extend_from_slice(bytes));
                pipe.picture_came(&mut flow);
                return Ok(());
            }
        } else if bytes.len() <= flow.promised {
            flow.promised -= bytes.len();
            flow.arrived.extend(bytes);
            pipe.changed.notify_all();
            return Ok(());
        }
        drop(flow);
        Err(self.fault(&pipe, "it brought more than was asked for"))
    }

    /// Ends a stream that is not as it should be.
    fn fault(&self, pipe: &Arc<Pipe>, why: &str) -> String {
        self.cut(pipe.number);
        format!("stream {}: {why}", pipe.number)
    }

    /// Closes a stream in both directions at once. Whoever has it here finds it
    /// broken.
    pub fn cut(&self, stream: u64) {
        let Some(pipe) = self.find(stream) else { return };
        self.close(stream, StreamEnd::Both);
        let mut flow = lock(&pipe.flow);
        (flow.is_readable, flow.is_writable, flow.is_broken) = (false, false, true);
        self.settle(&pipe, flow);
    }

    /// The other side has ended: all streams do.
    pub fn end(&self) {
        let mut open = lock(&self.0.open);
        open.is_over = true;
        let pipes = std::mem::take(&mut open.pipes);
        drop(open);
        pipes.values().for_each(|pipe| pipe.end_with_the_other_side());
    }

    /// Wakes who waits for the stream, and forgets it when nothing goes over
    /// it any more.
    fn settle(&self, pipe: &Arc<Pipe>, mut flow: MutexGuard<'_, Flow>) {
        pipe.wake(&mut flow);
        let is_over = !flow.is_readable && !flow.is_writable;
        drop(flow);
        if is_over {
            lock(&self.0.open).pipes.remove(&pipe.number);
        }
    }

    fn tell(&self, method: &str, params: &impl Serialize) {
        self.0.carrier.message(notice(method, params));
    }

    fn close(&self, stream: u64, end: StreamEnd) {
        let body = notice(CloseStream::METHOD, &CloseStream { stream, end });
        match end {
            StreamEnd::Writing => self.0.carrier.after_pieces(body),
            StreamEnd::Both | StreamEnd::Reading => self.0.carrier.message(body),
        }
    }

    /// This side is done with writing or reading.
    fn done_with(&self, pipe: &Arc<Pipe>, end: StreamEnd) {
        let mut flow = lock(&pipe.flow);
        let Flow { is_readable, is_writable, .. } = &mut *flow;
        let direction = if end == StreamEnd::Writing { is_writable } else { is_readable };
        let was_open = std::mem::replace(direction, false);
        self.settle(pipe, flow);
        if was_open {
            self.close(pipe.number, end);
        }
    }
}

fn read<T: DeserializeOwned>(params: &str) -> Result<T, String> {
    serde_json::from_str(params).map_err(|error| error.to_string())
}

impl Pipe {
    fn new(number: u64, is_pictures: bool, is_own: bool) -> Arc<Self> {
        let credit = if is_pictures { 0 } else { limits::STREAM_CREDIT };
        let flow = Flow {
            is_writable: !is_pictures || is_own,
            credit,
            is_readable: !is_pictures || !is_own,
            arrived: VecDeque::new(),
            promised: credit,
            read: 0,
            is_broken: false,
            is_taken: is_own,
            is_asked: false,
            coming: None,
            here: None,
            waker: None,
        };
        Arc::new(Self { number, is_pictures, flow: Mutex::new(flow), changed: Condvar::new() })
    }

    fn wake(&self, flow: &mut Flow) {
        self.changed.notify_all();
        flow.waker.take().into_iter().for_each(Waker::wake);
    }

    fn picture_came(&self, flow: &mut Flow) {
        let is_whole = |picture: &mut Picture| picture.bytes.len() as u64 == picture.frame.bytes;
        if let Some(picture) = flow.coming.take_if(is_whole) {
            flow.here = Some(picture);
            self.wake(flow);
        }
    }

    fn end_with_the_other_side(&self) {
        let mut flow = lock(&self.flow);
        (flow.is_readable, flow.is_writable, flow.is_broken) = (false, false, true);
        self.wake(&mut flow);
    }

    fn wait<'a>(&self, flow: MutexGuard<'a, Flow>) -> MutexGuard<'a, Flow> {
        self.changed.wait(flow).unwrap_or_else(PoisonError::into_inner)
    }
}

/// A connection with the other side. When both of its ends are dropped, it is
/// closed.
#[derive(Debug)]
pub struct Stream {
    pub reader: StreamReader,
    pub writer: StreamWriter,
}

/// Two are the same when they are of one stream.
impl PartialEq for Stream {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.reader.pipe, &other.reader.pipe)
    }
}

impl Stream {
    /// What messages call it.
    pub fn number(&self) -> u64 {
        self.reader.pipe.number
    }

    /// Its two ends, for two threads.
    pub fn split(self) -> (StreamReader, StreamWriter) {
        (self.reader, self.writer)
    }
}

impl Read for Stream {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        self.reader.read(into)
    }
}

impl Write for Stream {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.writer.write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Waits for bytes. It ends when the other side has closed its writing end,
/// and is an error when the other side has ended itself.
#[derive(Debug)]
pub struct StreamReader {
    pipe: Arc<Pipe>,
    streams: Streams,
}

impl Read for StreamReader {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        if into.is_empty() {
            return Ok(0);
        }
        let mut flow = lock(&self.pipe.flow);
        while flow.arrived.is_empty() {
            if flow.is_broken {
                return Err(io::ErrorKind::ConnectionAborted.into());
            }
            if !flow.is_readable {
                return Ok(0);
            }
            flow = self.pipe.wait(flow);
        }
        let count = flow.arrived.read(into)?;
        flow.read += count;
        if flow.is_readable && flow.read >= limits::STREAM_CREDIT / 2 {
            let bytes = std::mem::take(&mut flow.read);
            flow.promised += bytes;
            drop(flow);
            let credit = StreamCredit { stream: self.pipe.number, bytes: bytes as u64 };
            self.streams.tell(StreamCredit::METHOD, &credit);
        }
        Ok(count)
    }
}

impl Drop for StreamReader {
    fn drop(&mut self) {
        self.streams.done_with(&self.pipe, StreamEnd::Reading);
    }
}

/// Waits while the other side has not read what came before. An error when
/// nobody reads there any more.
#[derive(Debug)]
pub struct StreamWriter {
    pipe: Arc<Pipe>,
    streams: Streams,
}

impl Write for StreamWriter {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.is_empty() {
            return Ok(0);
        }
        let mut flow = lock(&self.pipe.flow);
        while flow.is_writable && flow.credit == 0 {
            flow = self.pipe.wait(flow);
        }
        if !flow.is_writable {
            return Err(io::ErrorKind::BrokenPipe.into());
        }
        let count = bytes.len().min(flow.credit).min(limits::STREAM_PIECE);
        flow.credit -= count;
        // The other side may be slow, and its messages have to come in.
        drop(flow);
        self.streams.0.carrier.piece(self.pipe.number, &bytes[..count]);
        Ok(count)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Drop for StreamWriter {
    fn drop(&mut self) {
        self.streams.done_with(&self.pipe, StreamEnd::Writing);
    }
}

/// A picture of a screen.
#[derive(Clone, PartialEq, Eq)]
pub struct Picture {
    frame: Frame,
    bytes: Vec<u8>,
}

impl fmt::Debug for Picture {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Frame { width, height, rotation, format, .. } = self.frame;
        write!(f, "Picture({width}x{height}, {format:?}, {rotation} turns)")
    }
}

impl Picture {
    /// `rotation` is how the device is held, in quarter turns to the left from
    /// upright; `width` and `height` are those of the picture, turned so. The
    /// rows of `bytes` begin at the top. An error when `bytes` are not a
    /// picture of that size, or it is too large.
    pub fn new(
        width: u32,
        height: u32,
        rotation: u8,
        format: Format,
        bytes: Vec<u8>,
    ) -> Result<Self, String> {
        let count = bytes.len() as u64;
        let frame = Frame { stream: 0, width, height, rotation, format, bytes: count };
        frame.check()?;
        Ok(Self { frame, bytes })
    }

    /// That of a display which is off.
    pub fn off(rotation: u8) -> Self {
        let frame = Frame { rotation: rotation % 4, ..Frame::default() };
        Self { frame, bytes: Vec::new() }
    }

    pub fn is_off(&self) -> bool {
        self.frame.width == 0
    }

    pub fn width(&self) -> u32 {
        self.frame.width
    }

    pub fn height(&self) -> u32 {
        self.frame.height
    }

    pub fn rotation(&self) -> u8 {
        self.frame.rotation
    }

    pub fn format(&self) -> Format {
        self.frame.format
    }

    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    pub fn into_bytes(self) -> Vec<u8> {
        self.bytes
    }
}

/// Sends the pictures of a screen, each when it was asked for. When it is
/// dropped, the screen keeps the last one.
#[derive(Debug)]
pub struct PictureWriter {
    pipe: Arc<Pipe>,
    streams: Streams,
}

impl PictureWriter {
    /// What messages call it.
    pub fn number(&self) -> u64 {
        self.pipe.number
    }

    /// Waits until a picture is asked for, which may be long while nobody sees
    /// the screen: the newest one is to be sent then. `false` once none is
    /// wanted any more.
    pub fn wait(&self) -> bool {
        let mut flow = lock(&self.pipe.flow);
        while flow.is_writable && flow.credit == 0 {
            flow = self.pipe.wait(flow);
        }
        flow.is_writable
    }

    /// Whether [`wait`](Self::wait) would return at once.
    pub fn is_asked(&self) -> bool {
        let flow = lock(&self.pipe.flow);
        !flow.is_writable || flow.credit > 0
    }

    /// Sends a picture once one is asked for. `false` when none is wanted any
    /// more.
    pub fn show(&mut self, picture: &Picture) -> bool {
        if !self.wait() {
            return false;
        }
        lock(&self.pipe.flow).credit = 0;
        let stream = self.pipe.number;
        self.streams.tell(Frame::METHOD, &Frame { stream, ..picture.frame });
        for piece in picture.bytes.chunks(limits::STREAM_PIECE) {
            if !lock(&self.pipe.flow).is_writable {
                return false;
            }
            self.streams.0.carrier.piece(stream, piece);
        }
        true
    }
}

impl Drop for PictureWriter {
    fn drop(&mut self) {
        self.streams.done_with(&self.pipe, StreamEnd::Writing);
    }
}

/// The pictures of a screen, one at a time.
#[derive(Debug)]
pub struct Pictures {
    pipe: Arc<Pipe>,
    streams: Streams,
}

/// Two are the same when they are of one stream.
impl PartialEq for Pictures {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.pipe, &other.pipe)
    }
}

impl Pictures {
    /// Asks for a picture and waits for it: to be called when the one before
    /// it was drawn, and only while the screen is seen. `None` when no more
    /// come. A picture whose wait was given up comes with the next call.
    pub async fn next(&mut self) -> Option<Picture> {
        poll_fn(|cx| self.poll_next(cx)).await
    }

    fn poll_next(&mut self, cx: &mut Context<'_>) -> Poll<Option<Picture>> {
        self.ask();
        let mut flow = lock(&self.pipe.flow);
        if let Some(picture) = flow.here.take() {
            return Poll::Ready(Some(picture));
        }
        if !flow.is_readable {
            return Poll::Ready(None);
        }
        flow.waker = Some(cx.waker().clone());
        Poll::Pending
    }

    /// The same for a thread. `None` also when none came within `limit`.
    pub fn next_within(&mut self, limit: Duration) -> Option<Picture> {
        self.ask();
        let until = Instant::now() + limit;
        let mut flow = lock(&self.pipe.flow);
        loop {
            let left = until.saturating_duration_since(Instant::now());
            if flow.here.is_some() || !flow.is_readable || left.is_zero() {
                return flow.here.take();
            }
            let waited = self.pipe.changed.wait_timeout(flow, left);
            flow = waited.unwrap_or_else(PoisonError::into_inner).0;
        }
    }

    /// Asks, unless a picture is on its way already.
    fn ask(&self) {
        let mut flow = lock(&self.pipe.flow);
        let is_on_its_way = flow.is_asked || flow.coming.is_some() || flow.here.is_some();
        if is_on_its_way || !flow.is_readable {
            return;
        }
        flow.is_asked = true;
        drop(flow);
        let credit = StreamCredit { stream: self.pipe.number, bytes: limits::PICTURE as u64 };
        self.streams.tell(StreamCredit::METHOD, &credit);
    }
}

impl Drop for Pictures {
    fn drop(&mut self) {
        self.streams.done_with(&self.pipe, StreamEnd::Reading);
    }
}

#[cfg(test)]
mod tests {
    use std::thread;

    use super::*;
    use crate::messages::Incoming;

    /// Brings all to the streams of the other side at once.
    #[derive(Clone, Default)]
    struct Wire(Arc<Mutex<Option<Streams>>>, Arc<Mutex<Vec<String>>>);

    impl Wire {
        fn other(&self) -> Option<Streams> {
            lock(&self.0).clone()
        }
    }

    impl Carrier for Wire {
        fn message(&self, body: Vec<u8>) {
            let Ok(Incoming::Notice { method, params }) = Incoming::read(&body) else {
                panic!("{body:?}")
            };
            lock(&self.1).push(format!("{method} {params}"));
            if let Some(other) = self.other() {
                other.message(&method, &params).expect("a message of streams").unwrap();
            }
        }

        fn piece(&self, stream: u64, bytes: &[u8]) {
            assert!(bytes.len() <= limits::STREAM_PIECE);
            if let Some(other) = self.other() {
                other.piece(stream, bytes).unwrap();
            }
        }

        fn after_pieces(&self, body: Vec<u8>) {
            self.message(body);
        }
    }

    /// Both sides, and what the program's says.
    fn both() -> (Streams, Streams, Wire) {
        let (to_program, to_adiva) = (Wire::default(), Wire::default());
        let adiva = Streams::new(Side::Adiva, to_program.clone());
        let program = Streams::new(Side::Program, to_adiva.clone());
        *lock(&to_program.0) = Some(program.clone());
        *lock(&to_adiva.0) = Some(adiva.clone());
        (adiva, program, to_adiva)
    }

    fn count(streams: &Streams) -> usize {
        lock(&streams.0.open).pipes.len()
    }

    #[test]
    fn bytes_go_both_ways_and_each_direction_ends_for_itself() {
        let (adiva, program, _) = both();
        let mut ours = adiva.open();
        assert_eq!((ours.number(), adiva.open().number()), (2, 4));
        let mut theirs = program.take(2).unwrap();
        assert!(program.take(2).is_none(), "once only");
        ours.write_all(b"hello").unwrap();
        let (mut read, write) = ours.split();
        drop(write);
        let mut said = String::new();
        theirs.read_to_string(&mut said).unwrap();
        assert_eq!(said, "hello");
        theirs.write_all(b"and back").unwrap();
        drop(theirs);
        said.clear();
        read.read_to_string(&mut said).unwrap();
        assert_eq!(said, "and back");
        drop(read);
        assert_eq!((count(&adiva), count(&program)), (0, 0));
    }

    #[test]
    fn a_writer_waits_for_who_reads() {
        let (adiva, program, _) = both();
        let ours = program.open();
        let mut theirs = adiva.take(ours.number()).unwrap();
        let sent: Vec<u8> =
            (0..limits::STREAM_CREDIT * 3).map(|number| (number % 251) as u8).collect();
        let (_reader, mut writer) = ours.split();
        let expected = sent.clone();
        let writing = thread::spawn(move || writer.write_all(&sent));
        while lock(&theirs.reader.pipe.flow).arrived.len() < limits::STREAM_CREDIT {
            thread::yield_now();
        }
        assert!(!writing.is_finished());
        let mut read = Vec::new();
        theirs.read_to_end(&mut read).unwrap();
        assert!(read == expected);
        writing.join().unwrap().unwrap();
    }

    #[test]
    fn a_writer_hears_that_nobody_reads_and_that_the_other_side_has_ended() {
        let (adiva, program, _) = both();
        let mut ours = program.open();
        let (reader, _writer) = adiva.take(ours.number()).unwrap().split();
        drop(reader);
        assert_eq!(ours.write(b"x").unwrap_err().kind(), io::ErrorKind::BrokenPipe);
        let waiting = thread::spawn(move || ours.read(&mut [0; 9]));
        program.end();
        let error = waiting.join().unwrap().unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::ConnectionAborted);
        assert_eq!(program.open().write(b"x").unwrap_err().kind(), io::ErrorKind::BrokenPipe);
    }

    #[test]
    fn a_picture_comes_when_it_was_asked_for() {
        let (adiva, program, wire) = both();
        let mut writer = program.open_pictures();
        let mut pictures = adiva.take_pictures(writer.number()).unwrap();
        assert!(adiva.take(writer.number()).is_none() && !writer.is_asked());
        assert_eq!(pictures.next_within(Duration::ZERO), None);
        assert!(writer.is_asked() && writer.wait());
        let picture = |size: u32, value: u8| {
            let bytes = vec![value; (size * size * 4) as usize];
            Picture::new(size, size, 1, Format::Bgra8, bytes).unwrap()
        };
        assert!(writer.show(&picture(200, 1)));
        assert!(!writer.is_asked(), "one for each time");
        assert_eq!(pictures.next_within(Duration::ZERO), Some(picture(200, 1)));

        let sending = thread::spawn(move || {
            let shown = writer.show(&picture(3, 2)) && writer.show(&Picture::off(0));
            (shown, writer)
        });
        let limit = Duration::from_secs(20);
        assert_eq!(pictures.next_within(limit), Some(picture(3, 2)));
        assert!(pictures.next_within(limit).unwrap().is_off());
        let (shown, mut writer) = sending.join().unwrap();
        assert!(shown);
        drop(pictures);
        assert!(!writer.show(&picture(3, 3)));
        drop(writer);
        assert_eq!((count(&adiva), count(&program)), (0, 0));
        let frames = lock(&wire.1).iter().filter(|said| said.contains("screen/frame")).count();
        assert_eq!(frames, 3);
    }

    #[test]
    fn a_picture_is_awaited_and_its_end_too() {
        struct Flag(std::sync::atomic::AtomicBool);
        impl std::task::Wake for Flag {
            fn wake(self: Arc<Self>) {
                self.0.store(true, std::sync::atomic::Ordering::SeqCst);
            }
        }
        let (adiva, program, _) = both();
        let mut writer = program.open_pictures();
        let mut pictures = adiva.take_pictures(writer.number()).unwrap();
        let flag = Arc::new(Flag(false.into()));
        let waker = Waker::from(flag.clone());
        let mut cx = Context::from_waker(&waker);
        assert_eq!(pictures.poll_next(&mut cx), Poll::Pending);
        assert!(writer.show(&Picture::off(0)));
        assert!(flag.0.swap(false, std::sync::atomic::Ordering::SeqCst));
        assert_eq!(pictures.poll_next(&mut cx), Poll::Ready(Some(Picture::off(0))));
        assert_eq!(pictures.poll_next(&mut cx), Poll::Pending);
        drop(writer);
        assert!(flag.0.load(std::sync::atomic::Ordering::SeqCst));
        assert_eq!(pictures.poll_next(&mut cx), Poll::Ready(None));
    }

    /// What a side does wrong costs it that stream and no more.
    #[test]
    fn a_stream_that_is_not_as_it_should_be_is_closed() {
        let wire = Wire::default();
        let adiva = Streams::new(Side::Adiva, wire.clone());
        let say = |method: &str, params: &str| adiva.message(method, params).unwrap();
        for (params, why) in [
            (r#"{"stream": 0}"#, "cannot be the number"),
            (r#"{"stream": 2}"#, "cannot be the number"),
            (r#"{"stream": "a"}"#, "invalid type"),
        ] {
            assert!(say(OpenStream::METHOD, params).unwrap_err().contains(why), "{params}");
        }
        for number in [1, 3, 5] {
            let pictures = number > 1;
            say(OpenStream::METHOD, &format!(r#"{{"stream":{number},"pictures":{pictures}}}"#))
                .unwrap();
        }
        assert!(say(OpenStream::METHOD, r#"{"stream": 1}"#).is_err());
        let mut stream = adiva.take(1).unwrap();
        adiva.piece(1, &vec![0; limits::STREAM_CREDIT]).unwrap();
        assert!(adiva.piece(1, b"x").unwrap_err().contains("stream 1: it brought more"));
        assert!(stream.write(b"x").is_err());
        let frame = |bytes: u32| {
            format!(
                r#"{{"stream":3,"width":2,"height":1,"rotation":0,"format":"rgb8","bytes":{bytes}}}"#
            )
        };
        assert!(say(Frame::METHOD, &frame(6)).unwrap_err().contains("was asked for"));
        let mut pictures = adiva.take_pictures(5).unwrap();
        assert_eq!(pictures.next_within(Duration::ZERO), None);
        let frame = |bytes: u32| frame(bytes).replace(r#""stream":3"#, r#""stream":5"#);
        assert!(say(Frame::METHOD, &frame(7)).unwrap_err().contains("has 6 bytes, not 7"));
        assert_eq!(count(&adiva), 0);
        // What was on its way when it closed is no fault.
        assert_eq!(adiva.piece(1, b"x"), Ok(()));
        assert_eq!(say(CloseStream::METHOD, r#"{"stream": 1}"#), Ok(()));
        assert_eq!(adiva.message("ping", "{}"), None);
        let closed = lock(&wire.1).iter().filter(|said| said.contains(r#""end":"both""#)).count();
        assert_eq!(closed, 3);
    }

    #[test]
    fn there_are_not_more_streams_than_the_limit() {
        let adiva = Streams::new(Side::Adiva, Wire::default());
        let open = |number: usize| {
            let params = format!(r#"{{"stream":{}}}"#, number * 2 + 1);
            adiva.message(OpenStream::METHOD, &params).unwrap()
        };
        assert!((0..limits::STREAMS).all(|number| open(number).is_ok()));
        assert!(open(limits::STREAMS).unwrap_err().contains("256 streams"));
        assert_eq!(adiva.open().number(), 2, "ADiva's own are not counted");
    }

    #[test]
    fn a_picture_has_the_bytes_that_its_size_says() {
        assert!(Picture::new(2, 2, 0, Format::Rgb8, vec![0; 12]).is_ok());
        for (width, height, rotation, bytes) in
            [(2, 2, 0, 11), (0, 2, 0, 0), (2, 2, 4, 12), (u32::MAX, u32::MAX, 0, 0)]
        {
            assert!(Picture::new(width, height, rotation, Format::Rgb8, vec![0; bytes]).is_err());
        }
        let large = vec![0; limits::PICTURE + 4];
        let width = large.len() as u32 / 4;
        assert!(Picture::new(width, 1, 0, Format::Bgra8, large).unwrap_err().contains("64 MB"));
    }
}
