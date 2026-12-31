//! Run and Debug: ADiva builds, keeps the configurations and has the
//! debuggers; the program readies what is run on, starts the app and follows it
//! to its end.
//!
//! [`PrepareRun`] comes first, then ADiva builds, then [`StartRun`]. The
//! program says how far it is with [`RunState`] and once that it is over with
//! [`RunEnded`]. [`StopRun`] may come at any time after the answer to the first.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::{Admit, path};
use crate::view::Button;
use crate::{limits, text};

/// Whether the developer pressed Run or Debug.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum RunMode {
    #[default]
    Run,
    Debug,
}

/// Makes everything ready for a run before ADiva builds: starts the device,
/// say, and waits for it. It may take as long as it needs, and may be
/// cancelled.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct PrepareRun {
    /// ADiva's number for the run. No other run gets it, also after a restart
    /// of the program.
    pub run: u64,
    /// The configuration as `launch.json` has it, with its variables filled in.
    /// `adapter` is the run type.
    pub config: Map<String, Value>,
    /// The folder it is of.
    #[serde(serialize_with = "path")]
    pub folder: PathBuf,
    /// The target it is to run on. None when the run type has none, or there
    /// is none to choose.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    pub mode: RunMode,
}

/// The answer to [`PrepareRun`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum PreparedRun {
    Ready(ReadyRun),
    Refused(RefusedRun),
}

/// ADiva goes on: it builds, and starts the run.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct ReadyRun {
    /// The configuration to go on with: the one that came, or with what the
    /// program knows better, its build (`preLaunchTask`) among it. `name` and
    /// `adapter` stay as they came.
    pub config: Map<String, Value>,
    /// The target it runs on, which a restart of the run uses again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
}

/// Nothing is run.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct RefusedRun {
    /// Why, for the developer.
    pub text: String,
    /// What helps. A button without [`does`](Button::does) runs the command of
    /// the extension that has its id.
    #[serde(default)]
    pub offers: Vec<Button>,
}

impl Admit for PreparedRun {
    fn admit(&mut self) -> Result<(), String> {
        match self {
            Self::Ready(ReadyRun { target, .. }) => {
                target.as_deref().map_or(Ok(()), crate::view::id)
            }
            Self::Refused(RefusedRun { text, offers }) => {
                text::notice(text);
                if text.trim().is_empty() {
                    return Err("the refusal has no reason".into());
                }
                offered(offers)
            }
        }
    }
}

fn offered(offers: &mut [Button]) -> Result<(), String> {
    if offers.len() > limits::BUTTONS {
        return Err(format!("it has more than {} offers", limits::BUTTONS));
    }
    offers.iter_mut().try_for_each(Button::admit)
}

/// The build is done: starts the app, and follows it until it ends. A program
/// that has started again since it readied the run finds all it needs here.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct StartRun {
    pub run: u64,
    /// The one of [`ReadyRun`].
    pub config: Map<String, Value>,
    #[serde(serialize_with = "path")]
    pub folder: PathBuf,
    /// The one of [`ReadyRun`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    /// [`Debug`](RunMode::Debug): the app waits for its debugger, which the
    /// program asks for with [`ConnectDebugger`].
    pub mode: RunMode,
}

/// The developer ends a run, or ADiva does: another one takes its place, the
/// build failed, the folder is closed. A run that was started is over with
/// [`RunEnded`]; of one that was only readied nothing more is said.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct StopRun {
    pub run: u64,
    /// The app ends too. Else it is left to itself, unless it still waits for
    /// a debugger: such an app would wait for ever.
    pub end: bool,
}

/// The program ended while this run was under way, and has started again. For
/// the developer the run is over, but its app may still be there: the program
/// leaves it alone, and keeps agents off what it runs on. Once the app is gone
/// it says [`RunEnded`], which the developer does not see; until then each new
/// start of the program hears of the run.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct LeftRun {
    /// As it was started.
    pub start: StartRun,
}

/// How far a run is, for the run toolbar: `Installing Shop on Pixel 7`. It may
/// also be said while the run is readied.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct RunState {
    pub run: u64,
    pub text: String,
}

/// A run is over, whoever ended it. It is said once for each that was started.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct RunEnded {
    pub run: u64,
    /// What went wrong. None when the app ended by itself or was stopped.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// What helps, as in [`RefusedRun`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub offers: Vec<Button>,
}

impl RunState {
    pub(super) fn admit(&mut self) -> Result<(), String> {
        text::one_line(&mut self.text);
        if self.text.trim().is_empty() {
            return Err("the state of the run says nothing".into());
        }
        Ok(())
    }
}

impl RunEnded {
    pub(super) fn admit(&mut self) -> Result<(), String> {
        self.text.iter_mut().for_each(text::notice);
        self.text.take_if(|text| text.trim().is_empty());
        if self.text.is_none() && !self.offers.is_empty() {
            return Err("it offers something and does not say what went wrong".into());
        }
        offered(&mut self.offers)
    }
}

/// Asks for ADiva's debugger, the `engine` of the run type, at the other end
/// of a stream that the program has opened. Answered once the debugger has the
/// app, and refused when it does not get it: an app that waits is to be ended
/// then. The session goes on until [`DebugEnded`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct ConnectDebugger {
    /// The run that the app is of, whether it waits for the debugger or runs
    /// already.
    pub run: u64,
    pub stream: u64,
    /// The app does nothing before the debugger lets it.
    #[serde(default)]
    pub starts_waiting: bool,
    #[serde(default)]
    pub words: DebuggerWords,
}

/// What the developer reads when the debugger does not get the app. ADiva says
/// it in its own words where one is missing.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct DebuggerWords {
    /// The app does not answer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub no_answer: Option<String>,
    /// Another debugger has it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub held: Option<String>,
}

impl Admit for ConnectDebugger {
    fn admit(&mut self) -> Result<(), String> {
        for words in [&mut self.words.no_answer, &mut self.words.held] {
            words.iter_mut().for_each(text::one_line);
            words.take_if(|words| words.trim().is_empty());
        }
        Ok(())
    }
}

/// The debugger has the app.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct DebugSession {
    /// ADiva's number for the session.
    pub session: u64,
}

impl Admit for DebugSession {}

/// The debugger has left the app, which may run on. When its run is to end
/// too, [`StopRun`] says so.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct DebugEnded {
    pub run: u64,
    pub session: u64,
}
