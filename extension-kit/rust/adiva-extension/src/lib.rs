//! Write the program of an ADiva extension.
//!
//! An extension's program runs beside ADiva for as long as it is needed. It
//! shows windows, answers commands and keeps a small state, by messages over
//! its stdin and stdout. It may run apps on a device and show its screen, answer
//! the tools of agents and guard a connection. This crate has the messages as types, and
//! the loop that reads and writes them:
//!
//! ```no_run
//! use adiva_extension::{Event, Extension, Hello, Host, Node, Request, serve};
//!
//! struct Hi(Option<Host>);
//!
//! impl Extension for Hi {
//!     fn start(&mut self, host: Host, hello: Hello) -> Result<(), String> {
//!         let text = if hello.language == "fr" { "Bonjour" } else { "Hello" };
//!         host.show("hi", Node::text(text));
//!         self.0 = Some(host);
//!         Ok(())
//!     }
//!     fn event(&mut self, _: Event) {}
//!     fn request(&mut self, request: Request) {
//!         request.refuse("There is nothing to press.");
//!     }
//! }
//!
//! fn main() -> std::process::ExitCode {
//!     serve(Hi(None))
//! }
//! ```
//!
//! [`TestHost`] is an ADiva for tests. A program in another language speaks
//! the same messages, which [`messages`] and [`wire`] describe.
//!
//! The protocol is a preview: it may still change with a new version of
//! ADiva.

pub mod limits;
pub mod messages;
#[cfg(feature = "schema")]
pub mod schema;
mod serve;
pub mod streams;
mod test_host;
mod text;
mod view;
pub mod wire;

pub use messages::{
    Action, AppendLog, Ask, AskAboutCaller, AskLicence, AskModel, CallTool, Caller, CallerEnded,
    CheckSetting, CheckedSetting, ChooseTarget, ClearLog, CloseView, Command, Confirm, Confirmed,
    ConnectDebugger, DebugEnded, DebugSession, DebugTool, Debugged, DebuggerWords, DetectedFrom,
    DetectedToolchain, Done, Event, FindToolchain, Format, FoundToolchain, GuardConnection, Hello,
    Image, Input, InstallToolchain, InstalledToolchain, Language, LeftRun, Level, LicenceAnswer,
    LockToolchain, LogRow, MarkLog, Model, Module, ModuleTarget, Need, Notice, NoticeLevel,
    OfferedToolchain, OpenScreen, Outcome, Output, PROTOCOL, Plan, PlanTool, PrepareRun,
    PreparedRun, Project, Question, ReadyRun, RefusedRun, Resource, RunEnded, RunMode, RunState,
    SaveFile, SavedFile, Scope, ScreenInput, SetCondition, SetState, SetTargets, SetView, Settings,
    ShowView, Shown, Size, StartRun, StopRun, TakeBackTarget, Target, Tell, ToolAnswer,
    ToolchainChanged, ToolchainProgress, UnlockToolchain, UseToolchain, ViewEvent, WatchTargets,
};
pub use serve::{Extension, Failure, Host, Pending, Reply, Request, serve, serve_on};
pub use streams::{Picture, PictureWriter, Pictures, Stream, StreamReader, StreamWriter};
pub use test_host::{Asked, TestHost, Waiting};
pub use text::{as_shown, is_hidden};
pub use view::{
    Button, ButtonKind, Empty, Field, FieldKind, Group, HostAction, Item, Links, List, ListRow,
    Log, Menu, MenuItem, Node, Only, Screen, Step, StepState, Style, Text,
};
