//! The toolchains of the extension's manifest, and those that ADiva itself
//! brings. ADiva downloads and checks them and records the licences; a
//! program finds them and says when it uses one.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use super::{Admit, path};
use crate::view;
use crate::{limits, text};

/// Asks where a toolchain is on this computer.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct FindToolchain {
    pub id: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct FoundToolchain {
    /// Those that ADiva installed, the newest first.
    #[serde(default)]
    pub installed: Vec<InstalledToolchain>,
    /// Those that were here already, in the order in which `detect` in the
    /// manifest names the places.
    #[serde(default)]
    pub detected: Vec<DetectedToolchain>,
    /// What ADiva would install; none where there is nothing for this
    /// computer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offered: Option<OfferedToolchain>,
    /// Where ADiva keeps its toolchains.
    #[serde(serialize_with = "path")]
    pub folder: PathBuf,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct InstalledToolchain {
    pub version: String,
    #[serde(serialize_with = "path")]
    pub dir: PathBuf,
    /// The programs that finish its set-up have run. Until then it is only
    /// unpacked.
    pub ready: bool,
    /// When the developer accepted its licence, as `2026-12-27T09:30:00Z`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accepted_at: Option<String>,
    /// What its set-up printed last, when that failed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub said: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct DetectedToolchain {
    #[serde(serialize_with = "path")]
    pub dir: PathBuf,
    pub from: DetectedFrom,
    /// Its version, where ADiva can tell.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
}

/// How a toolchain was found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum DetectedFrom {
    /// This variable of the environment names it.
    Variable(String),
    /// It is where it usually is.
    UsualPlace,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct OfferedToolchain {
    pub version: String,
    /// The download, in bytes.
    pub size: u64,
    /// The address of its licence.
    pub licence: String,
    /// The licence has to be accepted before it is downloaded.
    pub must_accept: bool,
}

impl Admit for FoundToolchain {}

/// Installs a toolchain, or finishes its set-up. ADiva asks for the licence
/// when that was not accepted yet. How far it is comes as
/// [`ToolchainProgress`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct InstallToolchain {
    pub id: String,
}

impl Admit for InstalledToolchain {}

/// How far an installation is that the program asked for.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct ToolchainProgress {
    pub id: String,
    /// What is done now, in the language of the interface.
    pub doing: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub percent: Option<u8>,
}

/// A toolchain was installed or taken out, by whomever.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct ToolchainChanged {
    pub id: String,
}

/// A toolchain that ADiva installed is in use, or no longer: ADiva does not
/// take one out that is. It ends with the program.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct UseToolchain {
    pub id: String,
    /// All versions when it is left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// What uses it, for the developer; none when nothing does any more.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
}

impl Admit for UseToolchain {
    fn admit(&mut self) -> Result<(), String> {
        view::id(&self.id)?;
        self.version.iter().try_for_each(|version| view::id(version))?;
        self.why.iter_mut().for_each(text::one_line);
        Ok(())
    }
}

/// Keeps every other ADiva, and other programs of this one, from changing a
/// toolchain. Answered once it is held, until [`UnlockToolchain`] or the end
/// of the program.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct LockToolchain {
    pub id: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct UnlockToolchain {
    pub id: String,
}

/// Asks the developer to accept a licence. ADiva shows it, and keeps when it
/// was accepted; for a toolchain of that id nothing is asked again.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct AskLicence {
    /// What the licence is of: a toolchain, or a name of the extension's own.
    pub id: String,
    pub title: String,
    /// What it covers.
    #[serde(default)]
    pub text: String,
    /// Where its text is, for a licence that the manifest does not name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct LicenceAnswer {
    /// When it was accepted, now or before, as `2026-12-27T09:30:00Z`; none
    /// when it was not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accepted_at: Option<String>,
}

impl Admit for LicenceAnswer {}

impl Admit for AskLicence {
    fn admit(&mut self) -> Result<(), String> {
        view::id(&self.id)?;
        if self.url.as_deref().is_some_and(|url| !view::is_web_address(url)) {
            return Err(format!("the address of licence `{}` is not http or https", self.id));
        }
        super::titled(&mut self.title, &mut self.text)
    }
}

/// Asks for the open project as ADiva read it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct AskModel {}

/// The parts of the open project; none when no folder is open or it is not
/// trusted.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Model {
    #[serde(default)]
    pub modules: Vec<Module>,
}

impl Admit for Model {}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Module {
    /// The package's or the project's name; `:app` for one of Gradle.
    pub name: String,
    /// The build system: `cargo`, `gradle`.
    pub kind: String,
    #[serde(serialize_with = "path")]
    pub folder: PathBuf,
    /// The configurations or variants that it builds: `debug`, `release`.
    #[serde(default)]
    pub variants: Vec<String>,
    /// The folders with its source files.
    #[serde(default, serialize_with = "super::paths")]
    pub sources: Vec<PathBuf>,
    #[serde(default)]
    pub targets: Vec<ModuleTarget>,
}

/// Something that a module builds.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct ModuleTarget {
    pub name: String,
    /// `bin`, `lib`, `test`, `android-app`; the names of `build_targets` in
    /// the manifest.
    pub kind: String,
    /// What a build writes for it, where that is known.
    #[serde(default, serialize_with = "super::paths")]
    pub outputs: Vec<PathBuf>,
}

/// Asks the developer where a file of this name goes, and answers with the
/// path. ADiva writes nothing.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct SaveFile {
    pub name: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct SavedFile {
    /// None when the developer did not want it.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "super::optional_path"
    )]
    pub path: Option<PathBuf>,
}

impl Admit for SavedFile {}

impl Admit for SaveFile {
    fn admit(&mut self) -> Result<(), String> {
        let is_name = !self.name.is_empty()
            && self.name.chars().count() <= limits::ID
            && !matches!(&*self.name, "." | "..")
            && !self.name.chars().any(|c| "/\\:*?\"<>|".contains(c) || text::is_hidden(c));
        if is_name { Ok(()) } else { Err("it is not the name of a file".into()) }
    }
}

macro_rules! names_a_toolchain {
    ($($of:ty)*) => {
        $(impl Admit for $of {
            fn admit(&mut self) -> Result<(), String> {
                view::id(&self.id)
            }
        })*
    };
}

names_a_toolchain!(FindToolchain InstallToolchain LockToolchain UnlockToolchain);

impl Admit for AskModel {}
