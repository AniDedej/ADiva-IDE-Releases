//! Agents: the tools they call in a program, the connections of what they
//! start, and the questions to the developer about them.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{Admit, path};
use crate::view;
use crate::{limits, text};

/// Who calls a tool or connects to a guard. What one of them holds is not
/// another's.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum Caller {
    /// An agent that works on a task, by the id of its run.
    Run(String),
    Orchestrator,
}

impl Admit for Caller {
    fn admit(&mut self) -> Result<(), String> {
        match self {
            Self::Run(run) => view::id(run),
            Self::Orchestrator => Ok(()),
        }
    }
}

/// Asks what a call of a tool would do, before it does anything. ADiva waits
/// for ten seconds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct PlanTool {
    pub caller: Caller,
    /// The caller in words for a model: `the task "Fix login"`.
    #[serde(default)]
    pub who: String,
    /// The tool, by its name in the manifest.
    pub tool: String,
    /// What the tool is called with. Before an app is debugged it is the run
    /// configuration, whose `adapter` is the run type.
    pub input: Value,
    /// The folder that the caller works in: the project, or a copy of it.
    #[serde(serialize_with = "path")]
    pub folder: PathBuf,
}

/// What a call would do. ADiva asks the developer where that is needed; a
/// plan that says nothing about it is always asked about.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Plan {
    /// It changes nothing. That counts only where the manifest names the call
    /// under `looks` too.
    #[serde(default)]
    pub looks: bool,
    /// What it is done on. A yes of the developer's is for this caller and
    /// this one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on: Option<Resource>,
    #[serde(default)]
    pub ask: Need,
    /// What it does, in one line for the developer.
    pub title: String,
}

/// Something that one caller at a time uses.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Resource {
    /// It names the same one each time.
    pub key: String,
    /// What the developer calls it.
    pub name: String,
}

/// Whether the developer is asked before a call.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", from = "String")]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema), schemars(!from))]
pub enum Need {
    /// The developer agreed to this caller and this resource before. ADiva
    /// knows whether that is so.
    Nothing,
    /// As the level of the agent's permissions says.
    AsTheModeSays,
    #[default]
    Always,
}

impl From<String> for Need {
    /// A need that this version does not know is the strictest.
    fn from(name: String) -> Self {
        match &*name {
            "nothing" => Self::Nothing,
            "as_the_mode_says" => Self::AsTheModeSays,
            _ => Self::Always,
        }
    }
}

impl Admit for Plan {
    fn admit(&mut self) -> Result<(), String> {
        if let Some(on) = &mut self.on {
            view::id(&on.key)?;
            view::named("resource", &on.key, &mut on.name)?;
        }
        text::one_line(&mut self.title);
        if self.title.trim().is_empty() {
            return Err("the plan has no title".into());
        }
        Ok(())
    }
}

/// Does what was planned, on the resource of the plan and no other. When it
/// takes longer than `wait_ms` it goes on, the answer says so, and the same
/// call joins it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct CallTool {
    pub caller: Caller,
    #[serde(default)]
    pub who: String,
    pub tool: String,
    #[serde(serialize_with = "path")]
    pub folder: PathBuf,
    pub plan: Plan,
    pub input: Value,
    pub wait_ms: u64,
}

/// What an agent reads.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct ToolAnswer {
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picture: Option<Image>,
    /// It is not done yet: the same call again waits for it.
    #[serde(default)]
    pub goes_on: bool,
}

/// A picture for a model.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Image {
    /// `image/jpeg` or `image/png`.
    pub media_type: String,
    /// The file in base64, at most 1 MB before that.
    pub data: String,
}

impl Admit for ToolAnswer {
    fn admit(&mut self) -> Result<(), String> {
        let Some(picture) = &self.picture else { return Ok(()) };
        if !matches!(&*picture.media_type, "image/jpeg" | "image/png") {
            return Err("its picture is no JPEG and no PNG".into());
        }
        if picture.data.len() > limits::IMAGE.div_ceil(3) * 4 {
            return Err(format!("its picture is larger than {} KB", limits::IMAGE / 1024));
        }
        let is_base64 = |byte: u8| byte.is_ascii_alphanumeric() || b"+/=".contains(&byte);
        if picture.data.is_empty() || !picture.data.bytes().all(is_base64) {
            return Err("its picture is not in base64".into());
        }
        Ok(())
    }
}

/// Starts an app under a debugger, for an agent. The program opens a stream
/// to the app and names it in the answer; ADiva's debugger speaks over it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct DebugTool {
    pub caller: Caller,
    #[serde(default)]
    pub who: String,
    pub tool: String,
    #[serde(serialize_with = "path")]
    pub folder: PathBuf,
    pub plan: Plan,
    /// What the agent asks for, in the form of a run configuration.
    pub config: Value,
}

/// An app that waits for the debugger at the other end of a stream. When the
/// stream is closed the app ends.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Debugged {
    pub text: String,
    pub stream: u64,
}

impl Admit for Debugged {}

/// A process of a caller's connected to a guard's address. The bytes of the
/// connection are those of the stream, which ADiva has opened. Refused, or not
/// answered in ten seconds, the connection is closed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct GuardConnection {
    pub caller: Caller,
    /// The guard, by its id in the manifest.
    pub guard: String,
    pub stream: u64,
    /// The ports of this computer that lead to a guard, all there are: nothing
    /// that is let through may lead back to one.
    pub ports: Vec<u16>,
}

/// An agent has ended, or its task was closed: what it held is free. It may
/// come more than once.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct CallerEnded {
    pub caller: Caller,
}

/// Asks the developer something about a caller, whom ADiva names in the
/// question. Answered with no when nobody answers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct AskAboutCaller {
    pub caller: Caller,
    pub title: String,
    #[serde(default)]
    pub text: String,
}

impl Admit for AskAboutCaller {
    fn admit(&mut self) -> Result<(), String> {
        self.caller.admit()?;
        super::titled(&mut self.title, &mut self.text)
    }
}
