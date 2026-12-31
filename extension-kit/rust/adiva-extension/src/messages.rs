//! What ADiva and a program say to each other: JSON-RPC 2.0, one message in
//! each [packet](crate::wire).
//!
//! | From | Messages |
//! |---|---|
//! | ADiva, answered | [`Hello`] first, then every other [`Call`] that is no [`Question`] |
//! | ADiva | those of [`Event`], and [`Shutdown`] last |
//! | the program, answered | those of [`Ask`] |
//! | the program | those of [`Tell`], and [`Frame`] before the bytes of a picture |
//! | both | [`Cancel`], [`OpenStream`], [`StreamCredit`], [`CloseStream`] |
//!
//! Fields and messages without an answer that are not known are ignored, on
//! both sides. A request that is not known is answered with an error.

mod runs;
mod screens;
mod targets;
mod toolchains;
mod tools;

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize, Serializer};
use serde_json::value::RawValue;
use serde_json::{Map, Value};

use crate::view::{self, Button, Node};
use crate::{limits, text};

pub use runs::{
    ConnectDebugger, DebugEnded, DebugSession, DebuggerWords, LeftRun, PrepareRun, PreparedRun,
    ReadyRun, RefusedRun, RunEnded, RunMode, RunState, StartRun, StopRun,
};
pub use screens::{
    CloseStream, Format, Frame, Input, OpenScreen, OpenStream, ScreenInput, StreamCredit, StreamEnd,
};
pub use targets::{ChooseTarget, SetTargets, TakeBackTarget, Target, WatchTargets};
pub use toolchains::{
    AskLicence, AskModel, DetectedFrom, DetectedToolchain, FindToolchain, FoundToolchain,
    InstallToolchain, InstalledToolchain, LicenceAnswer, LockToolchain, Model, Module,
    ModuleTarget, OfferedToolchain, SaveFile, SavedFile, ToolchainChanged, ToolchainProgress,
    UnlockToolchain, UseToolchain,
};
pub use tools::{
    AskAboutCaller, CallTool, Caller, CallerEnded, DebugTool, Debugged, GuardConnection, Image,
    Need, Plan, PlanTool, Resource, ToolAnswer,
};

/// The version of the protocol that this kit speaks. It is a preview.
pub const PROTOCOL: u32 = 1;

/// JSON-RPC's number for a request that is not known.
pub const UNKNOWN_METHOD: i64 = -32601;
/// JSON-RPC's number for a request that is not as it should be.
pub const INVALID_PARAMS: i64 = -32602;
/// The number of every other error.
pub const FAILED: i64 = -32000;

/// A request, and what answers it.
pub trait Call: Serialize {
    const METHOD: &'static str;
    type Answer: DeserializeOwned + Serialize + Admit + Send + 'static;
}

/// A request that a program makes of ADiva.
pub trait Question: Call {}

/// What a program sends is taken as ADiva shows it: texts lose what is not
/// shown and are cut where they are too long.
pub trait Admit {
    /// Says why it is refused.
    fn admit(&mut self) -> Result<(), String> {
        Ok(())
    }
}

macro_rules! calls {
    ($schemas:ident: $($method:literal => $of:ty => $answer:ty,)*) => {
        $(impl Call for $of {
            const METHOD: &'static str = $method;
            type Answer = $answer;
        })*

        /// Each of these requests with the schemas of its content and of its
        /// answer.
        #[cfg(feature = "schema")]
        pub(crate) fn $schemas(
            types: &mut schemars::SchemaGenerator,
        ) -> Vec<(&'static str, schemars::Schema, schemars::Schema)> {
            vec![$((
                $method,
                types.subschema_for::<$of>(),
                types.subschema_for::<$answer>(),
            ),)*]
        }
    };
}

calls! {
    call_schemas:
    "initialize" => Hello => Welcome,
    "view/event" => ViewEvent => Outcome,
    "ping" => Ping => Done,
    "settings/check" => CheckSetting => CheckedSetting,
    "run/prepare" => PrepareRun => PreparedRun,
    "tool/plan" => PlanTool => Plan,
    "tool/call" => CallTool => ToolAnswer,
    "tool/debug" => DebugTool => Debugged,
    "guard/connection" => GuardConnection => Done,
}

macro_rules! questions {
    ($($method:literal => $variant:ident($of:ty) => $answer:ty,)*) => {
        calls! { question_schemas: $($method => $of => $answer,)* }

        /// What a program asks ADiva.
        #[derive(Debug, Clone, PartialEq, Eq)]
        #[non_exhaustive]
        pub enum Ask {
            $($variant($of),)*
        }

        impl Ask {
            /// Reads a request of a program as ADiva does, with the reason when
            /// it is refused. `None` when there is no such request.
            pub fn admit(method: &str, params: &str) -> Option<Result<Self, String>> {
                Some(match method {
                    $($method => read_admitted(params).map(Self::$variant),)*
                    _ => return None,
                })
            }
        }

        $(impl Question for $of {}

        impl From<$of> for Ask {
            fn from(ask: $of) -> Self {
                Self::$variant(ask)
            }
        }

        impl TryFrom<Ask> for $of {
            type Error = Ask;

            /// Gives back a question of another kind.
            fn try_from(ask: Ask) -> Result<Self, Ask> {
                match ask {
                    Ask::$variant(ask) => Ok(ask),
                    other => Err(other),
                }
            }
        })*
    };
}

questions! {
    "dialog/confirm" => Confirm(Confirm) => Confirmed,
    "licence/ask" => Licence(AskLicence) => LicenceAnswer,
    "caller/ask" => Caller(AskAboutCaller) => Confirmed,
    "file/save" => SaveFile(SaveFile) => SavedFile,
    "toolchain/find" => FindToolchain(FindToolchain) => FoundToolchain,
    "toolchain/install" => InstallToolchain(InstallToolchain) => InstalledToolchain,
    "toolchain/lock" => LockToolchain(LockToolchain) => Done,
    "project/model" => Model(AskModel) => Model,
    "debug/connect" => Debugger(ConnectDebugger) => DebugSession,
}

fn read_admitted<T: DeserializeOwned + Admit>(params: &str) -> Result<T, String> {
    let mut read: T = serde_json::from_str(params).map_err(|error| error.to_string())?;
    read.admit()?;
    Ok(read)
}

/// Makes the texts of a question what ADiva shows.
fn titled(title: &mut String, text: &mut String) -> Result<(), String> {
    text::one_line(title);
    text::lines(text);
    if title.trim().is_empty() {
        return Err("the question has no title".into());
    }
    Ok(())
}

macro_rules! messages {
    ($(#[$about:meta])* $name:ident { $($method:literal => $variant:ident,)* }) => {
        $(#[$about])*
        #[derive(Debug, Clone, PartialEq)]
        pub enum $name {
            $($variant($variant),)*
        }

        impl $name {
            pub fn method(&self) -> &'static str {
                match self {
                    $(Self::$variant(_) => $method,)*
                }
            }

            /// The body of its packet.
            pub fn body(&self) -> Vec<u8> {
                match self {
                    $(Self::$variant(params) => notice($method, params),)*
                }
            }

            /// `None` when there is no such message.
            pub fn read(method: &str, params: &str) -> Option<serde_json::Result<Self>> {
                match method {
                    $($method => Some(serde_json::from_str(params).map(Self::$variant)),)*
                    _ => None,
                }
            }

            /// Every message with the schema of its content.
            #[cfg(feature = "schema")]
            pub(crate) fn schemas(
                types: &mut schemars::SchemaGenerator,
            ) -> Vec<(&'static str, schemars::Schema)> {
                vec![$(($method, types.subschema_for::<$variant>()),)*]
            }
        }

        $(impl From<$variant> for $name {
            fn from(message: $variant) -> Self {
                Self::$variant(message)
            }
        })*
    };
}

messages! {
    /// What ADiva tells a program.
    #[non_exhaustive]
    Event {
        "project/changed" => Project,
        "settings/changed" => Settings,
        "language/changed" => Language,
        "view/shown" => Shown,
        "command/run" => Command,
        "screen/input" => ScreenInput,
        "targets/watch" => WatchTargets,
        "targets/choose" => ChooseTarget,
        "targets/take_back" => TakeBackTarget,
        "toolchain/progress" => ToolchainProgress,
        "toolchain/changed" => ToolchainChanged,
        "caller/ended" => CallerEnded,
        "run/start" => StartRun,
        "run/stop" => StopRun,
        "run/left" => LeftRun,
        "debug/ended" => DebugEnded,
    }
}

messages! {
    /// What a program tells ADiva.
    Tell {
        "view/set" => SetView,
        "view/show" => ShowView,
        "view/close" => CloseView,
        "log/append" => AppendLog,
        "log/mark" => MarkLog,
        "log/clear" => ClearLog,
        "notice/show" => Notice,
        "state/set" => SetState,
        "conditions/set" => SetCondition,
        "output/write" => Output,
        "screen/open" => OpenScreen,
        "targets/set" => SetTargets,
        "toolchain/in_use" => UseToolchain,
        "toolchain/unlock" => UnlockToolchain,
        "run/state" => RunState,
        "run/ended" => RunEnded,
    }
}

/// The first message, which the program answers with a [`Welcome`] once it
/// can work.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Hello {
    /// The newest protocol that ADiva speaks. It speaks the earlier ones too.
    pub protocol: u32,
    /// ADiva's version.
    pub adiva: String,
    /// The extension's version, as its manifest has it.
    pub extension: String,
    /// The language of ADiva's interface: `en`, `fr`.
    pub language: String,
    /// The extension's settings, and those of ADiva that an extension can
    /// read.
    #[serde(default)]
    pub settings: Map<String, Value>,
    /// What the program keeps for the computer, see [`SetState`].
    #[serde(default)]
    pub state: Map<String, Value>,
    /// A folder for the program's own files.
    #[serde(serialize_with = "path")]
    pub data_dir: PathBuf,
}

impl Hello {
    /// That of an ADiva in English to an extension with no settings.
    pub fn new(data_dir: impl Into<PathBuf>) -> Self {
        Self {
            protocol: PROTOCOL,
            adiva: String::new(),
            extension: String::new(),
            language: "en".into(),
            settings: Map::new(),
            state: Map::new(),
            data_dir: data_dir.into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Welcome {
    /// The protocol that the program speaks.
    pub protocol: u32,
    /// The program's version. ADiva writes in the extension's output when it
    /// is not the manifest's: one of the two is of another day.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
}

impl Admit for Welcome {}

/// The answer that says only that it was done.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Done {}

impl Admit for Done {}

/// Asks whether the program still works on its messages.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Ping {}

/// The open folder. A program hears nothing of one that the developer does
/// not trust: only that it is not trusted.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Project {
    pub trusted: bool,
    /// The folder; none while no folder is open.
    #[serde(default, skip_serializing_if = "Option::is_none", serialize_with = "optional_path")]
    pub root: Option<PathBuf>,
    /// The kinds of project that it holds, by the names in manifests.
    #[serde(default)]
    pub kinds: Vec<String>,
    /// The names of the run configurations of the extension's run types, as the
    /// developer sees them. [`OpenConfiguration`](crate::HostAction) opens one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub configurations: Vec<String>,
    /// What the program keeps for this project, see [`SetState`].
    #[serde(default)]
    pub state: Map<String, Value>,
}

/// The extension's settings, all of them, and those of ADiva that an extension
/// can read.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Settings {
    pub settings: Map<String, Value>,
}

/// The language of ADiva's interface.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Language {
    pub language: String,
}

/// A window of the extension came to be seen, went out of sight or has
/// another size.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Shown {
    pub view: String,
    pub visible: bool,
    #[serde(default)]
    pub size: Size,
}

/// In pixels of the interface, which are larger on a screen with a scale.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Size {
    pub width: f32,
    pub height: f32,
}

/// A command of the extension was called.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Command {
    pub id: String,
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub args: Value,
}

/// The developer did something in a window. It is answered when it is done;
/// ADiva waits for five seconds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct ViewEvent {
    pub view: String,
    /// The revision of the tree it was done in.
    pub rev: u64,
    /// The part it was done in: a button, a menu, a field, a list, a screen.
    pub id: String,
    /// The row, for what was done in a row of a [`List`](crate::List).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub row: Option<String>,
    pub action: Action,
    /// See [`Action`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<Value>,
    /// What the fields of the view hold, by their ids.
    #[serde(default, skip_serializing_if = "Map::is_empty")]
    pub fields: Map<String, Value>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum Action {
    /// A button. In a row of a list `value` is the button's id, and `id` the
    /// list's.
    Press,
    /// A button that is [`held`](Button::held) went down.
    Hold,
    /// It was let go.
    Release,
    /// An item of a menu, whose id is `value`. For the menu of a row `id` is
    /// the list's.
    Choose,
    /// A field, which holds `value` now. It comes after a short rest.
    Change,
    /// The row of a list was selected.
    Select,
    /// The device of a [`Screen`](crate::Screen) is taken back from the agent
    /// that uses it.
    TakeBack,
}

/// The answer to a [`ViewEvent`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Outcome {
    /// What is wrong with a field, by its id. It stands beside the field until
    /// the next answer.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub errors: BTreeMap<String, String>,
}

impl Admit for Outcome {
    fn admit(&mut self) -> Result<(), String> {
        for (id, error) in &mut self.errors {
            view::id(id)?;
            text::one_line(error);
        }
        Ok(())
    }
}

/// Asks about a value of a setting that has `check` in the manifest, before it
/// is kept. ADiva waits for five seconds.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct CheckSetting {
    pub key: String,
    pub value: Value,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct CheckedSetting {
    /// Why the value cannot be used. ADiva shows it, and keeps the value.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// What is used while the setting is empty, which its field shows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub when_empty: Option<String>,
}

impl Admit for CheckedSetting {
    fn admit(&mut self) -> Result<(), String> {
        for text in [&mut self.error, &mut self.when_empty] {
            text.iter_mut().for_each(text::one_line);
        }
        Ok(())
    }
}

/// Asks the developer for a yes. It opens only in answer to a click, a command
/// or a key; at any other time ADiva shows a notice that opens it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Confirm {
    pub title: String,
    #[serde(default)]
    pub text: String,
    /// The label of the button that says yes: what it does.
    pub yes: String,
    /// It cannot be taken back.
    #[serde(default)]
    pub danger: bool,
}

impl Admit for Confirm {
    fn admit(&mut self) -> Result<(), String> {
        titled(&mut self.title, &mut self.text)?;
        text::one_line(&mut self.yes);
        if self.yes.trim().is_empty() {
            return Err("the button of the question has no label".into());
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Confirmed {
    pub yes: bool,
}

impl Admit for Confirmed {}

/// Nobody waits for the answer to a request any more.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Cancel {
    pub id: Id,
}

impl Cancel {
    pub const METHOD: &str = "$/cancel";
}

/// The program is to end, and is ended after this time. The end of its stdin
/// says the same.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Shutdown {
    pub seconds: u64,
}

impl Shutdown {
    pub const METHOD: &str = "shutdown";
}

/// A window shows this tree from now on.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct SetView {
    /// The view, by its id in the manifest.
    pub view: String,
    /// A number that grows with each tree. What the developer does in the
    /// tree comes with it.
    pub rev: u64,
    /// The title of a dialog, where the one in the manifest does not do.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    pub tree: Node,
}

/// Brings a window to the front. The keyboard stays where it is. A dialog
/// opens only in answer to a click, a command or a key; at any other time ADiva
/// shows a notice that opens it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct ShowView {
    pub view: String,
}

/// Closes a dialog of the extension.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct CloseView {
    pub view: String,
}

/// More rows for a [`Log`](crate::Log).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct AppendLog {
    pub id: String,
    pub rows: Vec<LogRow>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct LogRow {
    /// When it was written, as it is shown.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub time: String,
    #[serde(default)]
    pub level: Level,
    /// The part of the program that wrote it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub tag: String,
    /// What [`MarkLog`] names: the process, say.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub group: String,
    pub text: String,
    /// It belongs to the message of the row before: a stack trace's lines do.
    /// Such a message is shown or left out as a whole.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub joined: bool,
}

#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum Level {
    Verbose,
    Debug,
    #[default]
    Info,
    Warning,
    Error,
    Fatal,
}

/// The groups that the switch of a [`Log`](crate::Log) leaves in. They take
/// the place of those named before; the rows need not come again.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct MarkLog {
    pub id: String,
    pub groups: Vec<String>,
}

/// Takes all rows out of a [`Log`](crate::Log).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct ClearLog {
    pub id: String,
}

/// Says something where the developer sees it, whatever window is open.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Notice {
    #[serde(default)]
    pub level: NoticeLevel,
    pub text: String,
    /// A button without [`does`](Button::does) runs the command of the
    /// extension that has its id.
    #[serde(default)]
    pub buttons: Vec<Button>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum NoticeLevel {
    #[default]
    Info,
    Done,
    Warning,
    Error,
}

/// Keeps a value until the next start. `null` takes it out.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct SetState {
    pub scope: Scope,
    pub key: String,
    pub value: Value,
}

/// What a value is kept for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum Scope {
    Computer,
    /// The project in this folder, which is the open one. Another one's is
    /// refused: the developer may have opened it a moment ago.
    Project(#[serde(serialize_with = "path")] PathBuf),
}

/// Whether something holds, for the `when` of a command in the manifest, where
/// it is `state:<name>`. It holds until the program says otherwise or ends.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct SetCondition {
    /// A small letter, then small letters, digits and `_`.
    pub name: String,
    pub on: bool,
}

/// Writes to the extension's channel in the Output window, where what it
/// writes to stderr goes too.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Output {
    pub text: String,
}

impl Tell {
    /// Reads a message of a program as ADiva does: with the texts as they are
    /// shown, and with the reason when it is refused. `None` when there is no
    /// such message.
    pub fn admit(method: &str, params: &str) -> Option<Result<Self, String>> {
        if method == "view/set" && params.len() > limits::TREE {
            return Some(Err(format!("it is larger than {} KB", limits::TREE / 1024)));
        }
        Some(match Self::read(method, params)? {
            Ok(tell) => tell.admitted(),
            Err(error) => Err(error.to_string()),
        })
    }

    fn admitted(mut self) -> Result<Self, String> {
        match &mut self {
            Self::SetView(set) => {
                view::id(&set.view)?;
                set.title.iter_mut().for_each(text::one_line);
                set.tree.admit()?;
            }
            Self::ShowView(ShowView { view: id })
            | Self::CloseView(CloseView { view: id })
            | Self::ClearLog(ClearLog { id }) => view::id(id)?,
            Self::OpenScreen(open) => open.admit()?,
            Self::SetTargets(set) => set.admit()?,
            Self::UseToolchain(using) => using.admit()?,
            Self::UnlockToolchain(unlock) => unlock.admit()?,
            Self::RunState(state) => state.admit()?,
            Self::RunEnded(ended) => ended.admit()?,
            Self::SetState(set) => {
                view::id(&set.key)?;
                let bytes = serde_json::to_vec(&set.value).map_or(0, |value| value.len());
                if bytes > limits::STATE {
                    return Err(format!("the value is larger than {} KB", limits::STATE / 1024));
                }
            }
            Self::AppendLog(append) => {
                view::id(&append.id)?;
                if append.rows.len() > limits::LOG_ROWS {
                    return Err(format!("it has more than {} rows", limits::LOG_ROWS));
                }
                for row in &mut append.rows {
                    for text in [&mut row.time, &mut row.tag, &mut row.group] {
                        text::one_line(text);
                    }
                    text::row(&mut row.text);
                }
            }
            Self::MarkLog(mark) => {
                view::id(&mark.id)?;
                if mark.groups.len() > limits::GROUPS {
                    return Err(format!("it names more than {} groups", limits::GROUPS));
                }
                // As the rows name them.
                mark.groups.iter_mut().for_each(text::one_line);
            }
            Self::Notice(notice) => {
                text::notice(&mut notice.text);
                if notice.text.trim().is_empty() {
                    return Err("the notice says nothing".into());
                }
                if notice.buttons.len() > limits::BUTTONS {
                    return Err(format!("it has more than {} buttons", limits::BUTTONS));
                }
                notice.buttons.iter_mut().try_for_each(Button::admit)?;
            }
            Self::SetCondition(condition) => {
                let mut letters = condition.name.chars();
                let named = letters.next().is_some_and(|c| c.is_ascii_lowercase())
                    && letters.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
                    && condition.name.len() <= limits::ID;
                if !named {
                    return Err("a condition's name is a small letter, then small letters, \
                                digits and `_`"
                        .into());
                }
            }
            Self::Output(output) => text::lines(&mut output.text),
        }
        Ok(self)
    }
}

/// What a request is known by: ADiva's and this kit's are numbers.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(untagged)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum Id {
    Number(u64),
    Text(String),
}

/// A message, before it is known what its content is.
#[derive(Debug, PartialEq, Eq)]
pub enum Incoming {
    Request {
        id: Id,
        method: String,
        params: String,
    },
    Notice {
        method: String,
        params: String,
    },
    /// The answer to a request: its content, or the words of an error as they
    /// are shown.
    Answer {
        id: Id,
        result: Result<String, String>,
    },
}

#[derive(Deserialize)]
struct Envelope<'a> {
    id: Option<Id>,
    #[serde(borrow)]
    method: Option<Cow<'a, str>>,
    #[serde(borrow)]
    params: Option<&'a RawValue>,
    #[serde(borrow)]
    result: Option<&'a RawValue>,
    error: Option<ErrorSaid>,
}

#[derive(Serialize, Deserialize)]
struct ErrorSaid {
    #[serde(default)]
    code: i64,
    message: String,
}

impl Incoming {
    /// Reads the body of a packet.
    pub fn read(body: &[u8]) -> Result<Self, String> {
        let envelope: Envelope = serde_json::from_slice(body).map_err(|error| error.to_string())?;
        let params = || envelope.params.map_or("{}", RawValue::get).to_owned();
        match (envelope.method, envelope.id) {
            (Some(method), Some(id)) => {
                Ok(Self::Request { id, params: params(), method: method.into_owned() })
            }
            (Some(method), None) => {
                Ok(Self::Notice { params: params(), method: method.into_owned() })
            }
            (None, Some(id)) => {
                let result = match envelope.error {
                    Some(error) => Err(text::as_shown(error.message)),
                    None => Ok(envelope.result.map_or("null", RawValue::get).to_owned()),
                };
                Ok(Self::Answer { id, result })
            }
            (None, None) => Err("it has no method and no id".into()),
        }
    }
}

#[derive(Serialize)]
struct Outgoing<'a, P> {
    jsonrpc: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    id: Option<&'a Id>,
    #[serde(skip_serializing_if = "Option::is_none")]
    method: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    params: Option<&'a P>,
    #[serde(skip_serializing_if = "Option::is_none")]
    result: Option<&'a P>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<ErrorSaid>,
}

impl<P> Default for Outgoing<'_, P> {
    fn default() -> Self {
        Self { jsonrpc: "2.0", id: None, method: None, params: None, result: None, error: None }
    }
}

impl<P: Serialize> Outgoing<'_, P> {
    fn body(&self) -> Vec<u8> {
        // Every type of this module can be written: its keys are texts.
        serde_json::to_vec(self).unwrap_or_default()
    }
}

/// The body of a message without an answer.
pub fn notice(method: &str, params: &impl Serialize) -> Vec<u8> {
    Outgoing { method: Some(method), params: Some(params), ..Outgoing::default() }.body()
}

/// The body of a request.
pub fn request<C: Call>(id: &Id, call: &C) -> Vec<u8> {
    let (method, params) = (Some(C::METHOD), Some(call));
    Outgoing { id: Some(id), method, params, ..Outgoing::default() }.body()
}

/// The body of an answer.
pub fn answer(id: &Id, result: &impl Serialize) -> Vec<u8> {
    Outgoing { id: Some(id), result: Some(result), ..Outgoing::default() }.body()
}

/// The body of an answer that says why it was not done.
pub fn refusal(id: &Id, code: i64, why: &str) -> Vec<u8> {
    let error = Some(ErrorSaid { code, message: why.to_owned() });
    Outgoing::<()> { id: Some(id), error, ..Outgoing::default() }.body()
}

/// A path as text. One that is none in Unicode is written as near to it as
/// can be, since JSON holds nothing else.
fn path<S: Serializer>(path: &Path, to: S) -> Result<S::Ok, S::Error> {
    to.serialize_str(&path.to_string_lossy())
}

fn optional_path<S: Serializer>(root: &Option<PathBuf>, to: S) -> Result<S::Ok, S::Error> {
    root.as_deref().map(Path::to_string_lossy).serialize(to)
}

fn paths<S: Serializer>(paths: &[PathBuf], to: S) -> Result<S::Ok, S::Error> {
    to.collect_seq(paths.iter().map(|path| path.to_string_lossy()))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn told(body: &[u8]) -> (String, String) {
        match Incoming::read(body) {
            Ok(Incoming::Notice { method, params }) => (method, params),
            other => panic!("{other:?}"),
        }
    }

    /// The names and the form of every message, as they are published.
    #[test]
    fn each_message_is_written_as_the_protocol_says() {
        let state = |scope, value| SetState { scope, key: "device".into(), value };
        let row = LogRow { text: "x".into(), joined: true, ..LogRow::default() };
        let target = Target {
            id: "a".into(),
            name: "A".into(),
            used_by: Some(Caller::Run("7".into())),
            ..Target::default()
        };
        let extra = Button { id: "new".into(), label: "New".into(), ..Button::default() };
        let tells: [(Tell, Value); 14] = [
            (
                SetView { view: "log".into(), rev: 3, title: None, tree: Node::text("x") }.into(),
                json!({"view": "log", "rev": 3, "tree": {"text": {"text": "x", "style": "normal"}}}),
            ),
            (CloseView { view: "log".into() }.into(), json!({"view": "log"})),
            (
                OpenScreen { view: "log".into(), id: "s".into(), stream: 3 }.into(),
                json!({"view": "log", "id": "s", "stream": 3}),
            ),
            (
                SetTargets { targets: vec![target], note: None, extra: vec![extra] }.into(),
                json!({
                    "targets": [{"id": "a", "name": "A", "used_by": {"run": "7"}}],
                    "extra": [{"id": "new", "label": "New", "kind": "normal"}],
                }),
            ),
            (
                UseToolchain { id: "sdk".into(), version: None, why: Some("x".into()) }.into(),
                json!({"id": "sdk", "why": "x"}),
            ),
            (UnlockToolchain { id: "sdk".into() }.into(), json!({"id": "sdk"})),
            (ShowView { view: "log".into() }.into(), json!({"view": "log"})),
            (
                AppendLog { id: "log".into(), rows: vec![row] }.into(),
                json!({"id": "log", "rows": [{"level": "info", "text": "x", "joined": true}]}),
            ),
            (
                MarkLog { id: "log".into(), groups: vec!["7".into()] }.into(),
                json!({"id": "log", "groups": ["7"]}),
            ),
            (ClearLog { id: "log".into() }.into(), json!({"id": "log"})),
            (
                Notice { level: NoticeLevel::Error, text: "x".into(), buttons: vec![] }.into(),
                json!({"level": "error", "text": "x", "buttons": []}),
            ),
            (
                state(Scope::Project("/a".into()), json!([1])).into(),
                json!({"scope": {"project": "/a"}, "key": "device", "value": [1]}),
            ),
            (
                SetCondition { name: "on".into(), on: true }.into(),
                json!({"name": "on", "on": true}),
            ),
            (Output { text: "x".into() }.into(), json!({"text": "x"})),
        ];
        for (tell, expected) in tells {
            let (method, params) = told(&tell.body());
            assert_eq!(method, tell.method());
            assert_eq!(serde_json::from_str::<Value>(&params).unwrap(), expected);
            assert_eq!(Tell::admit(&method, &params), Some(Ok(tell)));
        }
        let computer = serde_json::to_value(state(Scope::Computer, Value::Null)).unwrap();
        assert_eq!(computer, json!({"scope": "computer", "key": "device", "value": null}));

        let project = Project {
            trusted: true,
            root: Some("/a".into()),
            kinds: vec!["android".into()],
            configurations: vec!["Shop".into()],
            state: Map::new(),
        };
        let input = |input| ScreenInput { view: "v".into(), id: "s".into(), input };
        let start = StartRun {
            run: 7,
            config: Map::from_iter([("name".to_owned(), "Shop".into())]),
            folder: "/a".into(),
            target: None,
            mode: RunMode::Run,
        };
        let started = json!({"run": 7, "config": {"name": "Shop"}, "folder": "/a", "mode": "run"});
        let events: [(Event, Value); 20] = [
            (LeftRun { start: start.clone() }.into(), json!({"start": started})),
            (start.into(), started),
            (StopRun { run: 7, end: true }.into(), json!({"run": 7, "end": true})),
            (DebugEnded { run: 7, session: 2 }.into(), json!({"run": 7, "session": 2})),
            (
                input(Input::Touch { x: 1, y: 2, down: true }).into(),
                json!({"view": "v", "id": "s", "input": {"touch": {"x": 1, "y": 2, "down": true}}}),
            ),
            (
                input(Input::Pinch { fingers: [(1, 2), (3, 4)], down: false }).into(),
                json!({"view": "v", "id": "s", "input": {
                    "pinch": {"fingers": [[1, 2], [3, 4]], "down": false}}}),
            ),
            (
                input(Input::Key { key: "Enter".into(), down: true }).into(),
                json!({"view": "v", "id": "s", "input": {"key": {"key": "Enter", "down": true}}}),
            ),
            (
                input(Input::Text("é".into())).into(),
                json!({"view": "v", "id": "s", "input": {"text": "é"}}),
            ),
            (
                input(Input::Size { width: 9, height: 8 }).into(),
                json!({"view": "v", "id": "s", "input": {"size": {"width": 9, "height": 8}}}),
            ),
            (WatchTargets { on: true }.into(), json!({"on": true})),
            (ChooseTarget { id: "a".into() }.into(), json!({"id": "a"})),
            (TakeBackTarget { id: "a".into() }.into(), json!({"id": "a"})),
            (
                ToolchainProgress { id: "sdk".into(), doing: "x".into(), percent: Some(5) }.into(),
                json!({"id": "sdk", "doing": "x", "percent": 5}),
            ),
            (ToolchainChanged { id: "sdk".into() }.into(), json!({"id": "sdk"})),
            (
                CallerEnded { caller: Caller::Orchestrator }.into(),
                json!({"caller": "orchestrator"}),
            ),
            (
                project.into(),
                json!({
                    "trusted": true,
                    "root": "/a",
                    "kinds": ["android"],
                    "configurations": ["Shop"],
                    "state": {},
                }),
            ),
            (Settings::default().into(), json!({"settings": {}})),
            (Language { language: "fr".into() }.into(), json!({"language": "fr"})),
            (
                Shown { view: "log".into(), visible: true, size: Size::default() }.into(),
                json!({"view": "log", "visible": true, "size": {"width": 0.0, "height": 0.0}}),
            ),
            (Command { id: "run".into(), args: Value::Null }.into(), json!({"id": "run"})),
        ];
        for (event, expected) in events {
            let (method, params) = told(&event.body());
            assert_eq!(serde_json::from_str::<Value>(&params).unwrap(), expected);
            assert_eq!(Event::read(&method, &params).unwrap().unwrap(), event);
        }
    }

    /// Reads what a request and its answer are written as.
    fn exchanged<C>(call: C, asked: Value, given: C::Answer, answered: Value)
    where
        C: Call + DeserializeOwned + PartialEq + std::fmt::Debug,
        C::Answer: PartialEq + std::fmt::Debug,
    {
        let method = C::METHOD;
        assert_eq!(serde_json::to_value(&call).unwrap(), asked, "{method}");
        assert_eq!(serde_json::from_value::<C>(asked).unwrap(), call);
        assert_eq!(serde_json::to_value(&given).unwrap(), answered, "{method}");
        let mut read: C::Answer = serde_json::from_value(answered).unwrap();
        assert_eq!(read.admit(), Ok(()), "{method}");
        assert_eq!(read, given);
    }

    #[test]
    fn each_request_of_adiva_and_its_answer_are_written_as_the_protocol_says() {
        let event = ViewEvent {
            view: "v".into(),
            rev: 3,
            id: "devices".into(),
            row: Some("a".into()),
            action: Action::Press,
            value: Some("start".into()),
            fields: Map::from_iter([("cores".to_owned(), 4.into())]),
        };
        let asked = json!({"view": "v", "rev": 3, "id": "devices", "row": "a", "action": "press",
            "value": "start", "fields": {"cores": 4}});
        let errors = BTreeMap::from([("cores".into(), "Too many.".into())]);
        let answered = json!({"errors": {"cores": "Too many."}});
        exchanged(event, asked, Outcome { errors }, answered);

        let checked = CheckedSetting { error: None, when_empty: Some("/sdk".into()) };
        exchanged(
            CheckSetting { key: "sdk_dir".into(), value: "".into() },
            json!({"key": "sdk_dir", "value": ""}),
            checked,
            json!({"when_empty": "/sdk"}),
        );
        let config = || Map::from_iter([("adapter".to_owned(), "board".into())]);
        let prepare = PrepareRun {
            run: 7,
            config: config(),
            folder: "/a".into(),
            target: Some("b".into()),
            mode: RunMode::Debug,
        };
        let asked = json!({"run": 7, "config": {"adapter": "board"}, "folder": "/a",
            "target": "b", "mode": "debug"});
        exchanged(
            prepare.clone(),
            asked.clone(),
            PreparedRun::Ready(ReadyRun { config: config(), target: Some("c".into()) }),
            json!({"ready": {"config": {"adapter": "board"}, "target": "c"}}),
        );
        let offer = Button {
            id: "set-up".into(),
            label: "Set Up".into(),
            args: Box::new(json!({"device": "b"})),
            ..Button::default()
        };
        exchanged(
            prepare,
            asked,
            PreparedRun::Refused(RefusedRun { text: "No board.".into(), offers: vec![offer] }),
            json!({"refused": {"text": "No board.", "offers": [
                {"id": "set-up", "label": "Set Up", "args": {"device": "b"}, "kind": "normal"}]}}),
        );
        let plan = Plan {
            looks: true,
            on: Some(Resource { key: "a".into(), name: "A".into() }),
            ask: Need::AsTheModeSays,
            title: "Look".into(),
        };
        let planned = json!({"looks": true, "on": {"key": "a", "name": "A"},
            "ask": "as_the_mode_says", "title": "Look"});
        exchanged(
            PlanTool {
                caller: Caller::Run("7".into()),
                who: "w".into(),
                tool: "t".into(),
                input: json!({}),
                folder: "/a".into(),
            },
            json!({"caller": {"run": "7"}, "who": "w", "tool": "t", "input": {}, "folder": "/a"}),
            plan.clone(),
            planned.clone(),
        );
        let (caller, who, tool, folder) =
            (Caller::Orchestrator, String::new(), "t".to_owned(), PathBuf::from("/a"));
        let picture = Image { media_type: "image/png".into(), data: "iVBO".into() };
        exchanged(
            CallTool {
                caller: caller.clone(),
                who: who.clone(),
                tool: tool.clone(),
                folder: folder.clone(),
                plan: plan.clone(),
                input: json!({}),
                wait_ms: 45_000,
            },
            json!({"caller": "orchestrator", "who": "", "tool": "t", "folder": "/a",
                "plan": planned, "input": {}, "wait_ms": 45_000}),
            ToolAnswer { text: "x".into(), picture: Some(picture), goes_on: true },
            json!({"text": "x", "picture": {"media_type": "image/png", "data": "iVBO"},
                "goes_on": true}),
        );
        exchanged(
            DebugTool { caller: caller.clone(), who, tool, folder, plan, config: json!({}) },
            json!({"caller": "orchestrator", "who": "", "tool": "t", "folder": "/a",
                "plan": planned, "config": {}}),
            Debugged { text: "x".into(), stream: 3 },
            json!({"text": "x", "stream": 3}),
        );
        exchanged(
            GuardConnection { caller, guard: "adb".into(), stream: 2, ports: vec![4000] },
            json!({"caller": "orchestrator", "guard": "adb", "stream": 2, "ports": [4000]}),
            Done {},
            json!({}),
        );
    }

    #[test]
    fn each_question_of_a_program_and_its_answer_are_written_as_the_protocol_says() {
        let words = DebuggerWords { no_answer: None, held: Some("Another one has it.".into()) };
        exchanged(
            ConnectDebugger { run: 7, stream: 3, starts_waiting: true, words },
            json!({"run": 7, "stream": 3, "starts_waiting": true,
                "words": {"held": "Another one has it."}}),
            DebugSession { session: 2 },
            json!({"session": 2}),
        );
        exchanged(
            Confirm { title: "a".into(), text: "b".into(), yes: "c".into(), danger: true },
            json!({"title": "a", "text": "b", "yes": "c", "danger": true}),
            Confirmed { yes: true },
            json!({"yes": true}),
        );
        exchanged(
            AskAboutCaller { caller: Caller::Orchestrator, title: "a".into(), text: "b".into() },
            json!({"caller": "orchestrator", "title": "a", "text": "b"}),
            Confirmed { yes: false },
            json!({"yes": false}),
        );
        let (id, title) = ("sdk".to_owned(), "a".to_owned());
        exchanged(
            AskLicence { id, title, text: "b".into(), url: None },
            json!({"id": "sdk", "title": "a", "text": "b"}),
            LicenceAnswer { accepted_at: Some("2026-12-27T09:30:00Z".into()) },
            json!({"accepted_at": "2026-12-27T09:30:00Z"}),
        );
        exchanged(
            SaveFile { name: "a.png".into() },
            json!({"name": "a.png"}),
            SavedFile { path: Some("/a.png".into()) },
            json!({"path": "/a.png"}),
        );
        let installed = InstalledToolchain {
            version: "1".into(),
            dir: "/t/1".into(),
            ready: false,
            accepted_at: None,
            said: Some("no".into()),
        };
        let written = json!({"version": "1", "dir": "/t/1", "ready": false, "said": "no"});
        let detected = |from| DetectedToolchain { dir: "/s".into(), from, version: None };
        exchanged(
            FindToolchain { id: "sdk".into() },
            json!({"id": "sdk"}),
            FoundToolchain {
                installed: vec![installed.clone()],
                detected: vec![
                    detected(DetectedFrom::Variable("SDK".into())),
                    detected(DetectedFrom::UsualPlace),
                ],
                offered: Some(OfferedToolchain {
                    version: "2".into(),
                    size: 9,
                    licence: "https://example.org".into(),
                    must_accept: true,
                }),
                folder: "/t".into(),
            },
            json!({
                "installed": [written],
                "detected": [
                    {"dir": "/s", "from": {"variable": "SDK"}}, {"dir": "/s", "from": "usual_place"},
                ],
                "offered": {"version": "2", "size": 9, "licence": "https://example.org",
                    "must_accept": true},
                "folder": "/t",
            }),
        );
        let id = || "sdk".to_owned();
        exchanged(InstallToolchain { id: id() }, json!({"id": "sdk"}), installed, written);
        exchanged(LockToolchain { id: id() }, json!({"id": "sdk"}), Done {}, json!({}));
        let module = Module {
            name: ":app".into(),
            kind: "gradle".into(),
            folder: "/a/app".into(),
            variants: vec!["debug".into()],
            sources: vec!["/a/app/src".into()],
            targets: vec![ModuleTarget {
                name: "app".into(),
                kind: "android-app".into(),
                outputs: vec!["/a/app.apk".into()],
            }],
        };
        let written = json!({"modules": [{"name": ":app", "kind": "gradle", "folder": "/a/app",
            "variants": ["debug"], "sources": ["/a/app/src"], "targets": [
                {"name": "app", "kind": "android-app", "outputs": ["/a/app.apk"]}]}]});
        exchanged(AskModel {}, json!({}), Model { modules: vec![module] }, written);
    }

    /// What a later version adds takes nothing away, and says no more than
    /// it did.
    #[test]
    fn what_a_later_version_brings_is_taken_at_its_strictest() {
        let mut plan: Plan = serde_json::from_value(
            json!({"title": "x", "looks": false, "ask": "if_it_rains", "colour": 3}),
        )
        .unwrap();
        assert_eq!((plan.admit(), plan.ask), (Ok(()), Need::Always));
        let plan: Plan = serde_json::from_value(json!({"title": "x"})).unwrap();
        assert_eq!((plan.ask, plan.looks), (Need::Always, false));
        let close: CloseStream =
            serde_json::from_value(json!({"stream": 1, "end": "half"})).unwrap();
        assert_eq!(close.end, StreamEnd::Both);
        assert_eq!(Ask::admit("window/shake", "{}"), None);
        assert_eq!(Event::read("weather/changed", "{}").map(|read| read.is_ok()), None);
    }

    #[test]
    fn a_question_or_an_answer_that_cannot_be_used_is_refused_with_the_reason() {
        for (method, params, reason) in [
            ("dialog/confirm", json!({"title": "\u{200b}", "yes": "Yes"}), "has no title"),
            ("debug/connect", json!({"run": 1}), "missing field `stream`"),
            ("dialog/confirm", json!({"title": "x", "yes": " "}), "has no label"),
            ("licence/ask", json!({"id": "", "title": "x"}), "an id is empty"),
            ("licence/ask", json!({"id": "a", "title": "x", "url": "file:///a"}), "not http"),
            ("file/save", json!({"name": "../a"}), "not the name of a file"),
            ("caller/ask", json!({"caller": {"run": ""}, "title": "x"}), "an id is empty"),
            ("toolchain/install", json!({}), "missing field `id`"),
        ] {
            let why = Ask::admit(method, &params.to_string()).unwrap().unwrap_err();
            assert!(why.contains(reason), "{method} {params}: {why}");
        }
        let picture = |media_type: &str, data: String| ToolAnswer {
            picture: Some(Image { media_type: media_type.into(), data }),
            ..ToolAnswer::default()
        };
        let large = "A".repeat(limits::IMAGE.div_ceil(3) * 4 + 4);
        for (mut answer, reason) in [
            (picture("image/svg+xml", "AAAA".into()), "no JPEG"),
            (picture("image/png", "<svg>".into()), "not in base64"),
            (picture("image/png", large), "larger than 1024 KB"),
        ] {
            assert!(answer.admit().unwrap_err().contains(reason));
        }
        assert!(Plan::default().admit().unwrap_err().contains("no title"));
        let button = Button { id: "a".into(), label: "A".into(), ..Button::default() };
        let refused = |text: &str, offers| {
            PreparedRun::Refused(RefusedRun { text: text.into(), offers }).admit()
        };
        assert!(refused("\u{200b}", Vec::new()).unwrap_err().contains("no reason"));
        assert!(refused("x", vec![button; limits::BUTTONS + 1]).unwrap_err().contains("5 offers"));
        assert!(refused("x", vec![Button::default()]).unwrap_err().contains("an id is empty"));
        let ready = ReadyRun { target: Some(String::new()), ..ReadyRun::default() };
        assert!(PreparedRun::Ready(ready).admit().unwrap_err().contains("an id is empty"));
    }

    #[test]
    fn requests_and_answers_are_those_of_json_rpc() {
        let press = ViewEvent {
            view: "log".into(),
            rev: 3,
            id: "device".into(),
            row: None,
            action: Action::Choose,
            value: Some("a".into()),
            fields: Map::new(),
        };
        let id = Id::Number(7);
        let body: Value = serde_json::from_slice(&request(&id, &press)).unwrap();
        let params = json!({
            "view": "log", "rev": 3, "id": "device", "action": "choose", "value": "a"
        });
        let expected = json!({"jsonrpc": "2.0", "id": 7, "method": "view/event", "params": params});
        assert_eq!(body, expected);
        let answered = Incoming::read(&answer(&id, &Done {}));
        assert_eq!(answered, Ok(Incoming::Answer { id: id.clone(), result: Ok("{}".into()) }));
        let refused = Incoming::read(&refusal(&id, FAILED, "no"));
        assert_eq!(refused, Ok(Incoming::Answer { id, result: Err("no".into()) }));
        let long = format!("\u{1b}[31m{}", "x".repeat(limits::TEXT));
        let refused = Incoming::read(&refusal(&Id::Number(7), FAILED, &long));
        let Ok(Incoming::Answer { result: Err(words), .. }) = refused else {
            panic!("{refused:?}")
        };
        assert!(words.starts_with("[31mx") && words.chars().count() <= limits::LINE + 1);
        let named = Incoming::read(br#"{"id": "a", "method": "ping"}"#);
        let expected = Incoming::Request {
            id: Id::Text("a".into()),
            method: "ping".into(),
            params: "{}".into(),
        };
        assert_eq!(named, Ok(expected));
        assert!(Incoming::read(b"{}").is_err() && Incoming::read(b"[]").is_err());
    }

    #[test]
    fn a_message_that_cannot_be_used_is_refused_with_the_reason() {
        let refused = [
            ("view/set", json!({"view": "v", "rev": 1, "tree": {"text": 1}}), "invalid type"),
            ("view/show", json!({"view": ""}), "an id is empty"),
            ("notice/show", json!({"text": "\u{200b}"}), "says nothing"),
            (
                "notice/show",
                json!({"text": "x", "buttons": [{"id": "a", "label": ""}]}),
                "has no label",
            ),
            ("conditions/set", json!({"name": "Can run", "on": true}), "a small letter"),
            ("state/set", json!({"scope": "computer", "value": 1}), "missing field `key`"),
            (
                "targets/set",
                json!({"targets": [{"id": "a", "name": "A"}, {"id": "a", "name": "B"}]}),
                "two targets have the id `a`",
            ),
            ("screen/open", json!({"view": "v", "id": "", "stream": 1}), "an id is empty"),
            ("run/state", json!({"run": 1, "text": " "}), "says nothing"),
            (
                "run/ended",
                json!({"run": 1, "offers": [{"id": "a", "label": "A"}]}),
                "does not say what went wrong",
            ),
        ];
        for (method, params, reason) in refused {
            let answer = Tell::admit(method, &params.to_string()).unwrap().unwrap_err();
            assert!(answer.contains(reason), "{method} {params}: {answer}");
        }
        let long = "x".repeat(limits::TREE);
        let large = json!({"view": "v", "rev": 1, "tree": {"text": {"text": long}}}).to_string();
        assert!(Tell::admit("view/set", &large).unwrap().unwrap_err().contains("256 KB"));
        let rows = vec![json!({"text": ""}); limits::LOG_ROWS + 1];
        let many = json!({"id": "log", "rows": rows}).to_string();
        assert!(Tell::admit("log/append", &many).unwrap().unwrap_err().contains("10000 rows"));
        let buttons = vec![json!({"id": "a", "label": "A"}); limits::BUTTONS + 1];
        let notice = json!({"text": "x", "buttons": buttons}).to_string();
        assert!(Tell::admit("notice/show", &notice).unwrap().unwrap_err().contains("5 buttons"));
        let targets = vec![json!({"id": "a", "name": "A"}); limits::TARGETS + 1];
        let set = json!({"targets": targets}).to_string();
        assert!(Tell::admit("targets/set", &set).unwrap().unwrap_err().contains("200 targets"));
        let mark = json!({"id": "log", "groups": vec!["1"; limits::GROUPS + 1]}).to_string();
        assert!(Tell::admit("log/mark", &mark).unwrap().unwrap_err().contains("1000 groups"));
        let value = "x".repeat(limits::STATE);
        let state = json!({"scope": "computer", "key": "a", "value": value}).to_string();
        assert!(Tell::admit("state/set", &state).unwrap().unwrap_err().contains("64 KB"));
        assert_eq!(Tell::admit("window/shake", "{}"), None);
    }
}
