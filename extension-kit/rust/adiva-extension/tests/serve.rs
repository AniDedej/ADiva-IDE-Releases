//! An extension over the bytes that ADiva sends and reads.

use std::collections::BTreeMap;
use std::io::{self, PipeWriter, Read as _, Write as _};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use adiva_extension::messages::{Cancel, Id, Incoming, Shutdown, answer, notice, refusal, request};
use adiva_extension::wire::{Packet, Packets, packet};
use adiva_extension::*;
use serde_json::{Map, Value, json};

const PATIENCE: Duration = Duration::from_secs(20);

/// Notes what it is told. `later` answers when its test says so, `never`
/// drops the reply.
struct Noting {
    host: Option<Host>,
    noted: Sender<String>,
    replies: Sender<Reply<Outcome>>,
}

impl Extension for Noting {
    fn version(&self) -> Option<String> {
        Some("2.0.0".into())
    }

    fn start(&mut self, host: Host, hello: Hello) -> Result<(), String> {
        if hello.language == "xx" {
            return Err("No texts in xx.".into());
        }
        self.host = Some(host);
        let _ = self.noted.send(format!("start {}", hello.language));
        Ok(())
    }

    fn event(&mut self, event: Event) {
        if let Event::Command(command) = &event
            && command.id == "panic"
        {
            panic!("told to");
        }
        let _ = self.noted.send(event.method().to_owned());
    }

    fn request(&mut self, request: Request) {
        let Request::View(event, reply) = request else { return };
        match &*event.id {
            "later" => _ = self.replies.send(reply),
            "never" => drop(reply),
            "refused" => reply.refuse("Not now."),
            _ => reply.done(),
        }
    }

    fn stop(&mut self) {
        let _ = self.noted.send("stop".into());
    }
}

struct Program {
    to: Option<PipeWriter>,
    said: Packets<io::PipeReader>,
    noted: Receiver<String>,
    replies: Receiver<Reply<Outcome>>,
    thread: JoinHandle<Result<(), String>>,
}

impl Program {
    fn start() -> Self {
        let (input, to) = io::pipe().unwrap();
        let (from, output) = io::pipe().unwrap();
        let (note, noted) = mpsc::channel();
        let (keep, replies) = mpsc::channel();
        let extension = Noting { host: None, noted: note, replies: keep };
        let thread = thread::spawn(move || serve_on(input, output, extension));
        Self { to: Some(to), said: Packets::new(from), noted, replies, thread }
    }

    fn send(&self, body: &[u8]) {
        self.to.as_ref().unwrap().write_all(&packet(body)).unwrap();
    }

    fn hello(&self, id: u64, language: &str) {
        let hello = Hello { language: language.into(), ..Hello::new("data") };
        self.send(&request(&Id::Number(id), &hello));
    }

    fn press(&self, id: u64, button: &str) {
        let event = ViewEvent {
            view: "v".into(),
            rev: 1,
            id: button.into(),
            row: None,
            action: Action::Press,
            value: None,
            fields: Map::new(),
        };
        self.send(&request(&Id::Number(id), &event));
    }

    fn said(&mut self) -> Incoming {
        match self.said.read().unwrap() {
            Some(Packet::Message(body)) => Incoming::read(&body).unwrap(),
            other => panic!("{other:?}"),
        }
    }
}

fn answered(id: u64, result: &str) -> Incoming {
    Incoming::Answer { id: Id::Number(id), result: Ok(result.into()) }
}

fn refused(id: u64, why: &str) -> Incoming {
    Incoming::Answer { id: Id::Number(id), result: Err(why.into()) }
}

#[test]
fn messages_come_in_order_and_the_end_of_stdin_ends_the_program() {
    let mut program = Program::start();
    program.press(1, "early");
    assert_eq!(program.said(), refused(1, "The program has not started yet."));
    program.hello(2, "fr");
    assert_eq!(program.said(), answered(2, r#"{"protocol":1,"version":"2.0.0"}"#));
    program.send(&Event::from(Project::default()).body());
    program.send(&notice("weather/changed", &json!({"rain": true})));
    program.send(&notice("command/run", &json!({"name": "no id"})));
    program.send(&Event::from(Command { id: "go".into(), ..Command::default() }).body());
    program.press(3, "now");
    assert_eq!(program.said(), answered(3, "{}"));
    program.press(4, "refused");
    assert_eq!(program.said(), refused(4, "Not now."));
    program.hello(5, "fr");
    assert_eq!(program.said(), refused(5, "The program runs already."));
    program.to = None;
    assert!(program.said.read().unwrap().is_none(), "its stdout ends");
    assert_eq!(program.thread.join().unwrap(), Ok(()));
    let noted: Vec<_> = program.noted.iter().collect();
    assert_eq!(noted, ["start fr", "project/changed", "command/run", "stop"]);
}

#[test]
fn a_request_that_cannot_be_read_is_answered_with_an_error() {
    let mut program = Program::start();
    program.hello(1, "en");
    program.said();
    program.send(br#"{"jsonrpc": "2.0", "id": "a", "method": "make/coffee"}"#);
    let why = Err("This program does not know `make/coffee`.".into());
    assert_eq!(program.said(), Incoming::Answer { id: Id::Text("a".into()), result: why });
    program.send(br#"{"jsonrpc": "2.0", "id": 2, "method": "view/event", "params": {}}"#);
    match program.said() {
        Incoming::Answer { id: Id::Number(2), result: Err(why) } => {
            assert!(why.contains("missing field"), "{why}");
        }
        other => panic!("{other:?}"),
    }
    program.send(b"no JSON");
    program.send(&answer(&Id::Number(9), &1));
    program.send(&refusal(&Id::Number(9), 1, "no"));
    program.press(3, "now");
    assert_eq!(program.said(), answered(3, "{}"));
}

#[test]
fn an_answer_may_come_later_and_a_cancelled_request_says_so() {
    let mut program = Program::start();
    program.hello(1, "en");
    program.said();
    program.press(2, "later");
    let first = program.replies.recv_timeout(PATIENCE).unwrap();
    program.press(3, "later");
    let second = program.replies.recv_timeout(PATIENCE).unwrap();
    program.send(&notice(Cancel::METHOD, &Cancel { id: Id::Number(3) }));
    program.press(4, "never");
    assert_eq!(program.said(), refused(4, "The extension gave no answer."));
    assert!(second.is_cancelled() && !first.is_cancelled());
    thread::spawn(move || first.done());
    assert_eq!(program.said(), answered(2, "{}"));
}

#[test]
fn an_extension_that_cannot_start_says_why_and_ends() {
    let mut program = Program::start();
    program.hello(1, "xx");
    assert_eq!(program.said(), refused(1, "No texts in xx."));
    assert_eq!(program.thread.join().unwrap(), Err("No texts in xx.".into()));

    let mut old = Program::start();
    old.send(&request(&Id::Number(1), &Hello { protocol: 0, ..Hello::new("data") }));
    assert_eq!(old.said(), refused(1, "This program needs an ADiva that speaks protocol 1."));
}

#[test]
fn shutdown_ends_the_program_after_what_came_before() {
    let mut program = Program::start();
    program.hello(1, "en");
    program.said();
    program.send(&Event::from(Settings::default()).body());
    program.send(&notice(Shutdown::METHOD, &Shutdown { seconds: 3 }));
    assert_eq!(program.thread.join().unwrap(), Ok(()));
    let noted: Vec<_> = program.noted.iter().collect();
    assert_eq!(noted, ["start en", "settings/changed", "stop"]);
}

#[test]
fn a_host_that_is_kept_does_nothing_once_the_program_has_ended() {
    struct Kept(Sender<Host>);
    impl Extension for Kept {
        fn start(&mut self, host: Host, _: Hello) -> Result<(), String> {
            assert_eq!((host.show("v", Node::text("1")), host.show("v", Node::text("2"))), (1, 2));
            self.0.send(host).map_err(|error| error.to_string())
        }
        fn event(&mut self, _: Event) {}
        fn request(&mut self, _: Request) {}
    }
    let (to, host) = mpsc::channel();
    let adiva = TestHost::start(Kept(to), Hello::new("data"));
    adiva.wait_for_view("v", |tree| *tree == Node::text("2"));
    let host = host.recv_timeout(PATIENCE).unwrap();
    adiva.stop().unwrap();
    host.send(ShowView { view: "v".into() });
}

#[test]
fn a_test_waits_for_messages_in_order_and_sees_panics() {
    let (note, noted) = mpsc::channel();
    let extension = Noting { host: None, noted: note, replies: mpsc::channel().0 };
    let adiva = TestHost::start(extension, Hello::new("data"));
    adiva.tell(Language { language: "fr".into() });
    adiva.tell(Command { id: "panic".into(), ..Command::default() });
    let ended = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| adiva.stop()));
    assert_eq!(*ended.unwrap_err().downcast::<&str>().unwrap(), "told to");
    assert_eq!(noted.iter().collect::<Vec<_>>(), ["start en", "language/changed"]);
}

/// Says one thing at its start.
struct Says(Option<Tell>);

impl Extension for Says {
    fn start(&mut self, host: Host, _: Hello) -> Result<(), String> {
        let tell = self.0.take().ok_or("nothing to say")?;
        host.send(tell);
        host.send(Output { text: "after".into() });
        Ok(())
    }
    fn event(&mut self, _: Event) {}
    fn request(&mut self, _: Request) {}
}

#[test]
fn a_test_gets_the_messages_one_after_the_other() {
    let says = Says(Some(ClearLog { id: "log".into() }.into()));
    let mut adiva = TestHost::start(says, Hello::new("data"));
    let first = adiva.wait_for(|_| true);
    assert_eq!(first, ClearLog { id: "log".into() }.into());
    assert_eq!(adiva.wait_for(|_| true), Output { text: "after".into() }.into());
    adiva.stop().unwrap();
    assert_eq!(TestHost::refused(Says(None), Hello::new("data")), "nothing to say");
}

#[test]
#[should_panic(
    expected = "ADiva refuses what the extension said: `view/set`: button `b` has no label"
)]
fn a_test_fails_on_what_adiva_refuses() {
    let tree = Node::Button(Button { id: "b".into(), ..Button::default() });
    let set = SetView { view: "v".into(), rev: 1, title: None, tree };
    let mut adiva = TestHost::start(Says(Some(set.into())), Hello::new("data"));
    adiva.wait_for(|_| true);
}

/// Does all that an extension with devices does, each on a thread of its own.
#[derive(Default)]
struct Devices {
    host: Option<Host>,
    /// What it noted, for its tool to say.
    noted: Vec<String>,
}

impl Devices {
    fn show(&self, name: &str) {
        let field = |id: &str, kind, value: Value| {
            Node::Field(Field { id: id.into(), label: id.into(), kind, value, ..Field::default() })
        };
        let row = ListRow {
            id: "one".into(),
            title: "One".into(),
            buttons: vec![Button {
                id: "start".into(),
                label: "Start".into(),
                ..Button::default()
            }],
            menu: vec![MenuItem { id: "wipe".into(), label: "Wipe".into(), ..MenuItem::default() }],
            ..ListRow::default()
        };
        let rows = List {
            id: "devices".into(),
            rows: vec![row],
            selected: Some("one".into()),
            empty: None,
        };
        let back =
            Button { id: "back".into(), label: "Back".into(), held: true, ..Button::default() };
        let screen = Screen {
            id: "screen".into(),
            label: "One".into(),
            size: Some((2, 1)),
            buttons: vec![back],
            used_by: Some(Caller::Orchestrator),
            ..Screen::default()
        };
        let tree = Node::Column(vec![
            field("name", FieldKind::Text, name.into()),
            field("cores", FieldKind::Number { min: Some(1.), max: None }, 4.into()),
            Node::Button(Button { id: "make".into(), label: "Make".into(), ..Button::default() }),
            Node::List(rows),
            Node::Screen(screen),
        ]);
        self.host.as_ref().unwrap().show_titled("main", Some(name.into()), tree);
    }
}

impl Extension for Devices {
    fn start(&mut self, host: Host, _: Hello) -> Result<(), String> {
        self.host = Some(host);
        self.show("Pixel");
        Ok(())
    }

    fn event(&mut self, event: Event) {
        let host = self.host.clone().unwrap();
        match event {
            Event::ScreenInput(done) => self.noted.push(format!("{:?}", done.input)),
            Event::CallerEnded(ended) => self.noted.push(format!("{:?} ended", ended.caller)),
            Event::Command(command) if command.id == "screen" => {
                thread::spawn(move || {
                    let mut screen = host.open_screen("main", "screen");
                    let mut value = 0;
                    while screen.wait() {
                        value += 1;
                        let picture = Picture::new(2, 1, 0, Format::Rgb8, vec![value; 6]);
                        screen.show(&picture.unwrap());
                    }
                    host.send(Output { text: "screen closed".into() });
                });
            }
            Event::Command(command) if command.id == "install" => {
                thread::spawn(move || {
                    let mut install = host.start(InstallToolchain { id: "sdk".into() });
                    assert_eq!(install.wait_for(Duration::ZERO), None);
                    drop(install);
                    let lock = host.ask(LockToolchain { id: "sdk".into() });
                    host.send(Output { text: format!("{lock:?}") });
                });
            }
            _ => {}
        }
    }

    fn request(&mut self, request: Request) {
        let host = self.host.clone().unwrap();
        match request {
            Request::View(event, reply) => {
                // In the order of their names, whatever the map's is.
                let fields: BTreeMap<_, _> = event.fields.iter().collect();
                self.noted.push(format!(
                    "{:?} {} {:?} {:?} {}",
                    event.action,
                    event.id,
                    event.row,
                    event.value,
                    serde_json::to_string(&fields).unwrap(),
                ));
                if event.fields.get("name").is_some_and(|name| name == "") {
                    let errors = [("name".into(), "A name is needed.".into())].into();
                    return reply.give(Outcome { errors });
                }
                if event.id != "make" {
                    return reply.done();
                }
                thread::spawn(move || {
                    let question = Confirm {
                        title: "Make it?".into(),
                        yes: "Make".into(),
                        ..Confirm::default()
                    };
                    match host.ask(question) {
                        Ok(Confirmed { yes: true }) => reply.done(),
                        Ok(Confirmed { yes: false }) => reply.refuse("It was not made."),
                        Err(why) => reply.refuse(&why.to_string()),
                    }
                });
            }
            Request::PlanTool(plan, reply) => {
                let on = Resource { key: plan.tool, name: "One".into() };
                reply.give(Plan { on: Some(on), title: plan.who, ..Plan::default() });
            }
            Request::CallTool(_, reply) => {
                let text = self.noted.join("\n");
                reply.give(ToolAnswer { text, ..ToolAnswer::default() });
            }
            Request::DebugTool(_, reply) => {
                let mut stream = host.open_stream();
                reply.give(Debugged { text: "It waits.".into(), stream: stream.number() });
                thread::spawn(move || stream.write_all(b"JDWP-Handshake"));
            }
            Request::Guard(connection, mut stream, reply) => {
                if connection.guard != "adb" {
                    return reply.refuse("There is no such guard.");
                }
                reply.done();
                thread::spawn(move || {
                    let mut asked = [0; 4];
                    stream.read_exact(&mut asked).unwrap();
                    stream.write_all(format!("{:?} {asked:?}", connection.ports).as_bytes())
                });
            }
            other => other.refuse("Not this."),
        }
    }
}

fn devices() -> TestHost {
    TestHost::start(Devices::default(), Hello::new("data"))
}

fn call(input: Value) -> CallTool {
    CallTool {
        caller: Caller::Orchestrator,
        who: String::new(),
        tool: "device".into(),
        folder: "/a".into(),
        plan: Plan { title: "Look".into(), ..Plan::default() },
        input,
        wait_ms: 1_000,
    }
}

#[test]
fn a_test_fills_in_a_form_and_answers_what_the_extension_asks() {
    let mut adiva = devices();
    let wrong = adiva.fill("main", "name", "").unwrap();
    assert_eq!(wrong.errors["name"], "A name is needed.");
    assert_eq!(adiva.fill("main", "name", "Tablet"), Ok(Outcome::default()));
    for (yes, expected) in [(true, Ok(Outcome::default())), (false, Err("It was not made.".into()))]
    {
        let (_, make) = (adiva.fill("main", "cores", 2), "make");
        let event = ViewEvent {
            view: "main".into(),
            rev: 1,
            id: make.into(),
            row: None,
            action: Action::Press,
            value: None,
            fields: Map::from_iter([("name".to_owned(), "Tablet".into())]),
        };
        let pressed = adiva.begin(&event);
        let asked = adiva.wait_for_question::<Confirm>();
        assert_eq!(asked.question.title, "Make it?");
        asked.answer(Confirmed { yes });
        assert_eq!(adiva.finish(pressed), expected);
    }
    adiva.press_in("main", "devices", "one", "start").unwrap();
    adiva.choose_in("main", "devices", "one", "wipe").unwrap();
    adiva.select("main", "devices", "one").unwrap();
    adiva.hold("main", "back").unwrap();
    adiva.release("main", "back").unwrap();
    adiva.take_back("main", "screen").unwrap();
    adiva.input("main", "screen", Input::Touch { x: 1, y: 0, down: true });
    adiva.tell(CallerEnded { caller: Caller::Run("7".into()) });
    let noted = adiva.ask(&call(Value::Null)).unwrap().text;
    let fields = r#"{"cores":2,"name":"Tablet"}"#;
    let expected = [
        format!(r#"Press devices Some("one") Some(String("start")) {fields}"#),
        format!(r#"Choose devices Some("one") Some(String("wipe")) {fields}"#),
        format!(r#"Select devices Some("one") None {fields}"#),
        format!("Hold back None None {fields}"),
        format!("Release back None None {fields}"),
        format!("TakeBack screen None None {fields}"),
        "Touch { x: 1, y: 0, down: true }".into(),
        r#"Run("7") ended"#.into(),
    ];
    assert!(noted.ends_with(&expected.join("\n")), "{noted}");
    adiva.stop().unwrap();
}

#[test]
fn a_question_that_is_given_up_is_cancelled_and_a_dropped_one_refused() {
    let mut adiva = devices();
    adiva.tell(Command { id: "install".into(), ..Command::default() });
    // It asks this after it gave the other up: the test sees both all the same.
    let lock = adiva.wait_for_question::<LockToolchain>();
    adiva.wait_for_question::<InstallToolchain>().wait_for_cancel();
    drop(lock);
    let said = adiva.wait_for(|tell| matches!(tell, Tell::Output(_)));
    let text = r#"Err(Refused("The test gave no answer."))"#.into();
    assert_eq!(said, Output { text }.into());
    adiva.stop().unwrap();
}

#[test]
fn a_question_ends_with_adiva() {
    struct Asks(Sender<Result<Model, Failure>>);
    impl Extension for Asks {
        fn start(&mut self, host: Host, _: Hello) -> Result<(), String> {
            let to = self.0.clone();
            thread::spawn(move || to.send(host.ask(AskModel {})));
            Ok(())
        }
        fn event(&mut self, _: Event) {}
        fn request(&mut self, _: Request) {}
    }
    let (to, answered) = mpsc::channel();
    let adiva = TestHost::start(Asks(to), Hello::new("data"));
    let asked = adiva.wait_for_question::<AskModel>();
    adiva.stop().unwrap();
    assert_eq!(answered.recv_timeout(PATIENCE), Ok(Err(Failure::Gone)));
    drop(asked);
}

#[test]
fn a_test_plans_and_debugs_as_an_agent_and_connects_to_a_guard() {
    let mut adiva = devices();
    let plan = PlanTool {
        caller: Caller::Run("7".into()),
        who: "the task \"Fix login\"".into(),
        tool: "device".into(),
        input: json!({"action": "log"}),
        folder: "/a".into(),
    };
    let planned = adiva.ask(&plan).unwrap();
    assert_eq!((planned.ask, planned.looks), (Need::Always, false), "it said nothing about it");
    assert_eq!(planned.title, plan.who);
    let CallTool { caller, who, tool, folder, plan, .. } = call(Value::Null);
    let debug = DebugTool { caller, who, tool, folder, plan, config: json!({}) };
    let waits = adiva.ask(&debug).unwrap();
    let mut said = String::new();
    adiva.stream(waits.stream).read_to_string(&mut said).unwrap();
    assert_eq!(said, "JDWP-Handshake");

    let caller = || Caller::Orchestrator;
    let refused = adiva.connect(caller(), "usb", &[]).unwrap_err();
    assert_eq!(refused, "There is no such guard.");
    let mut connection = adiva.connect(caller(), "adb", &[4000]).unwrap();
    connection.write_all(b"0005").unwrap();
    said.clear();
    connection.read_to_string(&mut said).unwrap();
    assert_eq!(said, "[4000] [48, 48, 48, 53]");
    assert_eq!(adiva.ask(&PrepareRun::default()), Err("Not this.".into()));
    adiva.stop().unwrap();
}

/// Runs the app of a configuration on the target `one`.
struct Runs(Option<Host>);

impl Extension for Runs {
    fn start(&mut self, host: Host, _: Hello) -> Result<(), String> {
        self.0 = Some(host);
        Ok(())
    }

    fn event(&mut self, event: Event) {
        let host = self.0.clone().unwrap();
        match event {
            Event::StartRun(start) if start.mode == RunMode::Debug => {
                let mut stream = host.open_stream();
                let run = start.run;
                let ask = ConnectDebugger {
                    run,
                    stream: stream.number(),
                    starts_waiting: true,
                    ..ConnectDebugger::default()
                };
                thread::spawn(move || {
                    stream.write_all(b"JDWP-Handshake").unwrap();
                    drop(stream);
                    let ended = match host.ask(ask) {
                        Ok(debugged) => {
                            let text = format!("Session {}", debugged.session);
                            return host.send(RunState { run, text });
                        }
                        Err(why) => RunEnded { run, text: Some(why.to_string()), offers: vec![] },
                    };
                    host.send(ended);
                });
            }
            Event::StartRun(start) => {
                let text = format!("Runs on {}", start.target.unwrap());
                host.send(RunState { run: start.run, text });
            }
            Event::StopRun(StopRun { run, .. }) | Event::DebugEnded(DebugEnded { run, .. }) => {
                host.send(RunEnded { run, ..RunEnded::default() });
            }
            _ => {}
        }
    }

    fn request(&mut self, request: Request) {
        let Request::PrepareRun(prepare, reply) = request else {
            return request.refuse("Not this.");
        };
        let PrepareRun { config, target, .. } = prepare;
        reply.give(match target {
            Some(_) => PreparedRun::Ready(ReadyRun { config, target }),
            None => PreparedRun::Refused(RefusedRun {
                text: "There is no board.".into(),
                offers: vec![Button {
                    id: "open".into(),
                    label: "Open the configuration".into(),
                    does: Some(HostAction::OpenConfiguration("Shop".into())),
                    ..Button::default()
                }],
            }),
        });
    }
}

#[test]
fn a_test_runs_and_debugs_an_app_as_the_developer() {
    let mut adiva = TestHost::start(Runs(None), Hello::new("data"));
    let mut prepare = PrepareRun { run: 1, folder: "/a".into(), ..PrepareRun::default() };
    let PreparedRun::Refused(refused) = adiva.ask(&prepare).unwrap() else { panic!("no target") };
    assert_eq!((&*refused.text, refused.offers.len()), ("There is no board.", 1));

    prepare.target = Some("one".into());
    let PreparedRun::Ready(ready) = adiva.ask(&prepare).unwrap() else { panic!("it is there") };
    let start = |run, mode| StartRun {
        run,
        config: ready.config.clone(),
        folder: "/a".into(),
        target: ready.target.clone(),
        mode,
    };
    let state = |run, text: &str| Tell::from(RunState { run, text: text.into() });
    let ended = |run| Tell::from(RunEnded { run, ..RunEnded::default() });
    adiva.tell(start(1, RunMode::Run));
    adiva.wait_for(|tell| *tell == state(1, "Runs on one"));
    adiva.tell(StopRun { run: 1, end: true });
    adiva.wait_for(|tell| *tell == ended(1));

    adiva.tell(start(2, RunMode::Debug));
    let asked = adiva.wait_for_question::<ConnectDebugger>();
    assert_eq!((asked.question.run, asked.question.starts_waiting), (2, true));
    let mut said = String::new();
    adiva.stream(asked.question.stream).read_to_string(&mut said).unwrap();
    assert_eq!(said, "JDWP-Handshake");
    asked.answer(DebugSession { session: 5 });
    adiva.wait_for(|tell| *tell == state(2, "Session 5"));
    adiva.tell(DebugEnded { run: 2, session: 5 });
    adiva.wait_for(|tell| *tell == ended(2));

    adiva.tell(start(3, RunMode::Debug));
    adiva.wait_for_question::<ConnectDebugger>().refuse("Another debugger has it.");
    let over = adiva.wait_for(|tell| matches!(tell, Tell::RunEnded(_)));
    let text = Some("Another debugger has it.".into());
    assert_eq!(over, RunEnded { run: 3, text, offers: vec![] }.into());
    adiva.stop().unwrap();
}

#[test]
fn a_picture_comes_each_time_one_is_asked_for() {
    let mut adiva = devices();
    adiva.tell(Command { id: "screen".into(), ..Command::default() });
    let mut pictures = adiva.pictures("main", "screen");
    for value in 1..4 {
        assert_eq!(pictures.next_within(PATIENCE).unwrap().bytes(), [value; 6]);
    }
    drop(pictures);
    adiva.wait_for(|tell| matches!(tell, Tell::Output(said) if said.text == "screen closed"));
    adiva.stop().unwrap();
}

/// A message is not held up by a stream whose bytes nobody reads yet.
#[test]
fn a_message_goes_before_the_pieces_that_wait() {
    struct Streams;
    impl Extension for Streams {
        fn start(&mut self, host: Host, _: Hello) -> Result<(), String> {
            let mut stream = host.open_stream();
            thread::spawn(move || stream.write_all(&vec![0; 256 * 1024 + 1]));
            thread::spawn(move || {
                for number in 0..100 {
                    host.send(Output { text: number.to_string() });
                }
            });
            Ok(())
        }
        fn event(&mut self, _: Event) {}
        fn request(&mut self, _: Request) {}
    }
    let mut adiva = TestHost::start(Streams, Hello::new("data"));
    adiva.wait_for(|tell| *tell == Output { text: "99".into() }.into());
    let mut stream = adiva.stream(1);
    let mut read = Vec::new();
    stream.read_to_end(&mut read).unwrap();
    assert_eq!(read.len(), 256 * 1024 + 1);
    adiva.stop().unwrap();
}
