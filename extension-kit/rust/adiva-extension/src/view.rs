//! What a window shows: a tree that ADiva draws. The program sends the whole
//! tree each time something in it changes; what the developer does in it comes
//! back as a [`ViewEvent`](crate::ViewEvent).

use std::collections::HashSet;
use std::fmt;

use serde::de::{IgnoredAny, MapAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

use crate::messages::{Admit as _, Caller};
use crate::{limits, text};

/// A part of a tree. In JSON it is an object with one key, the name of the
/// part: `{"column": [{"text": {"text": "Hello"}}]}`.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum Node {
    /// Parts below each other.
    Column(Vec<Node>),
    /// Parts beside each other. What finds no place goes to the next line.
    Row(Vec<Node>),
    /// Parts below each other, under a title.
    Group(Group),
    Text(Text),
    Button(Button),
    Menu(Menu),
    Field(Field),
    List(List),
    /// What is done one after the other, and how far it is.
    Steps(Vec<Step>),
    Empty(Empty),
    Log(Log),
    Screen(Screen),
    /// A part that this version does not know, by its name. Where such a part
    /// has a `fallback`, a part of its own, that one is read in its place.
    #[cfg_attr(feature = "schema", schemars(skip))]
    Unknown(String),
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Text {
    pub text: String,
    #[serde(default)]
    pub style: Style,
}

/// How a text is written. ADiva's theme has the colours.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", from = "String")]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema), schemars(!from))]
pub enum Style {
    #[default]
    Normal,
    Quiet,
    Strong,
    Code,
    Good,
    Warning,
    Error,
}

impl From<String> for Style {
    /// A style that this version does not know is a normal one.
    fn from(name: String) -> Self {
        match &*name {
            "quiet" => Self::Quiet,
            "strong" => Self::Strong,
            "code" => Self::Code,
            "good" => Self::Good,
            "warning" => Self::Warning,
            "error" => Self::Error,
            _ => Self::Normal,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Button {
    pub id: String,
    /// What it does. A screen reader reads it, so it is there on a button
    /// that shows only its icon too.
    pub label: String,
    /// One of ADiva's icons, or an `.svg` file of the extension.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    #[serde(default)]
    pub kind: ButtonKind,
    /// Why it cannot be pressed now, which its tooltip says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disabled: Option<String>,
    /// What ADiva does when it is pressed, instead of telling the program.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub does: Option<HostAction>,
    /// Where the button runs a command of the extension, in a notice, the
    /// chooser of targets or an offer of a run: what the command gets as its
    /// [`args`](crate::Command::args).
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub args: Box<Value>,
    /// Agents may press it too, where the manifest says that they use the
    /// view. Never one with [`does`](Self::does).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub for_agents: bool,
    /// It is the one that is on: the tab that is shown, say.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub selected: bool,
    /// The program hears when it goes down and when it is let go, not that it
    /// was pressed: a key of a device that may be held.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub held: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", from = "String")]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema), schemars(!from))]
pub enum ButtonKind {
    #[default]
    Normal,
    /// The one that does what the window is for.
    Main,
    /// What it does cannot be taken back.
    Danger,
    /// Without a frame, for a row of tools.
    Quiet,
    /// As a quiet one, with its icon alone; the label is the tooltip.
    Icon,
}

impl From<String> for ButtonKind {
    /// A kind that this version does not know is a normal one.
    fn from(name: String) -> Self {
        match &*name {
            "main" => Self::Main,
            "danger" => Self::Danger,
            "quiet" => Self::Quiet,
            "icon" => Self::Icon,
            _ => Self::Normal,
        }
    }
}

/// What ADiva does itself, and only when the developer presses the button.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum HostAction {
    /// Opens an `http` or `https` address in the browser.
    OpenUrl(String),
    /// Shows a file or a folder in the system's file manager.
    ShowInFolder(String),
    /// Opens the settings at one of the extension's.
    OpenSettings(String),
    /// Shows a window of the extension.
    ShowView(String),
    /// Copies a text.
    Copy(String),
    /// Copies the picture in this file.
    CopyPicture(String),
    /// Opens a file in the editor.
    OpenFile(String),
    /// Shows a toolchain of the manifest in the settings, where the developer
    /// installs it or takes it out.
    ShowToolchain(String),
    /// Shows the task of the agent, or the orchestrator.
    ShowCaller(Caller),
    /// Opens a run configuration by its name, where the developer changes it.
    OpenConfiguration(String),
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Group {
    pub title: String,
    /// More about it, below the title.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
    pub children: Vec<Node>,
}

/// Something to fill in. While the developer types ADiva keeps the text, the
/// cursor and the keyboard; a value that the program sends meanwhile waits.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Field {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub kind: FieldKind,
    /// A text, a number or `null`, `true` or `false`; of a choice the id of
    /// the item, or `null`.
    #[serde(default)]
    pub value: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
    /// What is wrong with the value.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// Why it cannot be changed now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disabled: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum FieldKind {
    #[default]
    Text,
    Number {
        #[serde(skip_serializing_if = "Option::is_none")]
        min: Option<f64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        max: Option<f64>,
    },
    Switch,
    /// One of these, in a list that opens.
    Choice(Vec<Item>),
    /// One of these, all of them seen.
    Radio(Vec<Item>),
    Folder,
    File,
}

impl<'de> Deserialize<'de> for FieldKind {
    /// A kind that this version does not know is a text.
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(rename_all = "snake_case")]
        enum Known {
            Text,
            Number { min: Option<f64>, max: Option<f64> },
            Switch,
            Choice(Vec<Item>),
            Radio(Vec<Item>),
            Folder,
            File,
        }
        let read = Value::deserialize(from)?;
        let name = match &read {
            Value::String(name) => Some(name),
            Value::Object(kind) => kind.keys().next(),
            _ => None,
        };
        let is_known = name.is_some_and(|name| {
            matches!(&**name, "text" | "number" | "switch" | "choice" | "radio" | "folder" | "file")
        });
        if !is_known {
            return Ok(Self::Text);
        }
        Ok(match serde_json::from_value(read).map_err(serde::de::Error::custom)? {
            Known::Text => Self::Text,
            Known::Number { min, max } => Self::Number { min, max },
            Known::Switch => Self::Switch,
            Known::Choice(items) => Self::Choice(items),
            Known::Radio(items) => Self::Radio(items),
            Known::Folder => Self::Folder,
            Known::File => Self::File,
        })
    }
}

/// Something to choose in a [`Field`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Item {
    pub id: String,
    pub label: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct List {
    pub id: String,
    pub rows: Vec<ListRow>,
    /// The row that is selected. Where this is left out, none can be.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selected: Option<String>,
    /// What stands there when it has no rows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub empty: Option<Box<Node>>,
}

/// Where a list is narrow, the buttons of its rows go into their menus.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct ListRow {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// How it is now, and the style of these words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<(String, Style)>,
    /// What needs the developer: that its files are gone, say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warning: Option<String>,
    /// Their ids are the row's own.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub buttons: Vec<Button>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub menu: Vec<MenuItem>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Step {
    pub title: String,
    #[serde(default)]
    pub state: StepState,
    /// How large it is, in bytes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<u64>,
    /// The size is a guess.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub about: bool,
    /// How far it is while it runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub percent: Option<u8>,
    /// What it does now, or why it failed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", from = "String")]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema), schemars(!from))]
pub enum StepState {
    #[default]
    Waiting,
    Running,
    Done,
    Failed,
}

impl From<String> for StepState {
    /// A state that this version does not know is that of a step that waits.
    fn from(name: String) -> Self {
        match &*name {
            "running" => Self::Running,
            "done" => Self::Done,
            "failed" => Self::Failed,
            _ => Self::Waiting,
        }
    }
}

/// The screen of a device: its picture as large as there is room, touched
/// with the mouse and typed on with the keyboard. The pictures come over the
/// stream that [`OpenScreen`](crate::OpenScreen) names, and what is done on it
/// goes to the program as [`ScreenInput`](crate::ScreenInput).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Screen {
    pub id: String,
    /// What the device is called.
    pub label: String,
    /// The display's own size with the device upright. Nothing can be done on
    /// the screen while it is not known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<(u32, u32)>,
    /// Above the picture, with ADiva's button that gives the device the
    /// keyboard.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub buttons: Vec<Button>,
    /// What stands over the picture while the device cannot be used: that it
    /// starts, that the connection broke off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub over: Option<Box<Node>>,
    /// The agent that uses the device. ADiva says who that is, and lets the
    /// developer see its task and take the device back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub used_by: Option<Caller>,
}

/// A button that opens a list to choose from.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Menu {
    pub id: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    pub items: Vec<MenuItem>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct MenuItem {
    pub id: String,
    pub label: String,
    /// It is the one that was chosen.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub checked: bool,
    /// Why it cannot be chosen now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disabled: Option<String>,
}

/// What stands in place of what is not there yet, and how to get it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Empty {
    pub icon: String,
    pub title: String,
    #[serde(default)]
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub button: Option<Button>,
}

/// A log. The rows come with [`AppendLog`](crate::AppendLog); ADiva keeps
/// them, searches them and copies them.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Log {
    pub id: String,
    /// Whether the developer can choose the level from which rows are shown.
    #[serde(default)]
    pub levels: bool,
    /// A switch that shows only the groups named with
    /// [`MarkLog`](crate::MarkLog).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub only: Option<Only>,
    #[serde(default)]
    pub links: Links,
    /// How many rows ADiva keeps, the latest: 20,000 when this is left out,
    /// and never fewer than 100 or more than 200,000.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keep: Option<u32>,
}

/// The switch of a [`Log`] that leaves out the other groups.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Only {
    pub label: String,
    /// What it leaves out, for its tooltip.
    pub hint: String,
}

/// What in the rows of a log leads into the project.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", from = "String")]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema), schemars(!from))]
pub enum Links {
    #[default]
    None,
    /// The frames of a stack trace of Java or Kotlin.
    Jvm,
}

impl From<String> for Links {
    /// Links that this version does not know are none.
    fn from(name: String) -> Self {
        if name == "jvm" { Self::Jvm } else { Self::None }
    }
}

impl Node {
    /// A text in the normal style.
    pub fn text(text: impl Into<String>) -> Self {
        Self::styled(text, Style::Normal)
    }

    pub fn styled(text: impl Into<String>, style: Style) -> Self {
        Self::Text(Text { text: text.into(), style })
    }

    /// The parts right below this one.
    fn children(&self) -> &[Node] {
        match self {
            Self::Column(parts) | Self::Row(parts) => parts,
            Self::Group(group) => &group.children,
            Self::List(List { empty: Some(part), .. })
            | Self::Screen(Screen { over: Some(part), .. }) => std::slice::from_ref(part),
            _ => &[],
        }
    }

    /// This part and all below it, from top to bottom.
    pub fn parts(&self) -> impl Iterator<Item = &Node> {
        let mut left = vec![self];
        std::iter::from_fn(move || {
            let node = left.pop()?;
            left.extend(node.children().iter().rev());
            Some(node)
        })
    }

    /// The button with this id. Those in the rows of a list are the rows'
    /// own.
    pub fn button(&self, id: &str) -> Option<&Button> {
        let mut buttons = self.parts().flat_map(|part| match part {
            Self::Button(button) => std::slice::from_ref(button),
            Self::Empty(Empty { button: Some(button), .. }) => std::slice::from_ref(button),
            Self::Screen(screen) => &screen.buttons,
            _ => &[],
        });
        buttons.find(|button| button.id == id)
    }

    /// The field with this id.
    pub fn field(&self, id: &str) -> Option<&Field> {
        self.fields().find(|field| field.id == id)
    }

    /// All fields, from top to bottom.
    pub fn fields(&self) -> impl Iterator<Item = &Field> {
        self.parts().filter_map(|part| match part {
            Self::Field(field) => Some(field),
            _ => None,
        })
    }

    /// The list with this id.
    pub fn list(&self, id: &str) -> Option<&List> {
        self.parts().find_map(|part| match part {
            Self::List(list) if list.id == id => Some(list),
            _ => None,
        })
    }

    /// The screen with this id.
    pub fn screen(&self, id: &str) -> Option<&Screen> {
        self.parts().find_map(|part| match part {
            Self::Screen(screen) if screen.id == id => Some(screen),
            _ => None,
        })
    }

    /// The menu with this id.
    pub fn menu(&self, id: &str) -> Option<&Menu> {
        self.parts().find_map(|part| match part {
            Self::Menu(menu) if menu.id == id => Some(menu),
            _ => None,
        })
    }

    /// Makes a tree what ADiva draws: texts lose what is not shown and are
    /// cut where they are too long. Says why a tree is refused.
    pub(crate) fn admit(&mut self) -> Result<(), String> {
        let mut admitted = Admitted::default();
        admitted.node(self, 1)
    }
}

/// What was seen of a tree so far.
#[derive(Default)]
struct Admitted {
    count: usize,
    logs: usize,
    screens: usize,
    ids: HashSet<String>,
}

impl Admitted {
    fn node(&mut self, node: &mut Node, depth: usize) -> Result<(), String> {
        if depth > limits::DEPTH {
            return Err(format!("it is more than {} parts deep", limits::DEPTH));
        }
        self.count(1)?;
        match node {
            Node::Column(parts) | Node::Row(parts) => {
                return parts.iter_mut().try_for_each(|part| self.node(part, depth + 1));
            }
            Node::Group(group) => {
                text::one_line(&mut group.title);
                group.hint.iter_mut().for_each(text::lines);
                return group.children.iter_mut().try_for_each(|part| self.node(part, depth + 1));
            }
            Node::Text(part) => text::lines(&mut part.text),
            Node::Button(button) => self.button(button)?,
            Node::Field(field) => {
                self.id(&field.id)?;
                self.count(field.admit()?)?;
            }
            Node::List(list) => {
                self.id(&list.id)?;
                self.rows(list)?;
                if let Some(part) = &mut list.empty {
                    self.node(part, depth + 1)?;
                }
            }
            Node::Steps(steps) => {
                self.count(steps.len())?;
                for step in steps {
                    text::one_line(&mut step.title);
                    step.detail.iter_mut().for_each(text::lines);
                    step.percent = step.percent.map(|percent| percent.min(100));
                }
            }
            Node::Screen(screen) => {
                self.id(&screen.id)?;
                named("screen", &screen.id, &mut screen.label)?;
                self.screens += 1;
                if self.screens > limits::SCREENS {
                    return Err(format!("it has more than {} screens", limits::SCREENS));
                }
                self.count(screen.buttons.len())?;
                screen.buttons.iter_mut().try_for_each(|button| self.button(button))?;
                if let Some(caller) = &mut screen.used_by {
                    caller.admit()?;
                }
                if let Some(part) = &mut screen.over {
                    self.node(part, depth + 1)?;
                }
            }
            Node::Menu(menu) => {
                self.id(&menu.id)?;
                named("menu", &menu.id, &mut menu.label)?;
                menu.icon.iter_mut().for_each(text::one_line);
                self.items(&format!("menu `{}`", menu.id), &mut menu.items)?;
            }
            Node::Empty(empty) => {
                text::one_line(&mut empty.icon);
                text::one_line(&mut empty.title);
                text::lines(&mut empty.text);
                if let Some(button) = &mut empty.button {
                    self.button(button)?;
                }
            }
            Node::Log(log) => {
                self.id(&log.id)?;
                self.logs += 1;
                if self.logs > limits::LOGS {
                    return Err(format!("it has more than {} logs", limits::LOGS));
                }
                if let Some(only) = &mut log.only {
                    named("switch of log", &log.id, &mut only.label)?;
                    text::one_line(&mut only.hint);
                }
            }
            Node::Unknown(name) => text::one_line(name),
        }
        Ok(())
    }

    fn count(&mut self, more: usize) -> Result<(), String> {
        self.count += more;
        if self.count > limits::NODES {
            return Err(format!("it has more than {} parts", limits::NODES));
        }
        Ok(())
    }

    /// An id that a [`ViewEvent`](crate::ViewEvent) names is there once.
    fn id(&mut self, name: &str) -> Result<(), String> {
        id(name)?;
        if !self.ids.insert(name.to_owned()) {
            return Err(format!("two parts have the id `{name}`"));
        }
        Ok(())
    }

    fn button(&mut self, button: &mut Button) -> Result<(), String> {
        self.id(&button.id)?;
        button.admit()
    }

    /// The items of the menu that `of` names.
    fn items(&mut self, of: &str, items: &mut [MenuItem]) -> Result<(), String> {
        self.count(items.len())?;
        let mut ids = HashSet::new();
        for item in items {
            id(&item.id)?;
            if !ids.insert(&item.id) {
                return Err(format!("{of} has two items `{}`", item.id));
            }
            named("menu item", &item.id, &mut item.label)?;
            item.disabled.iter_mut().for_each(text::one_line);
        }
        Ok(())
    }

    fn rows(&mut self, list: &mut List) -> Result<(), String> {
        self.count(list.rows.len())?;
        let mut rows = HashSet::new();
        for row in &mut list.rows {
            id(&row.id)?;
            if !rows.insert(&row.id) {
                return Err(format!("list `{}` has two rows `{}`", list.id, row.id));
            }
            named("row", &row.id, &mut row.title)?;
            for text in [&mut row.icon, &mut row.detail, &mut row.warning] {
                text.iter_mut().for_each(text::one_line);
            }
            if let Some((state, _)) = &mut row.state {
                text::one_line(state);
            }
            self.count(row.buttons.len())?;
            let mut buttons = HashSet::new();
            for button in &mut row.buttons {
                button.admit()?;
                if !buttons.insert(&button.id) {
                    return Err(format!("row `{}` has two buttons `{}`", row.id, button.id));
                }
            }
            self.items(&format!("row `{}`", row.id), &mut row.menu)?;
        }
        list.selected.iter().try_for_each(|selected| id(selected))
    }
}

impl Field {
    /// Says how many items it has.
    fn admit(&mut self) -> Result<usize, String> {
        named("field", &self.id, &mut self.label)?;
        for text in [&mut self.hint, &mut self.error, &mut self.disabled] {
            text.iter_mut().for_each(text::lines);
        }
        let mut items: &mut [Item] = &mut [];
        let fits = match &mut self.kind {
            FieldKind::Text | FieldKind::Folder | FieldKind::File => {
                self.value.is_null() || self.value.is_string()
            }
            FieldKind::Number { .. } => self.value.is_null() || self.value.is_number(),
            FieldKind::Switch => self.value.is_null() || self.value.is_boolean(),
            FieldKind::Choice(choices) | FieldKind::Radio(choices) => {
                items = choices;
                let value = self.value.as_str();
                self.value.is_null() || value.is_some_and(|id| items.iter().any(|i| i.id == id))
            }
        };
        if !fits {
            return Err(format!("field `{}` cannot hold its value", self.id));
        }
        let mut ids = HashSet::new();
        for item in items.iter_mut() {
            id(&item.id)?;
            named("item", &item.id, &mut item.label)?;
            if !ids.insert(&item.id) {
                return Err(format!("field `{}` has two items `{}`", self.id, item.id));
            }
        }
        if let Value::String(value) = &mut self.value {
            text::lines(value);
        }
        Ok(ids.len())
    }
}

impl Button {
    pub(crate) fn admit(&mut self) -> Result<(), String> {
        id(&self.id)?;
        named("button", &self.id, &mut self.label)?;
        self.icon.iter_mut().for_each(text::one_line);
        self.disabled.iter_mut().for_each(text::one_line);
        if self.for_agents && self.does.is_some() {
            return Err(format!("button `{}` is for agents, and ADiva does what it does", self.id));
        }
        match &mut self.does {
            Some(HostAction::OpenUrl(address)) if !is_web_address(address) => {
                Err(format!("button `{}` opens an address that is not http or https", self.id))
            }
            Some(HostAction::Copy(copied)) => {
                text::lines(copied);
                Ok(())
            }
            Some(HostAction::ShowCaller(caller)) => caller.admit(),
            _ => Ok(()),
        }
    }
}

/// Whether `name` can name a part, a log or a key of the state.
pub(crate) fn id(name: &str) -> Result<(), String> {
    if name.is_empty() {
        return Err("an id is empty".into());
    }
    if name.chars().count() > limits::ID || name.chars().any(text::is_hidden) {
        let start: String = name.chars().filter(|c| !text::is_hidden(*c)).take(40).collect();
        return Err(format!("the id `{start}…` is too long or holds characters that nobody sees"));
    }
    Ok(())
}

pub(crate) fn named(what: &str, id: &str, label: &mut String) -> Result<(), String> {
    text::one_line(label);
    if label.trim().is_empty() {
        return Err(format!("{what} `{id}` has no label"));
    }
    Ok(())
}

/// An address of the web as a browser takes it, which the tooltip shows as it
/// is: other letters than ASCII's are written `%C3%A9` or `xn--…` in one.
pub(crate) fn is_web_address(address: &str) -> bool {
    let after = |scheme: &str| {
        let start = address.get(..scheme.len())?;
        start.eq_ignore_ascii_case(scheme).then(|| &address[scheme.len()..])
    };
    let rest = after("https://").or_else(|| after("http://"));
    rest.is_some_and(|rest| !rest.is_empty() && !rest.starts_with('/'))
        && address.len() <= limits::LINE
        && address.chars().all(|c| c.is_ascii_graphic())
}

impl<'de> Deserialize<'de> for Node {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        from.deserialize_map(NodeVisitor)
    }
}

struct NodeVisitor;

impl<'de> Visitor<'de> for NodeVisitor {
    type Value = Node;

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("a part of a tree: an object with the part's name as its one key")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Node, A::Error> {
        let Some(name) = map.next_key::<String>()? else {
            return Err(serde::de::Error::custom("a part of the tree has no name"));
        };
        let node = match &*name {
            "column" => Node::Column(map.next_value()?),
            "row" => Node::Row(map.next_value()?),
            "group" => Node::Group(map.next_value()?),
            "text" => Node::Text(map.next_value()?),
            "button" => Node::Button(map.next_value()?),
            "menu" => Node::Menu(map.next_value()?),
            "field" => Node::Field(map.next_value()?),
            "list" => Node::List(map.next_value()?),
            "steps" => Node::Steps(map.next_value()?),
            "screen" => Node::Screen(map.next_value()?),
            "empty" => Node::Empty(map.next_value()?),
            "log" => Node::Log(map.next_value()?),
            _ => match map.next_value()? {
                Unknown::With { fallback } => *fallback,
                Unknown::Without(_) => Node::Unknown(name),
            },
        };
        if let Some(second) = map.next_key::<String>()? {
            return Err(serde::de::Error::custom(format!(
                "a part of the tree has a second name, `{second}`"
            )));
        }
        Ok(node)
    }
}

/// The content of a part that is not known, whatever its form is.
#[derive(Deserialize)]
#[serde(untagged)]
enum Unknown {
    With { fallback: Box<Node> },
    Without(IgnoredAny),
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn read(tree: serde_json::Value) -> Result<Node, String> {
        let mut node: Node = serde_json::from_str(&tree.to_string()).map_err(|e| e.to_string())?;
        node.admit()?;
        Ok(node)
    }

    fn button(id: &str, label: &str) -> Button {
        Button { id: id.into(), label: label.into(), ..Button::default() }
    }

    fn field(id: &str, kind: FieldKind, value: Value) -> Node {
        Node::Field(Field { id: id.into(), label: id.into(), kind, value, ..Field::default() })
    }

    fn nested(depth: usize) -> Node {
        (1..depth).fold(Node::text("x"), |tree, _| Node::Column(vec![tree]))
    }

    #[test]
    fn a_tree_is_read_as_it_was_written() {
        let stop = Button {
            icon: Some("square".into()),
            kind: ButtonKind::Danger,
            disabled: Some("Nothing runs".into()),
            does: Some(HostAction::OpenUrl("https://example.org/a?b=%C3%A9".into())),
            ..button("stop", "Stop")
        };
        let item = |id: &str, checked| MenuItem {
            id: id.into(),
            label: id.to_uppercase(),
            checked,
            disabled: None,
        };
        let choice = |id: &str| Item { id: id.into(), label: id.to_uppercase() };
        let tree = Node::Column(vec![
            Node::Row(vec![
                Node::styled("Pixel 9", Style::Strong),
                Node::Button(stop),
                Node::Menu(Menu {
                    id: "device".into(),
                    label: "Pixel 9".into(),
                    icon: None,
                    items: vec![item("a", true), item("b", false)],
                }),
            ]),
            Node::Empty(Empty {
                icon: "smartphone".into(),
                title: "No device".into(),
                text: "Connect one.\nThen look again.".into(),
                button: Some(button("again", "Look Again")),
            }),
            Node::Group(Group {
                title: "Memory".into(),
                hint: Some("For each device".into()),
                children: vec![
                    field("name", FieldKind::Text, "a".into()),
                    field("ram", FieldKind::Number { min: Some(0.5), max: None }, 2.into()),
                    field("keys", FieldKind::Switch, true.into()),
                    field("image", FieldKind::Choice(vec![choice("a"), choice("b")]), "b".into()),
                    field("size", FieldKind::Radio(vec![choice("a")]), Value::Null),
                    field("folder", FieldKind::Folder, "/a".into()),
                    field("file", FieldKind::File, "/b".into()),
                ],
            }),
            Node::List(List {
                id: "devices".into(),
                rows: vec![ListRow {
                    id: "a".into(),
                    title: "Pixel".into(),
                    state: Some(("Runs".into(), Style::Good)),
                    buttons: vec![button("stop", "Stop")],
                    menu: vec![item("wipe", false)],
                    ..ListRow::default()
                }],
                selected: Some("a".into()),
                empty: Some(Box::new(Node::text("None yet"))),
            }),
            Node::Steps(vec![Step {
                title: "Emulator".into(),
                state: StepState::Running,
                size: Some(9),
                about: true,
                percent: Some(40),
                detail: Some("Unpacking".into()),
            }]),
            Node::Screen(Screen {
                id: "screen".into(),
                label: "Pixel".into(),
                size: Some((1080, 2400)),
                buttons: vec![Button { held: true, ..button("power", "Power") }],
                over: Some(Box::new(Node::Button(button("connect", "Connect")))),
                used_by: Some(Caller::Run("7".into())),
            }),
            Node::Log(Log {
                id: "log".into(),
                levels: true,
                only: Some(Only { label: "This app".into(), hint: "Not the others".into() }),
                links: Links::Jvm,
                keep: Some(50_000),
            }),
        ]);
        assert_eq!(read(serde_json::to_value(&tree).unwrap()), Ok(tree.clone()));
        assert_eq!(tree.button("again").unwrap().label, "Look Again");
        assert_eq!(tree.button("stop").unwrap().kind, ButtonKind::Danger);
        assert_eq!(tree.menu("device").unwrap().items.len(), 2);
        assert_eq!((tree.button("device"), tree.menu("stop")), (None, None));
        assert!(tree.button("power").unwrap().held);
        assert_eq!(tree.button("connect").unwrap().label, "Connect");
        assert_eq!(tree.field("ram").unwrap().value, 2);
        assert_eq!(tree.fields().count(), 7);
        assert_eq!(tree.list("devices").unwrap().rows[0].buttons[0].id, "stop");
        assert_eq!(tree.screen("screen").unwrap().size, Some((1080, 2400)));
    }

    #[test]
    fn what_a_later_version_brings_does_not_take_the_window() {
        let tree = read(json!({"column": [
            {"chart": {"points": [1, 2], "fallback": {"text": {"text": "12 %"}}}},
            {"globe": [1, {"a": null}]},
            {"gone": null},
            {"text": {"text": "x", "style": "shiny", "blinks": true}},
            {"button": {"id": "b", "label": "B", "kind": "round"}},
            {"log": {"id": "l", "links": "rust"}},
            {"field": {"id": "f", "label": "f", "kind": {"colour": {"alpha": 1}}, "value": "red"}},
            {"field": {"id": "g", "label": "g", "kind": "date", "value": "today"}},
            {"steps": [{"title": "One", "state": "paused"}]},
        ]}));
        let expected = Node::Column(vec![
            Node::text("12 %"),
            Node::Unknown("globe".into()),
            Node::Unknown("gone".into()),
            Node::text("x"),
            Node::Button(button("b", "B")),
            Node::Log(Log { id: "l".into(), ..Log::default() }),
            field("f", FieldKind::Text, "red".into()),
            field("g", FieldKind::Text, "today".into()),
            Node::Steps(vec![Step { title: "One".into(), ..Step::default() }]),
        ]);
        assert_eq!(tree, Ok(expected));
    }

    #[test]
    fn a_tree_that_cannot_be_used_is_refused_with_the_reason() {
        let press = |id: &str, label: &str| json!({"button": {"id": id, "label": label}});
        let opens = |address: &str| json!({"button": {"id": "b", "label": "B", "does": {"open_url": address}}});
        let holds = |kind: Value, value: Value| json!({"field": {"id": "f", "label": "F", "kind": kind, "value": value}});
        let items = |ids: &[&str]| {
            let items: Vec<Value> = ids.iter().map(|id| json!({"id": id, "label": id})).collect();
            json!({"choice": items})
        };
        let row = |id: &str| json!({"id": id, "title": "A"});
        let refused = [
            (json!({"column": [press("a", "A"), press("a", "B")]}), "two parts have the id `a`"),
            (press("a", " \u{200b}"), "button `a` has no label"),
            (press("", "A"), "an id is empty"),
            (press("a\u{202e}b", "A"), "characters that nobody sees"),
            (press(&"a".repeat(limits::ID + 1), "A"), "is too long"),
            (json!({"menu": {"id": "m", "label": "", "items": []}}), "menu `m` has no label"),
            (
                json!({"menu": {"id": "m", "label": "M", "items": [
                    {"id": "a", "label": "A"}, {"id": "a", "label": "B"}]}}),
                "menu `m` has two items `a`",
            ),
            (json!({}), "has no name"),
            (json!({"text": {"text": "x"}, "row": []}), "a second name, `row`"),
            (json!({"button": {"id": "b"}}), "missing field `label`"),
            (opens("file:///etc/passwd"), "not http or https"),
            (opens("https:///nowhere"), "not http or https"),
            (opens("https://exa\u{202e}mple.org"), "not http or https"),
            (opens("javascript:alert(1)//https://"), "not http or https"),
            (
                json!({"button": {"id": "b", "label": "B", "for_agents": true, "does": {"copy": "x"}}}),
                "button `b` is for agents",
            ),
            (holds(json!("switch"), json!("on")), "field `f` cannot hold its value"),
            (holds(json!({"number": {}}), json!("4")), "field `f` cannot hold its value"),
            (holds(items(&["a"]), json!("b")), "field `f` cannot hold its value"),
            (holds(items(&["a", "a"]), json!("a")), "field `f` has two items `a`"),
            (holds(json!({"number": 4}), json!(4)), "invalid type"),
            (json!({"list": {"id": "l", "rows": [row("a"), row("a")]}}), "two rows `a`"),
            (
                json!({"list": {"id": "l", "rows": [{"id": "a", "title": "A", "buttons": [
                    {"id": "b", "label": "B"}, {"id": "b", "label": "B"}]}]}}),
                "row `a` has two buttons `b`",
            ),
            (
                json!({"column": [press("a", "A"),
                    {"screen": {"id": "s", "label": "S", "buttons": [{"id": "a", "label": "A"}]}}]}),
                "two parts have the id `a`",
            ),
        ];
        for (tree, reason) in refused {
            let answer = read(tree.clone()).expect_err(&tree.to_string());
            assert!(answer.contains(reason), "{tree}: {answer}");
        }
        assert!(read(opens("HTTP://example.org")).is_ok());
    }

    #[test]
    fn a_tree_is_as_deep_and_as_large_as_the_limits_say() {
        assert_eq!(nested(limits::DEPTH).admit(), Ok(()));
        assert!(nested(limits::DEPTH + 1).admit().unwrap_err().contains("parts deep"));
        let wide = |count| Node::Row(vec![Node::text("x"); count]);
        assert_eq!(wide(limits::NODES - 1).admit(), Ok(()));
        assert!(wide(limits::NODES).admit().unwrap_err().contains("more than 2000 parts"));
        let logs = |count| {
            let log = |n: usize| Node::Log(Log { id: n.to_string(), ..Log::default() });
            Node::Column((0..count).map(log).collect())
        };
        assert_eq!(logs(limits::LOGS).admit(), Ok(()));
        assert!(logs(limits::LOGS + 1).admit().unwrap_err().contains("more than 8 logs"));
        let screens = |count| {
            let screen = |n: usize| {
                Node::Screen(Screen { id: n.to_string(), label: "S".into(), ..Screen::default() })
            };
            Node::Column((0..count).map(screen).collect())
        };
        assert_eq!(screens(limits::SCREENS).admit(), Ok(()));
        assert!(screens(limits::SCREENS + 1).admit().unwrap_err().contains("more than 4 screens"));
        let mut steps = Node::Steps(vec![Step::default(); limits::NODES]);
        assert!(steps.admit().unwrap_err().contains("more than 2000 parts"));
        let row = |n: usize| ListRow { id: n.to_string(), title: "R".into(), ..ListRow::default() };
        let rows = (0..limits::NODES).map(row).collect();
        let mut list = Node::List(List { id: "l".into(), rows, ..List::default() });
        assert!(list.admit().unwrap_err().contains("more than 2000 parts"));
        let over = Some(Box::new(nested(limits::DEPTH)));
        let mut deep =
            Node::Screen(Screen { id: "s".into(), label: "S".into(), over, ..Screen::default() });
        assert!(deep.admit().unwrap_err().contains("parts deep"));
        let items = vec![MenuItem::default(); limits::NODES];
        let mut menu = Node::Menu(Menu { id: "m".into(), label: "M".into(), icon: None, items });
        assert!(menu.admit().unwrap_err().contains("more than 2000 parts"));
    }

    #[test]
    fn texts_lose_what_nobody_sees() {
        let tree = read(json!({"column": [
            {"text": {"text": "one\r\ntwo\u{202e}"}},
            {"button": {"id": "b", "label": "Start\nnow", "disabled": "Not\u{200b} yet"}},
        ]}));
        let now = Button { disabled: Some("Not yet".into()), ..button("b", "Start now") };
        assert_eq!(tree, Ok(Node::Column(vec![Node::text("one\ntwo"), Node::Button(now)])));
    }
}
