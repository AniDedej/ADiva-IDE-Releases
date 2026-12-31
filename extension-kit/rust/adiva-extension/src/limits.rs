//! What ADiva takes from a program, and no more.

use std::time::Duration;

/// The bytes of one message. A larger one is passed over.
pub const MESSAGE: usize = 4 * 1024 * 1024;
/// The bytes of a [`SetView`](crate::SetView): of a tree and what is around it.
pub const TREE: usize = 256 * 1024;
/// The parts of a tree, the rows, steps and items in it among them.
pub const NODES: usize = 2_000;
/// How deep a tree may be.
pub const DEPTH: usize = 24;
/// The bytes of a text. A longer one is cut.
pub const TEXT: usize = 8 * 1024;
/// The characters of a line of a text. A longer one is cut.
pub const LINE: usize = 2_000;
/// The bytes of a row of a log. A longer one is cut.
pub const LOG_ROW: usize = 4 * 1024;
/// The rows that one [`AppendLog`](crate::AppendLog) brings.
pub const LOG_ROWS: usize = 10_000;
/// The logs of a window.
pub const LOGS: usize = 8;
/// The groups that one [`MarkLog`](crate::MarkLog) names.
pub const GROUPS: usize = 1_000;
/// The characters of an id, of a key of the state and of a condition's name.
pub const ID: usize = 200;
/// The bytes of the state, for the computer and for each project.
pub const STATE: usize = 64 * 1024;
/// How many conditions a program sets.
pub const CONDITIONS: usize = 64;
/// The bytes and the lines of a notice. A longer one is cut.
pub const NOTICE: usize = 1024;
pub const NOTICE_LINES: usize = 10;
/// The buttons of a notice.
pub const BUTTONS: usize = 5;
/// How many notices are shown in [`NOTICE_TIME`]. The others are left out.
pub const NOTICES: usize = 10;
pub const NOTICE_TIME: Duration = Duration::from_secs(60);
/// The screens of a window.
pub const SCREENS: usize = 4;
/// The targets of an extension, and what else its chooser's menu has.
pub const TARGETS: usize = 200;
pub const TARGET_EXTRAS: usize = 20;
/// The bytes of a picture for a model, before they are in base64.
pub const IMAGE: usize = 1024 * 1024;
/// The bytes of a picture of a screen.
pub const PICTURE: usize = 64 * 1024 * 1024;
/// The questions of a program that wait for ADiva's answer.
pub const QUESTIONS: usize = 64;
/// The streams that are open between ADiva and a program.
pub const STREAMS: usize = 256;
/// The bytes of a stream that may be on their way in one direction.
pub const STREAM_CREDIT: usize = 256 * 1024;
/// The bytes of one piece of a stream.
pub const STREAM_PIECE: usize = 64 * 1024;
