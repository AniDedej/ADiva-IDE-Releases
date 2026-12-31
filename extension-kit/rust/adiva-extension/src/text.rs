//! What a text may hold before ADiva shows it.

use crate::limits;

/// What stands at the end of a text that was cut.
const CUT: char = '…';

/// Whether `c` is never shown: a control character, or one that nobody sees
/// and that can make a text look like another one. They are the ones that a
/// manifest may not hold either.
pub fn is_hidden(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{00ad}'
                | '\u{034f}'
                | '\u{061c}'
                | '\u{180e}'
                | '\u{200b}'..='\u{200f}'
                | '\u{2028}'..='\u{202e}'
                | '\u{2060}'..='\u{2064}'
                | '\u{2066}'..='\u{2069}'
                | '\u{feff}'
                | '\u{fff9}'..='\u{fffb}'
                | '\u{e0000}'..='\u{e007f}'
        )
}

/// `text` as ADiva shows it: without what is not shown, but for tabs and
/// breaks, and cut where it is too long.
pub fn as_shown(mut text: String) -> String {
    lines(&mut text);
    text
}

/// A label or a title: one line, without what is not shown.
pub(crate) fn one_line(text: &mut String) {
    if text.chars().any(is_hidden) {
        // A break or a tab stood between two words.
        *text = text.replace("\r\n", " ").replace(['\n', '\r', '\t'], " ");
        text.retain(|c| !is_hidden(c));
    }
    cut_line(text);
}

/// A text of several lines, without what is not shown but for tabs.
pub(crate) fn lines(text: &mut String) {
    if text.chars().any(|c| is_hidden(c) && c != '\n') {
        text.retain(|c| matches!(c, '\n' | '\t') || !is_hidden(c));
    }
    cut(text, limits::TEXT);
    // No line of fewer bytes has more characters.
    if text.len() > limits::LINE && text.split('\n').any(|line| line.len() > limits::LINE) {
        let cut = |line: &str| {
            let mut line = line.to_owned();
            cut_line(&mut line);
            line
        };
        *text = text.split('\n').map(cut).collect::<Vec<_>>().join("\n");
    }
}

/// The text of a notice, which stands over what the developer works on.
pub(crate) fn notice(text: &mut String) {
    lines(text);
    cut(text, limits::NOTICE);
    if let Some((at, _)) = text.match_indices('\n').nth(limits::NOTICE_LINES - 1) {
        text.truncate(at);
        text.push(CUT);
    }
}

/// A row of a log: what a program printed, so only what is no text goes.
pub(crate) fn row(text: &mut String) {
    if text.chars().any(|c| c.is_control() && c != '\t') {
        *text = text.replace("\r\n", " ").replace(['\n', '\r'], " ");
        text.retain(|c| !c.is_control() || c == '\t');
    }
    cut(text, limits::LOG_ROW);
}

fn cut_line(line: &mut String) {
    if let Some((at, _)) = line.char_indices().nth(limits::LINE) {
        line.truncate(at);
        line.push(CUT);
    }
}

/// At most `bytes` of it, and the mark that says so.
fn cut(text: &mut String, bytes: usize) {
    if text.len() > bytes {
        text.truncate(text.floor_char_boundary(bytes - CUT.len_utf8()));
        text.push(CUT);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn after(change: fn(&mut String), text: &str) -> String {
        let mut text = text.to_owned();
        change(&mut text);
        text
    }

    #[test]
    fn a_label_is_one_line_without_what_nobody_sees() {
        assert_eq!(after(one_line, "Start the app"), "Start the app");
        assert_eq!(after(one_line, "Start\r\nthe\tapp\u{202e}\u{7}"), "Start the app");
        let long = after(one_line, &"é".repeat(limits::LINE + 5));
        assert_eq!(long.chars().count(), limits::LINE + 1);
        assert!(long.ends_with('…'));
    }

    #[test]
    fn a_text_keeps_its_lines_and_is_cut_where_one_is_endless() {
        assert_eq!(after(lines, "one\r\n\ttwo\u{200b}"), "one\n\ttwo");
        let long = after(lines, &format!("short\n{}\nlast", "x".repeat(limits::LINE + 1)));
        assert_eq!(long, format!("short\n{}…\nlast", "x".repeat(limits::LINE)));
        let whole = after(lines, &"é\n".repeat(limits::TEXT));
        assert!(whole.len() <= limits::TEXT && whole.ends_with('…'));
    }

    #[test]
    fn a_notice_stays_small() {
        assert_eq!(after(notice, "It crashed.\nSee the log."), "It crashed.\nSee the log.");
        let long = after(notice, &"é".repeat(limits::NOTICE));
        assert!(long.len() <= limits::NOTICE && long.ends_with('…'));
        let high = after(notice, &"x\n".repeat(limits::NOTICE_LINES + 1));
        assert_eq!(high.lines().count(), limits::NOTICE_LINES);
        assert!(high.ends_with("x…"));
    }

    #[test]
    fn a_row_keeps_its_tabs_and_loses_what_is_no_text() {
        assert_eq!(after(row, "\tat Main\n\u{1b}[31mred"), "\tat Main [31mred");
        assert!(after(row, &"é".repeat(limits::LOG_ROW)).len() <= limits::LOG_ROW);
    }
}
