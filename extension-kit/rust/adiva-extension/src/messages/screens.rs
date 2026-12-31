//! The pictures of a [`Screen`](crate::Screen) and what is done on it, and
//! the streams that carry bytes beside the messages.

use serde::{Deserialize, Serialize};

use super::Admit;
use crate::{limits, view};

/// A side starts a stream: ADiva's have even numbers, the program's odd ones.
/// It comes before any message that names the stream.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct OpenStream {
    pub stream: u64,
    /// It carries pictures from the side that opens it, each announced by a
    /// [`Frame`], and none before it is asked for.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pictures: bool,
}

/// The other side may send this many more bytes. A stream begins with 256 KB
/// in each direction. On a stream of pictures it asks for the next picture, of
/// this many bytes at most.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct StreamCredit {
    pub stream: u64,
    pub bytes: u64,
}

/// A side is done with a stream. It is over when both directions are.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct CloseStream {
    pub stream: u64,
    #[serde(default)]
    pub end: StreamEnd,
}

/// What of a stream a side is done with.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", from = "String")]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema), schemars(!from))]
pub enum StreamEnd {
    #[default]
    Both,
    /// Nothing more comes from it, after the pieces it has sent.
    Writing,
    /// It takes nothing more.
    Reading,
}

impl From<String> for StreamEnd {
    /// An end that this version does not know is that of the whole stream.
    fn from(name: String) -> Self {
        match &*name {
            "writing" => Self::Writing,
            "reading" => Self::Reading,
            _ => Self::Both,
        }
    }
}

macro_rules! methods {
    ($($of:ty = $method:literal)*) => {
        $(impl $of {
            pub const METHOD: &str = $method;
        })*
    };
}

methods! {
    OpenStream = "stream/open"
    StreamCredit = "stream/credit"
    CloseStream = "stream/close"
    Frame = "screen/frame"
}

/// The pictures of a [`Screen`](crate::Screen) come over this stream, until
/// it is closed or another one is named for the same screen.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct OpenScreen {
    pub view: String,
    /// The [`Screen`](crate::Screen) in the view's tree.
    pub id: String,
    pub stream: u64,
}

impl Admit for OpenScreen {
    fn admit(&mut self) -> Result<(), String> {
        view::id(&self.view)?;
        view::id(&self.id)
    }
}

/// A picture that was asked for. Its bytes follow on the stream.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Frame {
    pub stream: u64,
    /// Of the picture, turned as the device is held. Both are 0 while the
    /// display is off, and no bytes follow.
    pub width: u32,
    pub height: u32,
    /// How the device is held: quarter turns to the left from upright, 0 to 3.
    #[serde(default)]
    pub rotation: u8,
    pub format: Format,
    /// How many bytes follow: rows from the top, without anything between
    /// them.
    pub bytes: u64,
}

/// The bytes of a pixel. The last one of `bgra8` is not looked at.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum Format {
    #[default]
    #[serde(rename = "rgb8")]
    Rgb8,
    #[serde(rename = "bgra8")]
    Bgra8,
}

impl Format {
    /// The bytes of one pixel.
    pub fn bytes(self) -> u64 {
        match self {
            Self::Rgb8 => 3,
            Self::Bgra8 => 4,
        }
    }
}

impl Frame {
    /// Says what is wrong with it.
    pub(crate) fn check(&self) -> Result<(), String> {
        let Self { width, height, rotation, format, bytes, .. } = *self;
        let size = u128::from(width) * u128::from(height) * u128::from(format.bytes());
        if (width == 0) != (height == 0) || size != u128::from(bytes) {
            return Err(format!("a picture of {width}x{height} has {size} bytes, not {bytes}"));
        }
        if size > limits::PICTURE as u128 {
            return Err(format!("the picture is larger than {} MB", limits::PICTURE >> 20));
        }
        if rotation > 3 {
            return Err(format!("{rotation} quarter turns are none"));
        }
        Ok(())
    }
}

/// Something was done on a screen, in this order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct ScreenInput {
    pub view: String,
    pub id: String,
    pub input: Input,
}

/// Positions are in the display's own pixels, with the device upright however
/// it is held.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum Input {
    /// One finger: `down` while it touches; the last one of a touch is not.
    /// The mouse's wheel comes as a short drag.
    Touch { x: i32, y: i32, down: bool },
    /// Two fingers.
    Pinch { fingers: [(i32, i32); 2], down: bool },
    /// A key of the keyboard, by the name that `KeyboardEvent.key` has for it:
    /// `Enter`, `ArrowLeft`.
    Key { key: String, down: bool },
    /// Typed or pasted.
    Text(String),
    /// The size that the next pictures should have, in the screen's pixels:
    /// what the window has room for, and never more than the display has.
    Size { width: u32, height: u32 },
}
