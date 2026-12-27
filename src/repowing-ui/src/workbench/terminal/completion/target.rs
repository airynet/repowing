use std::ops::Range;

pub(super) struct Target {
    pub range: Range<usize>,
    pub words: Vec<String>,
    pub prefix: String,
}

#[cfg(target_os = "macos")]
const ESCAPE: char = '\\';
#[cfg(not(target_os = "macos"))]
const ESCAPE: char = '\u{60}';

// Keep byte offsets into the original command. Quotes and shell escapes
// affect matching, but do not change the suffix after the token being edited.
fn tokens(line: &str) -> Vec<Range<usize>> {
    let mut ranges = Vec::new();
    let mut start = None;
    let mut quote = None;
    let mut iter = line.char_indices().peekable();
    while let Some((i, c)) = iter.next() {
        if c == ESCAPE && quote != Some('\'') {
            start.get_or_insert(i);
            iter.next();
        } else if quote == Some(c) {
            if !cfg!(target_os = "macos")
                && c == '\''
                && iter.peek().is_some_and(|(_, ch)| *ch == '\'')
            {
                iter.next();
            } else {
                quote = None;
            }
        } else if quote.is_none() && (c.is_whitespace() || ";|&".contains(c)) {
            if let Some(from) = start.take() {
                ranges.push(from..i);
            }
            if !c.is_whitespace() {
                ranges.push(i..i + 1);
            }
        } else {
            if quote.is_none() && matches!(c, '\'' | '"') {
                quote = Some(c);
            }
            start.get_or_insert(i);
        }
    }
    if let Some(start) = start {
        ranges.push(start..line.len());
    }
    ranges
}

fn decode(raw: &str) -> String {
    let mut quote = None;
    let mut iter = raw.chars().peekable();
    let mut text = String::new();
    while let Some(ch) = iter.next() {
        if ch == ESCAPE && quote != Some('\'') {
            text.push(iter.next().unwrap_or(ch));
        } else if quote == Some(ch) {
            if !cfg!(target_os = "macos") && ch == '\'' && iter.peek() == Some(&'\'') {
                iter.next();
                text.push(ch);
            } else {
                quote = None;
            }
        } else if quote.is_none() && matches!(ch, '\'' | '"') {
            quote = Some(ch);
        } else {
            text.push(ch);
        }
    }
    text
}

impl Target {
    pub fn new(line: &str, caret: usize) -> Self {
        let mut words = Vec::new();
        let mut range = caret..caret;
        for span in tokens(line) {
            if span.start > caret {
                break;
            }
            let raw = &line[span.clone()];
            if matches!(raw, ";" | "|" | "&") {
                if span.end <= caret {
                    words.clear();
                }
            } else if span.end >= caret {
                range = span;
                break;
            } else {
                words.push(decode(raw));
            }
        }
        let raw = &line[range.start..caret];
        if let Some((flag, _)) = raw.split_once('=')
            && flag.starts_with("--")
            && flag.chars().all(|c| c.is_ascii_alphabetic() || c == '-')
        {
            words.push(flag.to_owned());
            range.start += flag.len() + 1;
        }
        let prefix = decode(&line[range.start..caret]);
        Self {
            range,
            words,
            prefix,
        }
    }
}

#[cfg(target_os = "macos")]
pub(super) fn quote(value: &str) -> String {
    if !value.is_empty()
        && value
            .chars()
            .all(|c| c.is_alphanumeric() || "_-./:".contains(c))
    {
        value.to_owned()
    } else {
        format!("'{}'", value.replace('\'', "'\\''"))
    }
}

#[cfg(not(target_os = "macos"))]
pub(super) fn quote(value: &str) -> String {
    if value.is_empty()
        || value
            .chars()
            .any(|c| c.is_whitespace() || "'\"\u{60}$;|&()[]{}<>#@,".contains(c))
    {
        format!("'{}'", value.replace('\'', "''"))
    } else {
        value.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::{Target, quote};
    #[test]
    fn shell_quotes_assignments_and_mid_line_caret() {
        let line = "echo 'a;b' | git restore --source=ma -- file";
        let t = Target::new(line, line.find("ma ").unwrap() + 1);
        assert_eq!(t.words, ["git", "restore", "--source"]);
        assert_eq!(t.prefix, "m");
        assert_eq!(&line[t.range], "ma");
        for name in ["中文 空格", "file;whoami", "a'b", "$(command)", "a\u{60}&b"] {
            let line = format!("cd {}", quote(name));
            let t = Target::new(&line, line.len());
            assert_eq!(t.prefix, name);
            assert_eq!(t.words, ["cd"]);
        }
        let cmd = if cfg!(target_os = "macos") {
            r"cat a\ b"
        } else {
            "Get-Item a\u{60} b"
        };
        assert_eq!(Target::new(cmd, cmd.len()).prefix, "a b");
    }
}
