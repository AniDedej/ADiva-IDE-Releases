//! The program's side of the conversation.

use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::marker::PhantomData;
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, Weak};
use std::thread;
use std::time::Duration;

use serde::de::DeserializeOwned;

use crate::messages::{
    Call, CallTool, Cancel, CheckSetting, CheckedSetting, DebugTool, Debugged, Done, Event, FAILED,
    GuardConnection, Hello, INVALID_PARAMS, Id, Incoming, OpenScreen, Outcome, PROTOCOL, Ping,
    Plan, PlanTool, PrepareRun, PreparedRun, Question, SetView, Shutdown, Tell, ToolAnswer,
    UNKNOWN_METHOD, ViewEvent, Welcome, answer, notice, refusal, request,
};
use crate::streams::{Carrier, PictureWriter, Side, Stream, Streams};
use crate::view::Node;
use crate::wire::{self, Packet, Packets};

/// How long a program goes on once its stdin has ended.
const LAST_WORK: Duration = Duration::from_secs(3);

/// A program of an extension. The messages come one after the other, so what
/// takes long belongs on a thread of its own: while one is worked on, the
/// others wait, and ADiva says after about 20 seconds that the extension does
/// not respond.
pub trait Extension: Send + 'static {
    /// The program's version, to be compared with the manifest's.
    fn version(&self) -> Option<String> {
        None
    }

    /// Comes first. An error ends the program, and its words are shown.
    fn start(&mut self, host: Host, hello: Hello) -> Result<(), String>;

    fn event(&mut self, event: Event);

    /// Something that ADiva waits for. Each request has its [`Reply`], which
    /// may be given later, and from any thread. One that is dropped says that
    /// there was no answer.
    fn request(&mut self, request: Request);

    /// Comes last: the extension was turned off or changed, or ADiva closes.
    /// What the program has started must end now.
    fn stop(&mut self) {}
}

/// What ADiva asks a program.
#[derive(Debug)]
#[non_exhaustive]
pub enum Request {
    View(ViewEvent, Reply<Outcome>),
    CheckSetting(CheckSetting, Reply<CheckedSetting>),
    PrepareRun(PrepareRun, Reply<PreparedRun>),
    PlanTool(PlanTool, Reply<Plan>),
    CallTool(CallTool, Reply<ToolAnswer>),
    /// The answer names a stream that [`Host::open_stream`] opened.
    DebugTool(DebugTool, Reply<Debugged>),
    /// The stream is the connection: dropped, it is closed. ADiva sends its
    /// first bytes once this is answered.
    Guard(GuardConnection, Stream, Reply<Done>),
}

impl Request {
    /// What it asks for cannot be done, for this reason.
    pub fn refuse(self, why: &str) {
        match self {
            Self::View(_, reply) => reply.refuse(why),
            Self::CheckSetting(_, reply) => reply.refuse(why),
            Self::PrepareRun(_, reply) => reply.refuse(why),
            Self::PlanTool(_, reply) => reply.refuse(why),
            Self::CallTool(_, reply) => reply.refuse(why),
            Self::DebugTool(_, reply) => reply.refuse(why),
            Self::Guard(_, _, reply) => reply.refuse(why),
        }
    }
}

/// Why a question has no answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    /// ADiva's words.
    Refused(String),
    /// ADiva has ended, or ends this program.
    Gone,
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Refused(words) => words,
            Self::Gone => "ADiva has ended",
        })
    }
}

impl std::error::Error for Failure {}

/// ADiva, for telling and asking it something, from any thread.
#[derive(Clone)]
pub struct Host {
    door: Arc<Door>,
    streams: Streams,
}

struct Door {
    /// Gone once ADiva does not listen any more.
    output: Mutex<Option<Box<dyn Write + Send>>>,
    /// The messages that wait for the output: a piece of a stream lets them
    /// go first.
    messages: AtomicUsize,
    written: Condvar,
    revision: AtomicU64,
    asked: Mutex<Asked>,
}

/// The questions that wait for ADiva's answer.
#[derive(Default)]
struct Asked {
    last: u64,
    waiting: HashMap<u64, Sender<Result<String, String>>>,
    is_over: bool,
}

impl std::fmt::Debug for Host {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Host").finish_non_exhaustive()
    }
}

impl Host {
    fn new(output: impl Write + Send + 'static) -> Self {
        let door = Arc::new(Door {
            output: Mutex::new(Some(Box::new(output))),
            messages: AtomicUsize::new(0),
            written: Condvar::new(),
            revision: AtomicU64::new(0),
            asked: Mutex::default(),
        });
        let streams = Streams::new(Side::Program, Arc::downgrade(&door));
        Self { door, streams }
    }

    /// Tells ADiva something. Waits while ADiva has not read what came
    /// before; once ADiva is gone it does nothing.
    pub fn send(&self, tell: impl Into<Tell>) {
        self.door.write(&tell.into().body());
    }

    /// Sends a tree with the next revision, which it returns.
    pub fn show(&self, view: &str, tree: Node) -> u64 {
        self.show_titled(view, None, tree)
    }

    /// The same, with a title for a dialog.
    pub fn show_titled(&self, view: &str, title: Option<String>, tree: Node) -> u64 {
        // Under the lock, so that a later revision is never sent first.
        self.door.write_with(|| {
            let rev = self.door.revision.fetch_add(1, Ordering::Relaxed) + 1;
            let set = Tell::SetView(SetView { view: view.to_owned(), rev, title, tree });
            (set.body(), rev)
        })
    }

    /// Asks ADiva and waits for the answer, however long the developer takes.
    /// Not on the thread that has the messages: they would wait too, and ADiva
    /// would say that the extension does not respond.
    pub fn ask<Q: Question>(&self, question: Q) -> Result<Q::Answer, Failure> {
        self.start(question).wait()
    }

    /// Asks ADiva, and leaves the waiting to the caller.
    pub fn start<Q: Question>(&self, question: Q) -> Pending<Q::Answer> {
        let (to, from) = channel();
        let mut asked = lock(&self.door.asked);
        asked.last += 1;
        let id = asked.last;
        // Without the sender the answer is that ADiva is gone.
        if !asked.is_over {
            asked.waiting.insert(id, to);
        }
        drop(asked);
        self.door.write(&request(&Id::Number(id), &question));
        Pending { door: self.door.clone(), id, from, answer: PhantomData }
    }

    /// Opens a stream, whose number a message then says.
    pub fn open_stream(&self) -> Stream {
        self.streams.open()
    }

    /// Opens the pictures for the [`Screen`](crate::Screen) with this id.
    pub fn open_screen(&self, view: &str, id: &str) -> PictureWriter {
        let pictures = self.streams.open_pictures();
        let (view, id) = (view.to_owned(), id.to_owned());
        self.send(OpenScreen { view, id, stream: pictures.number() });
        pictures
    }
}

impl Door {
    fn write(&self, body: &[u8]) {
        self.write_with(|| (body.to_vec(), ()));
    }

    fn write_with<T>(&self, body: impl FnOnce() -> (Vec<u8>, T)) -> T {
        self.messages.fetch_add(1, Ordering::SeqCst);
        let mut output = lock(&self.output);
        let (body, result) = body();
        put(&mut output, &wire::packet(&body));
        self.messages.fetch_sub(1, Ordering::SeqCst);
        self.written.notify_all();
        result
    }

    /// Nobody reads any more.
    fn close(&self) {
        *lock(&self.output) = None;
        let mut asked = lock(&self.asked);
        asked.is_over = true;
        asked.waiting.clear();
    }
}

fn put(output: &mut Option<Box<dyn Write + Send>>, packet: &[u8]) {
    // The end of ADiva is also the end of stdin, which ends the program.
    if output
        .as_mut()
        .is_some_and(|output| output.write_all(packet).and_then(|()| output.flush()).is_err())
    {
        *output = None;
    }
}

/// Each stream is written by one thread, and waits here: nothing of it is
/// queued.
impl Carrier for Weak<Door> {
    fn message(&self, body: Vec<u8>) {
        if let Some(door) = self.upgrade() {
            door.write(&body);
        }
    }

    fn piece(&self, stream: u64, bytes: &[u8]) {
        let Some(door) = self.upgrade() else { return };
        let packet = wire::piece(stream, bytes);
        let output = lock(&door.output);
        let is_behind =
            |_: &mut Option<Box<dyn Write + Send>>| door.messages.load(Ordering::SeqCst) > 0;
        let output = door.written.wait_while(output, is_behind);
        put(&mut output.unwrap_or_else(PoisonError::into_inner), &packet);
    }

    fn after_pieces(&self, body: Vec<u8>) {
        self.message(body);
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A question on its way. When it is dropped before the answer has come, ADiva
/// hears that nobody waits: an installation is cancelled, a dialog closes.
pub struct Pending<A> {
    door: Arc<Door>,
    id: u64,
    from: Receiver<Result<String, String>>,
    answer: PhantomData<fn() -> A>,
}

impl<A> std::fmt::Debug for Pending<A> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Pending").field(&self.id).finish()
    }
}

impl<A: DeserializeOwned> Pending<A> {
    pub fn wait(self) -> Result<A, Failure> {
        self.from.recv().map_or(Err(Failure::Gone), read_answer)
    }

    /// `None` when there was no answer within `limit`: it may still come.
    pub fn wait_for(&mut self, limit: Duration) -> Option<Result<A, Failure>> {
        match self.from.recv_timeout(limit) {
            Ok(result) => Some(read_answer(result)),
            Err(RecvTimeoutError::Disconnected) => Some(Err(Failure::Gone)),
            Err(RecvTimeoutError::Timeout) => None,
        }
    }
}

fn read_answer<A: DeserializeOwned>(result: Result<String, String>) -> Result<A, Failure> {
    let answer = result.map_err(Failure::Refused)?;
    serde_json::from_str(&answer).map_err(|error| Failure::Refused(error.to_string()))
}

impl<A> Drop for Pending<A> {
    fn drop(&mut self) {
        // It is not there once the answer has come.
        if lock(&self.door.asked).waiting.remove(&self.id).is_some() {
            self.door.write(&notice(Cancel::METHOD, &Cancel { id: Id::Number(self.id) }));
        }
    }
}

/// The requests that are being worked on, and whether ADiva gave them up.
type Open = Arc<Mutex<HashMap<Id, Arc<AtomicBool>>>>;

/// The answer to a [`Request`], still to be given. When it is dropped
/// without one, ADiva hears that there was none.
pub struct Reply<A> {
    host: Host,
    id: Id,
    cancelled: Arc<AtomicBool>,
    open: Open,
    is_given: bool,
    answer: PhantomData<fn(A)>,
}

impl<A> std::fmt::Debug for Reply<A> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Reply").field(&self.id).finish()
    }
}

impl<A> Reply<A> {
    /// It was not done, for this reason, which the developer or the agent
    /// reads.
    pub fn refuse(mut self, why: &str) {
        self.send(&refusal(&self.id, FAILED, why));
    }

    /// Whether ADiva has stopped waiting: the work can end, and the answer is
    /// not read.
    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }

    fn send(&mut self, body: &[u8]) {
        self.is_given = true;
        lock(&self.open).remove(&self.id);
        self.host.door.write(body);
    }
}

impl<A: serde::Serialize> Reply<A> {
    pub fn give(mut self, answer: A) {
        self.send(&self::answer(&self.id, &answer));
    }

    /// It was done, and there is nothing to say about it.
    pub fn done(self)
    where
        A: Default,
    {
        self.give(A::default());
    }
}

impl<A> Drop for Reply<A> {
    fn drop(&mut self) {
        if !self.is_given {
            self.send(&refusal(&self.id, FAILED, "The extension gave no answer."));
        }
    }
}

/// Runs the extension over stdin and stdout until ADiva ends it. Nothing else
/// may write to stdout; what goes to stderr is shown in ADiva's Output window.
///
/// The end of stdin ends the program too, even when the extension is stuck, so
/// that nothing is left behind when ADiva itself was killed.
pub fn serve(extension: impl Extension) -> ExitCode {
    let end_soon = |limit: Duration| {
        thread::spawn(move || {
            thread::sleep(limit);
            say("The program did not end in time.");
            std::process::exit(1);
        });
    };
    match run(io::stdin(), io::stdout(), extension, end_soon) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            say(error);
            ExitCode::FAILURE
        }
    }
}

/// Writes to stderr, which nobody reads once ADiva was killed. `eprintln!` would
/// panic then, on the very thread that ends the program.
fn say(text: impl std::fmt::Display) {
    let _ = writeln!(io::stderr(), "{text}");
}

/// [`serve`] over other streams, for tests. Returns when the extension has
/// ended, with its words when it could not start. A thread goes on reading
/// `input` until that ends.
pub fn serve_on(
    input: impl Read + Send + 'static,
    output: impl Write + Send + 'static,
    extension: impl Extension,
) -> Result<(), String> {
    run(input, output, extension, |_| {})
}

/// What the reader hands to the extension's thread, in order.
enum Work {
    Start(Id, Box<Hello>),
    Event(Event),
    Request(Request),
    Ping(Id),
    Stop,
}

/// `end_soon` is called once the extension has been told to end, with the time
/// it has.
fn run(
    input: impl Read + Send + 'static,
    output: impl Write + Send + 'static,
    mut extension: impl Extension,
    end_soon: impl FnOnce(Duration) + Send + 'static,
) -> Result<(), String> {
    let host = Host::new(output);
    let _closing = Closing(host.clone());
    let (to, work) = channel();
    let reader = Reader { host: host.clone(), open: Open::default(), to };
    thread::Builder::new()
        .name("adiva-messages".into())
        .spawn(move || {
            end_soon(reader.read(input));
            // Nobody answers any more, and no more bytes come.
            reader.host.streams.end();
            let mut asked = lock(&reader.host.door.asked);
            asked.is_over = true;
            asked.waiting.clear();
            drop(asked);
            // An error means that the extension has ended already.
            let _ = reader.to.send(Work::Stop);
        })
        .map_err(|error| error.to_string())?;

    let started = start(&mut extension, &host, &work);
    if started == Ok(true) {
        for work in work {
            match work {
                Work::Event(event) => extension.event(event),
                Work::Request(request) => extension.request(request),
                Work::Ping(id) => host.door.write(&answer(&id, &Done {})),
                Work::Start(id, _) => {
                    host.door.write(&refusal(&id, FAILED, "The program runs already."));
                }
                Work::Stop => break,
            }
        }
        extension.stop();
    }
    started.map(|_| ())
}

/// ADiva sees the end when this goes, also after a panic: the reader and
/// threads of the extension may still hold the host.
struct Closing(Host);

impl Drop for Closing {
    fn drop(&mut self) {
        self.0.door.close();
        self.0.streams.end();
    }
}

/// Waits for the [`Hello`] and answers it. `false` when the end came first.
fn start(
    extension: &mut impl Extension,
    host: &Host,
    work: &Receiver<Work>,
) -> Result<bool, String> {
    for work in work {
        match work {
            Work::Start(id, hello) => {
                let started = if hello.protocol < PROTOCOL {
                    Err(format!("This program needs an ADiva that speaks protocol {PROTOCOL}."))
                } else {
                    let version = extension.version();
                    extension.start(host.clone(), *hello).map(|()| version)
                };
                match started {
                    Ok(version) => {
                        host.door.write(&answer(&id, &Welcome { protocol: PROTOCOL, version }));
                        return Ok(true);
                    }
                    Err(why) => {
                        host.door.write(&refusal(&id, FAILED, &why));
                        return Err(why);
                    }
                }
            }
            Work::Request(request) => request.refuse("The program has not started yet."),
            Work::Ping(id) => host.door.write(&answer(&id, &Done {})),
            Work::Event(_) => {}
            Work::Stop => return Ok(false),
        }
    }
    Ok(false)
}

struct Reader {
    host: Host,
    open: Open,
    to: Sender<Work>,
}

impl Reader {
    /// Reads until the end is asked for or comes, and says how long the
    /// extension has for it.
    fn read(&self, input: impl Read) -> Duration {
        let mut packets = Packets::new(input);
        loop {
            let work = match packets.read() {
                Ok(Some(Packet::Message(body))) => match Incoming::read(&body) {
                    Ok(Incoming::Notice { method, params }) if method == Shutdown::METHOD => {
                        break serde_json::from_str(&params)
                            .map_or(LAST_WORK, |end: Shutdown| Duration::from_secs(end.seconds));
                    }
                    Ok(message) => self.work(message),
                    Err(error) => {
                        say(format_args!("A message from ADiva cannot be read: {error}"));
                        None
                    }
                },
                Ok(Some(Packet::Piece { stream, bytes })) => {
                    if let Err(why) = self.host.streams.piece(stream, &bytes) {
                        say(format_args!("ADiva: {why}"));
                    }
                    None
                }
                // Nobody else writes here.
                Ok(Some(Packet::Line(_) | Packet::TooLarge(_))) => None,
                Ok(None) | Err(_) => break LAST_WORK,
            };
            if work.is_some_and(|work| self.to.send(work).is_err()) {
                break LAST_WORK;
            }
        }
    }

    fn work(&self, message: Incoming) -> Option<Work> {
        match message {
            Incoming::Request { id, method, params } => match self.asked(&id, &method, &params) {
                Some(Ok(work)) => Some(work),
                Some(Err(error)) => {
                    self.host.door.write(&refusal(&id, INVALID_PARAMS, &error.to_string()));
                    None
                }
                None => {
                    let why = format!("This program does not know `{method}`.");
                    self.host.door.write(&refusal(&id, UNKNOWN_METHOD, &why));
                    None
                }
            },
            Incoming::Notice { method, params } if method == Cancel::METHOD => {
                let cancel: Cancel = serde_json::from_str(&params).ok()?;
                if let Some(cancelled) = lock(&self.open).get(&cancel.id) {
                    cancelled.store(true, Ordering::Relaxed);
                }
                None
            }
            Incoming::Notice { method, params } => {
                if let Some(taken) = self.host.streams.message(&method, &params) {
                    if let Err(why) = taken {
                        say(format_args!("`{method}` from ADiva: {why}"));
                    }
                    return None;
                }
                match Event::read(&method, &params)? {
                    Ok(event) => Some(Work::Event(event)),
                    Err(error) => {
                        say(format_args!("`{method}` from ADiva cannot be read: {error}"));
                        None
                    }
                }
            }
            Incoming::Answer { id, result } => {
                if let Id::Number(id) = id
                    && let Some(to) = lock(&self.host.door.asked).waiting.remove(&id)
                {
                    // An error means that nobody waits any more.
                    let _ = to.send(result);
                }
                None
            }
        }
    }

    /// `None` for a request that this program does not know.
    fn asked(&self, id: &Id, method: &str, params: &str) -> Option<serde_json::Result<Work>> {
        Some(match method {
            Hello::METHOD => {
                serde_json::from_str(params).map(|hello| Work::Start(id.clone(), hello))
            }
            Ping::METHOD => Ok(Work::Ping(id.clone())),
            ViewEvent::METHOD => self.request(id, params, Request::View),
            CheckSetting::METHOD => self.request(id, params, Request::CheckSetting),
            PrepareRun::METHOD => self.request(id, params, Request::PrepareRun),
            PlanTool::METHOD => self.request(id, params, Request::PlanTool),
            CallTool::METHOD => self.request(id, params, Request::CallTool),
            DebugTool::METHOD => self.request(id, params, Request::DebugTool),
            GuardConnection::METHOD => {
                serde_json::from_str(params).and_then(|connection: GuardConnection| {
                    let stream = self.host.streams.take(connection.stream).ok_or_else(|| {
                        serde::de::Error::custom("the connection was closed again")
                    })?;
                    Ok(Work::Request(Request::Guard(connection, stream, self.reply(id.clone()))))
                })
            }
            _ => return None,
        })
    }

    fn request<C: Call + DeserializeOwned>(
        &self,
        id: &Id,
        params: &str,
        request: impl FnOnce(C, Reply<C::Answer>) -> Request,
    ) -> serde_json::Result<Work> {
        let call = serde_json::from_str(params)?;
        Ok(Work::Request(request(call, self.reply(id.clone()))))
    }

    fn reply<A>(&self, id: Id) -> Reply<A> {
        let cancelled = Arc::<AtomicBool>::default();
        lock(&self.open).insert(id.clone(), cancelled.clone());
        let (host, open) = (self.host.clone(), self.open.clone());
        Reply { host, id, cancelled, open, is_given: false, answer: PhantomData }
    }
}
