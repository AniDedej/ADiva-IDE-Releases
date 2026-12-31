//! A scripted ADiva.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, PipeWriter, Read, Write as _};
use std::marker::PhantomData;
use std::panic::resume_unwind;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use serde_json::{Map, Value};

use crate::messages::{
    Action, Admit as _, Ask, Call, Caller, Cancel, Done, Event, FAILED, GuardConnection, Hello, Id,
    Incoming, Input, OpenScreen, OpenStream, Outcome, Question, ScreenInput, SetView, Shutdown,
    Tell, UNKNOWN_METHOD, ViewEvent, answer, notice, refusal, request,
};
use crate::serve::{Extension, serve_on};
use crate::streams::{Carrier, Pictures, Side, Stream, Streams};
use crate::view::{Button, MenuItem, Node};
use crate::wire::{self, Packet, Packets};

/// How long something is waited for before the test fails.
const PATIENCE: Duration = Duration::from_secs(20);

/// ADiva's side of a program, for the tests of an extension: it starts the
/// extension on a thread, over the same bytes as ADiva does, and refuses what
/// ADiva refuses. Its functions panic with what is wrong.
///
/// ```
/// # use adiva_extension::*;
/// struct Counter { host: Option<Host>, count: u32 }
///
/// impl Counter {
///     fn show(&self) {
///         let more = Button { id: "more".into(), label: "More".into(), ..Button::default() };
///         let tree = Node::Row(vec![Node::text(self.count.to_string()), Node::Button(more)]);
///         self.host.as_ref().unwrap().show("counter", tree);
///     }
/// }
///
/// impl Extension for Counter {
///     fn start(&mut self, host: Host, _: Hello) -> Result<(), String> {
///         self.host = Some(host);
///         self.show();
///         Ok(())
///     }
///     fn event(&mut self, _: Event) {}
///     fn request(&mut self, request: Request) {
///         let Request::View(_, reply) = request else { return };
///         self.count += 1;
///         self.show();
///         reply.done();
///     }
/// }
///
/// let mut adiva = TestHost::start(Counter { host: None, count: 0 }, Hello::new("data"));
/// adiva.press("counter", "more").unwrap();
/// adiva.wait_for_view("counter", |tree| *tree.parts().nth(1).unwrap() == Node::text("1"));
/// adiva.stop().unwrap();
/// ```
#[derive(Debug)]
pub struct TestHost {
    to: Arc<ToProgram>,
    heard: Arc<(Mutex<Heard>, Condvar)>,
    streams: Streams,
    program: Option<JoinHandle<Result<(), String>>>,
    requests: u64,
    /// How many of the messages [`TestHost::wait_for`] has given.
    given: usize,
    /// What the test has filled in, by the view and the field.
    filled: BTreeMap<(String, String), Value>,
}

/// The program's stdin. It is gone when the program was told to end.
#[derive(Debug)]
struct ToProgram(Mutex<Option<PipeWriter>>);

impl ToProgram {
    fn write(&self, packet: &[u8]) {
        if let Some(to) = lock(&self.0).as_mut() {
            // A program that has ended is noticed by what waits for it.
            let _ = to.write_all(packet);
        }
    }
}

impl Carrier for ToProgram {
    fn message(&self, body: Vec<u8>) {
        self.write(&wire::packet(&body));
    }

    fn piece(&self, stream: u64, bytes: &[u8]) {
        self.write(&wire::piece(stream, bytes));
    }

    fn after_pieces(&self, body: Vec<u8>) {
        self.message(body);
    }
}

#[derive(Debug, Default)]
struct Heard {
    tells: Vec<Tell>,
    views: BTreeMap<String, (u64, Node)>,
    answers: BTreeMap<Id, Result<String, String>>,
    /// What the program asks and was not answered yet, without its content
    /// once the test has that.
    questions: Vec<(Id, Option<Ask>)>,
    /// The questions that the program gave up. One that the test had not seen
    /// yet is still among the others.
    given_up: BTreeSet<Id>,
    /// The streams it has opened, until the test takes them. They are here from
    /// the first byte, as one that was closed again is there no more.
    streams: Vec<Stream>,
    pictures: Vec<(OpenScreen, Pictures)>,
    /// What ADiva would refuse.
    wrong: Option<String>,
    has_ended: bool,
}

/// A request to the extension that was sent, see [`TestHost::begin`].
#[derive(Debug)]
pub struct Waiting<C> {
    id: Id,
    of: PhantomData<fn() -> C>,
}

/// A question of the extension's, for the test to answer. When it is dropped,
/// the extension hears that ADiva refuses.
#[derive(Debug)]
pub struct Asked<Q> {
    pub question: Q,
    id: Id,
    to: Arc<ToProgram>,
    heard: Arc<(Mutex<Heard>, Condvar)>,
    is_answered: bool,
}

impl<Q: Question> Asked<Q> {
    pub fn answer(mut self, given: Q::Answer) {
        self.send(&answer(&self.id, &given));
    }
}

impl<Q> Asked<Q> {
    pub fn refuse(mut self, why: &str) {
        self.send(&refusal(&self.id, FAILED, why));
    }

    /// Waits until the extension has given the question up.
    #[track_caller]
    pub fn wait_for_cancel(mut self) {
        let id = &self.id;
        wait(&self.heard, "the end of the question", |heard| {
            heard.given_up.contains(id).then_some(())
        });
        self.is_answered = true;
    }

    fn send(&mut self, body: &[u8]) {
        self.is_answered = true;
        let mut heard = lock(&self.heard.0);
        heard.questions.retain(|(id, _)| *id != self.id);
        // That one has its answer already.
        if !heard.given_up.contains(&self.id) {
            self.to.write(&wire::packet(body));
        }
    }
}

impl<Q> Drop for Asked<Q> {
    fn drop(&mut self) {
        if !self.is_answered {
            self.send(&refusal(&self.id, FAILED, "The test gave no answer."));
        }
    }
}

impl TestHost {
    /// Starts the extension and waits until it has started.
    #[track_caller]
    pub fn start(extension: impl Extension, hello: Hello) -> Self {
        let mut host = Self::run(extension);
        let started = host.ask(&hello);
        assert!(started.is_ok(), "the extension did not start: {started:?}");
        host
    }

    /// An extension that says at its start that it cannot work, and why.
    #[track_caller]
    pub fn refused(extension: impl Extension, hello: Hello) -> String {
        let mut host = Self::run(extension);
        let refused = host.ask(&hello).expect_err("the extension started");
        assert_eq!(host.stop(), Err(refused.clone()));
        refused
    }

    #[track_caller]
    fn run(extension: impl Extension) -> Self {
        let (input, to) = io::pipe().expect("a pipe");
        let (from, output) = io::pipe().expect("a pipe");
        let to = Arc::new(ToProgram(Mutex::new(Some(to))));
        let streams = Streams::new(Side::Adiva, to.clone());
        let heard = Arc::<(Mutex<Heard>, Condvar)>::default();
        let listener = Listener { to: to.clone(), streams: streams.clone(), heard: heard.clone() };
        thread::spawn(move || listener.listen(from));
        let program = Some(thread::spawn(move || serve_on(input, output, extension)));
        Self { to, heard, streams, program, requests: 0, given: 0, filled: BTreeMap::new() }
    }

    /// Tells the extension something.
    #[track_caller]
    pub fn tell(&self, event: impl Into<Event>) {
        self.send(&event.into().body());
    }

    /// Asks the extension something, and waits for the answer: for the plan of
    /// a tool, say.
    #[track_caller]
    pub fn ask<C: Call>(&mut self, call: &C) -> Result<C::Answer, String> {
        let waiting = self.begin(call);
        self.finish(waiting)
    }

    /// Asks, and goes on with the test.
    pub fn begin<C: Call>(&mut self, call: &C) -> Waiting<C> {
        self.requests += 1;
        let id = Id::Number(self.requests);
        self.send(&request(&id, call));
        Waiting { id, of: PhantomData }
    }

    /// Waits for the answer.
    #[track_caller]
    pub fn finish<C: Call>(&mut self, waiting: Waiting<C>) -> Result<C::Answer, String> {
        let answer = self.wait("an answer", |heard| heard.answers.remove(&waiting.id))?;
        let read = serde_json::from_str::<C::Answer>(&answer).map_err(|error| error.to_string());
        let admitted = read.and_then(|mut answer| {
            answer.admit()?;
            Ok(answer)
        });
        match admitted {
            Ok(answer) => Ok(answer),
            Err(why) => panic!("ADiva refuses the answer to `{}`: {why}: {answer}", C::METHOD),
        }
    }

    /// Says that nobody waits any more. The answer can still be waited for.
    pub fn cancel<C>(&self, waiting: &Waiting<C>) {
        self.send(&notice(Cancel::METHOD, &Cancel { id: waiting.id.clone() }));
    }

    /// Presses a button of the tree that the view shows now, and waits for
    /// the answer.
    #[track_caller]
    pub fn press(&mut self, view: &str, id: &str) -> Result<Outcome, String> {
        let button = self.button(view, id);
        assert!(!button.held, "the button `{id}` is held and let go");
        self.act(view, id, None, Action::Press, None)
    }

    /// Holds a button that can be held. The answer to
    /// [`release`](Self::release) is the one that counts.
    #[track_caller]
    pub fn hold(&mut self, view: &str, id: &str) -> Result<Outcome, String> {
        assert!(self.button(view, id).held, "the button `{id}` cannot be held");
        self.act(view, id, None, Action::Hold, None)
    }

    #[track_caller]
    pub fn release(&mut self, view: &str, id: &str) -> Result<Outcome, String> {
        self.act(view, id, None, Action::Release, None)
    }

    /// Presses a button in a row of a list.
    #[track_caller]
    pub fn press_in(
        &mut self,
        view: &str,
        list: &str,
        row: &str,
        button: &str,
    ) -> Result<Outcome, String> {
        let (buttons, _) = self.row(view, list, row);
        let Some(found) = buttons.iter().find(|one| one.id == button) else {
            panic!("the row `{row}` has no button `{button}`: {buttons:#?}");
        };
        can_be_pressed(found);
        self.act(view, list, Some(row), Action::Press, Some(button.into()))
    }

    /// Chooses an item of a menu of the tree that the view shows now, and
    /// waits for the answer.
    #[track_caller]
    pub fn choose(&mut self, view: &str, menu: &str, item: &str) -> Result<Outcome, String> {
        let (_, tree) = self.shown(view);
        let Some(found) = tree.menu(menu) else {
            panic!("`{view}` has no menu `{menu}`: {tree:#?}");
        };
        can_be_chosen(&found.items, item);
        self.act(view, menu, None, Action::Choose, Some(item.into()))
    }

    /// Chooses an item of the menu of a list's row.
    #[track_caller]
    pub fn choose_in(
        &mut self,
        view: &str,
        list: &str,
        row: &str,
        item: &str,
    ) -> Result<Outcome, String> {
        let (_, menu) = self.row(view, list, row);
        can_be_chosen(&menu, item);
        self.act(view, list, Some(row), Action::Choose, Some(item.into()))
    }

    /// Selects a row of a list.
    #[track_caller]
    pub fn select(&mut self, view: &str, list: &str, row: &str) -> Result<Outcome, String> {
        self.row(view, list, row);
        self.act(view, list, Some(row), Action::Select, None)
    }

    /// Fills in a field. What it holds goes with whatever is pressed later.
    #[track_caller]
    pub fn fill(
        &mut self,
        view: &str,
        field: &str,
        value: impl Into<Value>,
    ) -> Result<Outcome, String> {
        let (_, tree) = self.shown(view);
        let Some(found) = tree.field(field) else {
            panic!("`{view}` has no field `{field}`: {tree:#?}");
        };
        assert_eq!(found.disabled, None, "the field `{field}` is disabled");
        let value = value.into();
        self.filled.insert((view.to_owned(), field.to_owned()), value.clone());
        self.act(view, field, None, Action::Change, Some(value))
    }

    /// Takes the device of a screen back from the agent that uses it.
    #[track_caller]
    pub fn take_back(&mut self, view: &str, screen: &str) -> Result<Outcome, String> {
        let (_, tree) = self.shown(view);
        let user = tree.screen(screen).and_then(|screen| screen.used_by.as_ref());
        assert!(user.is_some(), "no agent uses `{screen}`: {tree:#?}");
        self.act(view, screen, None, Action::TakeBack, None)
    }

    /// Does something on a screen that is not covered.
    #[track_caller]
    pub fn input(&self, view: &str, screen: &str, input: Input) {
        let (_, tree) = self.shown(view);
        let Some(found) = tree.screen(screen) else {
            panic!("`{view}` has no screen `{screen}`: {tree:#?}");
        };
        if !matches!(input, Input::Size { .. }) {
            assert!(found.over.is_none() && found.size.is_some(), "it cannot be used: {found:#?}");
        }
        let (view, id) = (view.to_owned(), screen.to_owned());
        self.tell(ScreenInput { view, id, input });
    }

    /// The pictures of a screen, whose stream is waited for. No picture comes
    /// before the first is asked for.
    #[track_caller]
    pub fn pictures(&self, view: &str, screen: &str) -> Pictures {
        self.wait("the pictures", |heard| {
            let is_it = |(open, _): &(OpenScreen, _)| open.view == view && open.id == screen;
            let at = heard.pictures.iter().rposition(is_it)?;
            Some(heard.pictures.remove(at).1)
        })
    }

    /// Connects to a guard as a process of `caller` does.
    #[track_caller]
    pub fn connect(
        &mut self,
        caller: Caller,
        guard: &str,
        ports: &[u16],
    ) -> Result<Stream, String> {
        let stream = self.streams.open();
        let connection = GuardConnection {
            caller,
            guard: guard.to_owned(),
            stream: stream.number(),
            ports: ports.to_vec(),
        };
        self.ask(&connection).map(|Done {}| stream)
    }

    /// The stream that an answer or a question names: that of an app under a
    /// debugger.
    #[track_caller]
    pub fn stream(&self, number: u64) -> Stream {
        let mut heard = lock(&self.heard.0);
        let at = heard.streams.iter().position(|stream| stream.number() == number);
        let found = at.map(|at| heard.streams.remove(at));
        drop(heard);
        found.unwrap_or_else(|| panic!("there is no stream {number}"))
    }

    /// Waits until the extension asks this, and leaves the answer to the test.
    #[track_caller]
    pub fn wait_for_question<Q: Question + TryFrom<Ask>>(&self) -> Asked<Q> {
        let (id, question) = self.wait(Q::METHOD, |heard| {
            let questions = heard.questions.iter_mut();
            // It stays there without its content until it is answered.
            questions.filter(|(_, ask)| ask.is_some()).find_map(|(id, ask)| {
                let question = Q::try_from(ask.clone()?).ok()?;
                *ask = None;
                Some((id.clone(), question))
            })
        });
        let (to, heard) = (self.to.clone(), self.heard.clone());
        Asked { question, id, to, heard, is_answered: false }
    }

    #[track_caller]
    fn button(&self, view: &str, id: &str) -> Button {
        let (_, tree) = self.shown(view);
        let Some(button) = tree.button(id) else {
            panic!("`{view}` has no button `{id}`: {tree:#?}");
        };
        can_be_pressed(button);
        button.clone()
    }

    #[track_caller]
    fn row(&self, view: &str, list: &str, row: &str) -> (Vec<Button>, Vec<MenuItem>) {
        let (_, tree) = self.shown(view);
        let rows = tree.list(list).map(|list| &list.rows);
        let Some(found) = rows.and_then(|rows| rows.iter().find(|one| one.id == row)) else {
            panic!("`{view}` has no list `{list}` with a row `{row}`: {tree:#?}");
        };
        (found.buttons.clone(), found.menu.clone())
    }

    #[track_caller]
    fn act(
        &mut self,
        view: &str,
        id: &str,
        row: Option<&str>,
        action: Action,
        value: Option<Value>,
    ) -> Result<Outcome, String> {
        let (rev, tree) = self.shown(view);
        let filled = |id: &String| self.filled.get(&(view.to_owned(), id.clone()));
        let fields = tree
            .fields()
            .map(|field| (field.id.clone(), filled(&field.id).unwrap_or(&field.value).clone()));
        let fields: Map<String, Value> = fields.collect();
        let row = row.map(str::to_owned);
        let (view, id) = (view.to_owned(), id.to_owned());
        self.ask(&ViewEvent { view, rev, id, row, action, value, fields })
    }

    /// The next message for which `is_it` is true, after the one that this
    /// gave last. Those between them are passed over.
    #[track_caller]
    pub fn wait_for(&mut self, is_it: impl Fn(&Tell) -> bool) -> Tell {
        let mut at = self.given;
        let found = self.wait("the message", |heard| {
            while let Some(tell) = heard.tells.get(at) {
                at += 1;
                if is_it(tell) {
                    return Some(tell.clone());
                }
            }
            None
        });
        self.given = at;
        found
    }

    /// Waits until the view shows a tree for which `is_it` is true.
    #[track_caller]
    pub fn wait_for_view(&self, view: &str, is_it: impl Fn(&Node) -> bool) -> Node {
        self.wait("the tree", |heard| {
            heard.views.get(view).filter(|(_, tree)| is_it(tree)).map(|(_, tree)| tree.clone())
        })
    }

    /// The tree that the view shows now; waits for the first one.
    #[track_caller]
    fn shown(&self, view: &str) -> (u64, Node) {
        self.wait("a tree", |heard| heard.views.get(view).cloned())
    }

    /// Ends the extension as ADiva does, and gives what [`serve_on`]
    /// returned. A panic of the extension goes on here.
    #[track_caller]
    pub fn stop(mut self) -> Result<(), String> {
        self.send(&notice(Shutdown::METHOD, &Shutdown { seconds: 3 }));
        lock(&self.to.0).take();
        self.wait("the end", |heard| heard.has_ended.then_some(()));
        let program = self.program.take().expect("it was started");
        program.join().unwrap_or_else(|panic| resume_unwind(panic))
    }

    fn send(&self, body: &[u8]) {
        self.to.write(&wire::packet(body));
    }

    #[track_caller]
    fn wait<T>(&self, what: &str, find: impl FnMut(&mut Heard) -> Option<T>) -> T {
        wait(&self.heard, what, find)
    }
}

/// The program sees the end of ADiva, also when a stream of it is kept.
impl Drop for TestHost {
    fn drop(&mut self) {
        lock(&self.to.0).take();
    }
}

#[track_caller]
fn can_be_pressed(button: &Button) {
    let id = &button.id;
    assert_eq!(button.disabled, None, "the button `{id}` is disabled");
    assert_eq!(button.does, None, "ADiva does what the button `{id}` does");
}

#[track_caller]
fn can_be_chosen(items: &[MenuItem], item: &str) {
    let Some(chosen) = items.iter().find(|one| one.id == item) else {
        panic!("the menu has no item `{item}`: {items:#?}");
    };
    assert_eq!(chosen.disabled, None, "the item `{item}` is disabled");
}

#[track_caller]
fn wait<T>(
    (heard, changed): &(Mutex<Heard>, Condvar),
    what: &str,
    mut find: impl FnMut(&mut Heard) -> Option<T>,
) -> T {
    let until = Instant::now() + PATIENCE;
    let mut heard = lock(heard);
    loop {
        if let Some(wrong) = heard.wrong.take() {
            drop(heard);
            panic!("ADiva refuses what the extension said: {wrong}");
        }
        if let Some(found) = find(&mut heard) {
            return found;
        }
        let left = until.saturating_duration_since(Instant::now());
        if heard.has_ended || left.is_zero() {
            let why = if heard.has_ended { "the extension has ended" } else { "in vain" };
            let said = heard.tells.clone();
            drop(heard);
            panic!("waited for {what}, {why}. It said: {said:#?}");
        }
        heard = changed.wait_timeout(heard, left).unwrap_or_else(PoisonError::into_inner).0;
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Reads what the program says.
struct Listener {
    to: Arc<ToProgram>,
    streams: Streams,
    heard: Arc<(Mutex<Heard>, Condvar)>,
}

impl Listener {
    fn listen(&self, from: impl Read) {
        let mut packets = Packets::new(from);
        loop {
            let said = match packets.read() {
                Ok(Some(Packet::Message(body))) => self.message(&body),
                Ok(Some(Packet::Piece { stream, bytes })) => self.streams.piece(stream, &bytes),
                Ok(Some(Packet::Line(line))) => Err(format!("a line on stdout: {line}")),
                Ok(Some(Packet::TooLarge(bytes))) => Err(format!("a message of {bytes} bytes")),
                Ok(None) | Err(_) => break,
            };
            if let Err(wrong) = said {
                lock(&self.heard.0).wrong.get_or_insert(wrong);
            }
            self.heard.1.notify_all();
        }
        self.streams.end();
        lock(&self.heard.0).has_ended = true;
        self.heard.1.notify_all();
    }

    fn message(&self, body: &[u8]) -> Result<(), String> {
        match Incoming::read(body)? {
            Incoming::Answer { id, result } => {
                lock(&self.heard.0).answers.insert(id, result);
            }
            Incoming::Request { id, method, params } => match Ask::admit(&method, &params) {
                Some(Ok(ask)) => lock(&self.heard.0).questions.push((id, Some(ask))),
                Some(Err(why)) => return Err(format!("`{method}`: {why}")),
                None => {
                    let why = format!("ADiva does not know the request `{method}`.");
                    self.to.message(refusal(&id, UNKNOWN_METHOD, &why));
                    return Err(format!("it asks `{method}`"));
                }
            },
            Incoming::Notice { method, params } if method == Cancel::METHOD => {
                let Cancel { id } =
                    serde_json::from_str(&params).map_err(|error| error.to_string())?;
                let mut heard = lock(&self.heard.0);
                // Else its answer crossed this.
                if heard.questions.iter().any(|(of, _)| *of == id) {
                    heard.questions.retain(|(of, ask)| *of != id || ask.is_some());
                    self.to.message(refusal(&id, FAILED, "It was given up."));
                    heard.given_up.insert(id);
                }
            }
            Incoming::Notice { method, params } => {
                if let Some(taken) = self.streams.message(&method, &params) {
                    let opened = (method == OpenStream::METHOD).then_some(&params);
                    let opened = opened.and_then(|params| serde_json::from_str(params).ok());
                    let stream = opened.and_then(|open: OpenStream| self.streams.take(open.stream));
                    lock(&self.heard.0).streams.extend(stream);
                    return taken;
                }
                let tell = Tell::admit(&method, &params)
                    .ok_or_else(|| format!("`{method}` is no message"))?
                    .map_err(|why| format!("`{method}`: {why}"))?;
                let mut heard = lock(&self.heard.0);
                if let Tell::OpenScreen(open) = &tell {
                    let pictures = self.streams.take_pictures(open.stream);
                    let pictures = pictures.ok_or("it opens a screen without its pictures")?;
                    heard.pictures.push((open.clone(), pictures));
                }
                if let Tell::SetView(SetView { view, rev, tree, .. }) = &tell {
                    heard.views.insert(view.clone(), (*rev, tree.clone()));
                }
                heard.tells.push(tell);
            }
        }
        Ok(())
    }
}
