//! What a run configuration can run on: devices, boards, hosts. ADiva shows
//! one chooser for them in the run toolbar.

use serde::{Deserialize, Serialize};

use super::{Admit, Caller};
use crate::view::{self, Button};
use crate::{limits, text};

/// Whether the chooser is there, so that the targets are to be kept current.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct WatchTargets {
    pub on: bool,
}

/// The developer chose a target. ADiva keeps the choice with the project, and
/// says it again when the project is opened. After a [`Project`](super::Project)
/// of another folder nothing is chosen until it does.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct ChooseTarget {
    pub id: String,
}

/// The developer takes a target back from the agent that uses it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct TakeBackTarget {
    pub id: String,
}

/// The targets there are, for all run types of the extension that have any.
/// They take the place of those named before.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct SetTargets {
    pub targets: Vec<Target>,
    /// Why there is none, or that they are being looked for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// More entries of the chooser's menu. One without
    /// [`does`](Button::does) runs the command of the extension that has its
    /// id.
    #[serde(default)]
    pub extra: Vec<Button>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Target {
    /// It names the same one after a restart too.
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// What it is or does now, beside its name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// Why nothing can be run on it now. It can be chosen even so.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disabled: Option<String>,
    /// The agent that uses it. ADiva says who that is, and lets the developer
    /// see its task and take the target back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub used_by: Option<Caller>,
}

impl Admit for SetTargets {
    fn admit(&mut self) -> Result<(), String> {
        for (what, count, most) in [
            ("targets", self.targets.len(), limits::TARGETS),
            ("more entries", self.extra.len(), limits::TARGET_EXTRAS),
        ] {
            if count > most {
                return Err(format!("it has more than {most} {what}"));
            }
        }
        let mut ids = std::collections::HashSet::new();
        for target in &mut self.targets {
            view::id(&target.id)?;
            if !ids.insert(&target.id) {
                return Err(format!("two targets have the id `{}`", target.id));
            }
            view::named("target", &target.id, &mut target.name)?;
            for text in [&mut target.icon, &mut target.detail, &mut target.disabled] {
                text.iter_mut().for_each(text::one_line);
            }
            if let Some(caller) = &mut target.used_by {
                caller.admit()?;
            }
        }
        self.note.iter_mut().for_each(text::one_line);
        self.extra.iter_mut().try_for_each(Button::admit)
    }
}
