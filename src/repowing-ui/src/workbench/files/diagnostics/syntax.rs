use std::{collections::HashSet, ops::Range};

pub(super) const LIMIT: usize = 100;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Format {
    Json,
    Jsonc,
    Yaml,
    Toml,
    Xml,
}

impl Format {
    pub(super) fn for_file(path: &str) -> Option<Self> {
        let mut parts = path.rsplit(['/', '\\']);
        let file = parts.next()?.to_ascii_lowercase();
        let (stem, ext) = file.rsplit_once('.')?;
        Some(match ext {
            "jsonc" | "code-workspace" => Self::Jsonc,
            "json"
                if parts
                    .next()
                    .is_some_and(|p| p.eq_ignore_ascii_case(".vscode"))
                    || ["jsconfig", "tsconfig"].iter().any(|prefix| {
                        stem == *prefix
                            || stem
                                .strip_prefix(prefix)
                                .and_then(|rest| rest.strip_prefix('.'))
                                .is_some_and(|name| !name.is_empty())
                    }) =>
            {
                Self::Jsonc
            }
            "json" => Self::Json,
            "yaml" | "yml" => Self::Yaml,
            "toml" => Self::Toml,
            "xml" | "xsd" | "xsl" | "xslt" | "svg" | "csproj" | "fsproj" | "vbproj" | "props"
            | "targets" | "resx" | "xaml" | "slnx" => Self::Xml,
            _ => return None,
        })
    }

    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Json => "JSON",
            Self::Jsonc => "JSONC",
            Self::Yaml => "YAML",
            Self::Toml => "TOML",
            Self::Xml => "XML",
        }
    }
}

#[derive(Debug)]
pub(super) struct Issue {
    pub range: Range<usize>,
    pub message: String,
}

#[derive(Default)]
pub(super) struct Issues(Vec<Issue>);

impl Issues {
    pub(super) fn full(&self) -> bool {
        self.0.len() > LIMIT
    }

    pub(super) fn push(&mut self, range: Range<usize>, message: impl Into<String>) {
        // Retain one extra position to distinguish exactly 100 errors from 100+.
        if !self.full()
            && self
                .0
                .last()
                .is_none_or(|last| last.range.start != range.start)
        {
            self.0.push(Issue {
                range,
                message: message.into(),
            });
        }
    }
}

pub(super) fn check(format: Format, source: &str) -> Option<Vec<Issue>> {
    // The editor removes the on-disk BOM, but pasted drafts may contain one too.
    let text = source.strip_prefix('\u{feff}').unwrap_or(source);
    let bom = source.len() - text.len();
    let mut issues = Issues::default();
    match format {
        Format::Json | Format::Jsonc => {
            super::json::check(text, format == Format::Jsonc, &mut issues)
        }
        Format::Toml => check_toml(text, &mut issues),
        Format::Yaml => check_yaml(text, &mut issues),
        Format::Xml => check_xml(text, &mut issues)?,
    }
    for issue in &mut issues.0 {
        let start = text.floor_char_boundary(issue.range.start);
        let end = text.ceil_char_boundary(issue.range.end).max(start);
        issue.range = bom + start..bom + end;
    }
    Some(issues.0)
}

fn check_toml(text: &str, issues: &mut Issues) {
    let Err(error) = text.parse::<toml::Table>() else {
        return;
    };
    let range = error.span().unwrap_or(text.len()..text.len());
    let reason = error.message();
    let message = if reason.contains("duplicate") || reason.contains("already") {
        "重复定义了表或键"
    } else if reason.contains("unclosed array of tables") {
        "表数组声明缺少结束符 ]]"
    } else if reason.contains("table header") || reason.contains("unclosed table") {
        "表头缺少右方括号 ]"
    } else if reason.contains("leading zero") {
        "数字不能有多余的前导零"
    } else if reason.contains("array") {
        "数组缺少右方括号 ] 或缺少逗号"
    } else if reason.contains("inline table") {
        "内联表缺少右花括号 } 或缺少逗号"
    } else if reason.contains("escape") {
        "无效的转义字符"
    } else if reason.contains("invalid") && reason.contains("string") && reason.contains("expected")
    {
        "字符串未闭合"
    } else if reason.contains("date") || reason.contains("time") {
        "日期或时间格式无效"
    } else if reason.contains("key") || reason.contains("expected `=`") {
        "键值对不完整，请检查键名和等号"
    } else if reason.contains("number") || reason.contains("integer") || reason.contains("float") {
        "数字格式无效"
    } else {
        "缺少值或值的格式无效"
    };
    issues.push(range, message);
}

// A quoted scalar is a string even when an unquoted key of the same
// spelling would resolve to a number, boolean or null under YAML 1.2.
#[derive(PartialEq, Eq, Hash)]
enum YamlKey {
    String(String),
    Null,
    Bool(bool),
    Number(u64),
}

// YAML's unsigned octal and hex integers compare as JavaScript numbers in
// the old editor. Round once, keeping a sticky bit for very long literals.
fn yaml_radix_number(digits: &str, bits: u32) -> Option<f64> {
    if digits.is_empty() {
        return None;
    }
    let mut head = 0u64;
    let mut shift = 0;
    for c in digits.chars() {
        let digit = u64::from(c.to_digit(1 << bits)?);
        if head < (1 << 60) {
            head = (head << bits) | digit;
        } else {
            head |= u64::from(digit != 0);
            shift = (shift + bits as i32).min(1024);
        }
    }
    Some(head as f64 * 2.0f64.powi(shift))
}

fn yaml_number(value: &str, tag: Option<&str>) -> Option<f64> {
    if tag.is_none_or(|t| t == "int") {
        if let Some(digits) = value.strip_prefix("0x") {
            return yaml_radix_number(digits, 4);
        }
        if let Some(digits) = value.strip_prefix("0o") {
            return yaml_radix_number(digits, 3);
        }
    }
    let unsigned = value.strip_prefix(['+', '-']).unwrap_or(value);
    if tag.is_none_or(|t| t == "float") {
        if matches!(value, ".nan" | ".NaN" | ".NAN") {
            return Some(f64::NAN);
        }
        if matches!(unsigned, ".inf" | ".Inf" | ".INF") {
            return Some(if value.starts_with('-') {
                f64::NEG_INFINITY
            } else {
                f64::INFINITY
            });
        }
    }
    // Rust also accepts inf and NaN without a dot. Those are YAML strings.
    if !unsigned.starts_with(|c: char| c.is_ascii_digit() || c == '.') {
        return None;
    }
    let kind = if unsigned.contains(['.', 'e', 'E']) {
        "float"
    } else {
        "int"
    };
    if tag.is_some_and(|t| t != kind) {
        return None;
    }
    value.parse().ok()
}

fn yaml_key(
    value: &str,
    style: saphyr_parser::ScalarStyle,
    tag: Option<&saphyr_parser::Tag>,
) -> Option<YamlKey> {
    use YamlKey::*;
    let kind = match tag {
        Some(tag) if tag.is_yaml_core_schema() => Some(tag.suffix.as_str()),
        None if style == saphyr_parser::ScalarStyle::Plain => None,
        _ => return Some(String(value.to_owned())),
    };
    Some(match (kind, value) {
        (None | Some("null"), "" | "~" | "null" | "Null" | "NULL") => Null,
        (None | Some("bool"), "true" | "True" | "TRUE") => Bool(true),
        (None | Some("bool"), "false" | "False" | "FALSE") => Bool(false),
        (None | Some("int" | "float"), _) if let Some(n) = yaml_number(value, kind) => {
            // NaN never equals another scalar, even another NaN.
            if n.is_nan() {
                return None;
            }
            Number(if n == 0.0 { 0 } else { n.to_bits() })
        }
        _ => String(value.to_owned()),
    })
}

fn check_yaml(text: &str, issues: &mut Issues) {
    use saphyr_parser::{Event, Parser};
    // Parse the event stream without constructing a value tree or expanding aliases.
    // Each mapping has its own set of scalar keys, including across YAML documents.
    struct Mapping {
        key: bool,
        seen: HashSet<YamlKey>,
    }
    let mut stack: Vec<Option<Mapping>> = Vec::new();
    // Saphyr offsets count characters. Translate only the reported positions.
    let rope = std::cell::LazyCell::new(|| gpui_kit::base::input::Rope::from(text));
    let byte = |idx: usize| rope.char_to_byte_idx(idx.min(rope.len_chars()));
    for event in Parser::new_from_str(text) {
        if issues.full() {
            break;
        }
        let (event, span) = match event {
            Ok(item) => item,
            Err(error) => {
                let mut at = byte(error.marker().index());
                let reason = error.info();
                let message = if reason.contains("tab") || text[at..].starts_with('\t') {
                    if text[..at].ends_with('\t') {
                        at -= 1;
                    }
                    "缩进必须使用空格，不能使用制表符"
                } else if reason.contains("escape") {
                    "双引号字符串中有无效的转义字符"
                } else if reason.contains("']'") {
                    "列表缺少右方括号 ] 或缩进不正确"
                } else if reason.contains("'}'") {
                    "映射缺少右花括号 } 或缩进不正确"
                } else if reason.contains("quoted") || reason.contains("end of stream") {
                    at = text.len();
                    "缺少结束引号或括号"
                } else if reason.contains("':'") {
                    "键后缺少冒号，请检查键值对"
                } else if reason.contains("anchor") || reason.contains("alias") {
                    "锚点或别名无效"
                } else if reason.contains("directive") {
                    "指令格式错误"
                } else {
                    "YAML 语法错误，请检查缩进或分隔符"
                };
                issues.push(at..at + 1, message);
                break;
            }
        };
        match event {
            Event::MappingEnd | Event::SequenceEnd => {
                stack.pop();
                continue;
            }
            Event::Scalar(..)
            | Event::Alias(_)
            | Event::SequenceStart(..)
            | Event::MappingStart(..) => {}
            _ => continue,
        }
        if let Some(Some(map)) = stack.last_mut() {
            if map.key
                && let Event::Scalar(value, style, _, tag) = &event
                && let Some(key) = yaml_key(value, *style, tag.as_deref())
                && !map.seen.insert(key)
            {
                let at = byte(span.start.index());
                issues.push(at..byte(span.end.index()).max(at + 1), "存在重复的键");
            }
            map.key = !map.key;
        }
        match event {
            Event::MappingStart(..) => stack.push(Some(Mapping {
                key: true,
                seen: HashSet::new(),
            })),
            Event::SequenceStart(..) => stack.push(None),
            _ => {}
        }
    }
}

// roxmltree cannot skip a DTD without enabling entity expansion. Read only
// the prolog as tokens, so quotes, comments and internal subsets are opaque.
// Keep scalar columns and line breaks for roxmltree's TextPos coordinates.
fn mask_xml_doctype(text: &str) -> Result<String, Issue> {
    use quick_xml::events::Event;
    let mut reader = quick_xml::Reader::from_str(text);
    let mut declaration = None;
    loop {
        let start = reader.buffer_position() as usize;
        match reader.read_event() {
            Ok(Event::DocType(_)) => {
                if declaration.is_some() {
                    return Err(Issue {
                        range: start..start + "<!DOCTYPE".len(),
                        message: "DOCTYPE 声明重复".into(),
                    });
                }
                declaration = Some(start..reader.buffer_position() as usize);
            }
            Ok(Event::Decl(_) | Event::PI(_) | Event::Comment(_) | Event::Text(_)) => {}
            _ => break,
        }
    }
    let range = declaration.ok_or_else(|| Issue {
        range: text.len()..text.len(),
        message: "DOCTYPE 声明未完整结束".into(),
    })?;
    let mut masked = String::with_capacity(text.len());
    masked.push_str(&text[..range.start]);
    masked.extend(text[range.clone()].chars().map(|ch| match ch {
        '\n' | '\r' => ch,
        _ => ' ',
    }));
    masked.push_str(&text[range.end..]);
    Ok(masked)
}

fn check_xml(text: &str, issues: &mut Issues) -> Option<()> {
    use roxmltree::Error as E;
    // Never resolve DTDs or external resources in repository files.
    let masked;
    let (parsed, error) = match roxmltree::Document::parse(text) {
        Ok(_) => return Some(()),
        Err(E::DtdDetected) => {
            masked = match mask_xml_doctype(text) {
                Ok(masked) => masked,
                Err(issue) => {
                    issues.push(issue.range, issue.message);
                    return Some(());
                }
            };
            let Err(error) = roxmltree::Document::parse(&masked) else {
                return Some(());
            };
            (masked.as_str(), error)
        }
        Err(error) => (text, error),
    };
    let pos = error.pos();
    let mut at = text
        .split_inclusive('\n')
        .take(pos.row.saturating_sub(1) as usize)
        .map(str::len)
        .sum::<usize>();
    at += text[at..]
        .char_indices()
        .nth(pos.col.saturating_sub(1) as usize)
        .map_or(text.len() - at, |(i, _)| i);
    let mut end = at + 1;
    let message = match error {
        E::NodesLimitReached | E::AttributesLimitReached | E::NamespacesLimitReached => {
            return None;
        }
        E::UnexpectedCloseTag(..) => {
            end = text[at..].find('>').map_or(text.len(), |n| at + n + 1);
            "结束标签与开始标签不匹配"
        }
        E::UnclosedRootNode => {
            // roxmltree reports the expected name only for a mismatched end tag.
            // Ask the same parser at EOF so comments, CDATA and namespaces are
            // handled exactly as in the original pass.
            let probe = format!("{parsed}</repowing-eof>");
            let message = match roxmltree::Document::parse(&probe) {
                Err(E::UnexpectedCloseTag(name, ..)) if name.len() <= 128 => {
                    format!("标签 <{name}> 未闭合")
                }
                _ => "标签未闭合".to_owned(),
            };
            issues.push(text.len()..text.len(), message);
            return Some(());
        }
        E::UnexpectedEndOfStream => {
            at = text.len();
            end = at;
            "文档未完整结束"
        }
        E::NoRootNode => "缺少根元素",
        E::InvalidChar(b'=', _, _) => "属性缺少值",
        E::InvalidChar2("a whitespace", _, _) => "属性之间需要空格",
        E::InvalidChar2(_, _, _) if text[..at].trim_end().ends_with('=') => "属性值需要用引号包围",
        E::DuplicatedAttribute(..) | E::DuplicatedNamespace(..) => "属性重复定义",
        E::UnknownNamespace(..) => "命名空间前缀未声明",
        E::UnknownEntityReference(..) => "引用了未定义的实体",
        E::InvalidComment(_) => "注释格式错误",
        E::UnexpectedDeclaration(_) => "XML 声明位置错误或重复",
        E::InvalidName(_) => "标签名或属性名包含无效字符",
        E::InvalidAttributeValue(_) => "属性值包含无效字符",
        _ => "XML 语法错误，请检查标签、属性或根元素",
    };
    issues.push(at..end, message);
    Some(())
}
