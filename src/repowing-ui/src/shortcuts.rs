use gpui_kit::{Keystroke, Modifiers};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

macro_rules! shortcuts {
    ($($action:ident, $id:literal, $label:literal, $default:literal;)*) => {
        #[derive(Debug, Copy, Clone, Eq, PartialEq, Ord, PartialOrd)]
        pub enum Shortcut { $($action,)* }

        impl Shortcut {
            pub const ALL: &'static [Self] = &[$(Self::$action,)*];
            pub fn id(self) -> &'static str { match self { $(Self::$action => $id,)* } }
            pub fn label(self) -> &'static str { match self { $(Self::$action => $label,)* } }
            fn default_key(self) -> &'static str {
                #[cfg(target_os = "macos")]
                match self {
                    Self::OpenRepository => return "Cmd+O",
                    Self::QuickOpen => return "Cmd+P",
                    Self::Refresh => return "Cmd+R",
                    Self::Submit => return "Cmd+Enter",
                    Self::SaveFile => return "Cmd+S",
                    Self::Find => return "Cmd+F",
                    Self::Replace => return "Cmd+Alt+F",
                    Self::SelectChanges => return "Cmd+A",
                    Self::TerminalSuggestions => return "Ctrl+Shift+Space",
                    _ => {}
                }
                match self { $(Self::$action => $default,)* }
            }
        }
    }
}

shortcuts! {
    OpenRepository, "openRepository", "打开仓库", "Ctrl+O";
    QuickOpen, "quickOpen", "快速打开文件", "Ctrl+P";
    Refresh, "refresh", "刷新仓库", "Ctrl+R";
    Submit, "submit", "提交更改", "Ctrl+Enter";
    OpenTerminal, "openTerminal", "打开命令行", "Ctrl+Backquote";
    SaveFile, "saveFile", "保存当前文件", "Ctrl+S";
    Find, "find", "查找文本", "Ctrl+F";
    Replace, "replace", "替换文本", "Ctrl+H";
    PreviousDiff, "previousDiff", "上一处差异", "Shift+F8";
    NextDiff, "nextDiff", "下一处差异", "F8";
    SelectChanges, "selectChanges", "全选当前组变更", "Ctrl+A";
    ChildCommit, "childCommit", "转到子提交", "Alt+PageUp";
    ParentCommit, "parentCommit", "转到父提交", "Alt+PageDown";
    TerminalSuggestions, "terminalSuggestions", "显示命令候选", "Ctrl+Space";
    TerminalPrevious, "terminalPrevious", "上一条命令或候选", "ArrowUp";
    TerminalNext, "terminalNext", "下一条命令或候选", "ArrowDown";
    TerminalAccept, "terminalAccept", "接受命令补全", "Tab";
    TerminalAcceptPrediction, "terminalAcceptPrediction", "接受行尾预测", "ArrowRight";
    TerminalDismiss, "terminalDismiss", "关闭命令候选", "Escape";
    TerminalExecute, "terminalExecute", "执行命令或发送回复", "Enter";
    TerminalInterrupt, "terminalInterrupt", "中止当前命令", "Ctrl+C";
}

#[derive(Debug, Clone, Eq, PartialEq)]
struct Binding {
    modifiers: Modifiers,
    key: String,
}

impl Binding {
    fn parse(text: &str) -> Option<Self> {
        let mut parts = text.split('+');
        let key = parts.next_back()?;
        let mut modifiers = Modifiers::default();
        for part in parts {
            let flag = match part {
                "Ctrl" => &mut modifiers.control,
                #[cfg(target_os = "macos")]
                "Cmd" | "Command" => &mut modifiers.platform,
                #[cfg(target_os = "macos")]
                "Option" => &mut modifiers.alt,
                "Win" => &mut modifiers.platform,
                "Alt" => &mut modifiers.alt,
                "Shift" => &mut modifiers.shift,
                _ => return None,
            };
            if *flag {
                return None;
            }
            *flag = true;
        }
        Self::normalize(modifiers, key)
    }

    fn normalize(mut modifiers: Modifiers, key: &str) -> Option<Self> {
        if modifiers.function {
            return None;
        }
        let key = match key.to_ascii_lowercase().as_str() {
            "up" | "arrowup" => "ArrowUp",
            "down" | "arrowdown" => "ArrowDown",
            "left" | "arrowleft" => "ArrowLeft",
            "right" | "arrowright" => "ArrowRight",
            "enter" => "Enter",
            "space" | " " => "Space",
            "tab" => "Tab",
            "escape" => "Escape",
            "pageup" => "PageUp",
            "pagedown" => "PageDown",
            "home" => "Home",
            "end" => "End",
            "insert" => "Insert",
            "delete" => "Delete",
            "backspace" => "Backspace",
            "`" | "backquote" => "Backquote",
            "plus" | "+" => "Plus",
            s if s.starts_with('f')
                && !s.starts_with("f0")
                && s[1..].parse::<u8>().is_ok_and(|v| (1..=24).contains(&v)) =>
            {
                return Some(Self {
                    modifiers,
                    key: s.to_ascii_uppercase(),
                });
            }
            _ if key.chars().count() == 1
                && !key.contains(|c: char| c.is_control() || c.is_whitespace()) =>
            {
                key
            }
            _ => return None,
        };
        // The Windows GPUI backend removes Shift for shifted punctuation.
        if !cfg!(target_os = "macos")
            && (key == "Plus" || (key.len() == 1 && "~!@#$%^&*()_{}|:\"<>?".contains(key)))
        {
            modifiers.shift = false;
        }
        Some(Self {
            modifiers,
            key: if key.len() == 1 {
                key.to_ascii_uppercase()
            } else {
                key.to_owned()
            },
        })
    }

    fn valid(&self, action: Shortcut) -> bool {
        let m = self.modifiers;
        #[cfg(target_os = "macos")]
        if m.platform
            && (matches!(
                self.key.as_str(),
                "Q" | "H" | "M" | "," | "W" | "Z" | "X" | "C" | "V"
            ) || (m.control && self.key == "F")
                || self.key == "Space")
        {
            return false;
        }
        m.control
            || m.platform
            || m.alt
            || (self.key.starts_with('F') && self.key.len() > 1)
            || (!m.shift
                && action.id().starts_with("terminal")
                && matches!(
                    self.key.as_str(),
                    "ArrowUp"
                        | "ArrowDown"
                        | "ArrowLeft"
                        | "ArrowRight"
                        | "PageUp"
                        | "PageDown"
                        | "Home"
                        | "End"
                        | "Enter"
                        | "Tab"
                        | "Escape"
                ))
    }

    fn text(&self, display: bool) -> String {
        let mut result = String::new();
        let m = self.modifiers;
        #[cfg(target_os = "macos")]
        if display {
            for (enabled, symbol) in [
                (m.control, '⌃'),
                (m.alt, '⌥'),
                (m.shift, '⇧'),
                (m.platform, '⌘'),
            ] {
                if enabled {
                    result.push(symbol);
                }
            }
            result.push_str(match self.key.as_str() {
                "ArrowUp" => "↑",
                "ArrowDown" => "↓",
                "ArrowLeft" => "←",
                "ArrowRight" => "→",
                "Enter" => "↩",
                "Backquote" => "\u{60}",
                "Plus" => "+",
                "Space" => "空格",
                "Escape" => "⎋",
                "Tab" => "⇥",
                other => other,
            });
            return result;
        }
        for (enabled, name) in [
            (m.control, "Ctrl"),
            (
                m.platform,
                if cfg!(target_os = "macos") {
                    "Cmd"
                } else {
                    "Win"
                },
            ),
            (m.alt, "Alt"),
            (m.shift, "Shift"),
        ] {
            if enabled {
                result.push_str(name);
                result.push('+');
            }
        }
        let key = match (self.key.as_str(), display) {
            ("ArrowUp", true) => "↑",
            ("ArrowDown", true) => "↓",
            ("ArrowLeft", true) => "←",
            ("ArrowRight", true) => "→",
            ("Backquote", true) => "`",
            ("Plus", true) => "+",
            ("Space", true) => "空格",
            ("Escape", true) => "Esc",
            (other, _) => other,
        };
        result.push_str(key);
        result
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shortcuts(BTreeMap<Shortcut, Binding>);

impl Default for Shortcuts {
    fn default() -> Self {
        Self(
            Shortcut::ALL
                .iter()
                .map(|&action| (action, Binding::parse(action.default_key()).unwrap()))
                .collect(),
        )
    }
}

impl Shortcuts {
    pub fn display(&self, action: Shortcut) -> String {
        self.0[&action].text(true)
    }

    #[cfg(target_os = "macos")]
    pub fn menu_key(&self, action: Shortcut) -> String {
        let binding = &self.0[&action];
        let m = binding.modifiers;
        let mut key = String::new();
        for (enabled, name) in [
            (m.control, "ctrl-"),
            (m.alt, "alt-"),
            (m.shift, "shift-"),
            (m.platform, "cmd-"),
        ] {
            if enabled {
                key.push_str(name);
            }
        }
        key.push_str(&match binding.key.as_str() {
            "Backquote" => "\u{60}".to_owned(),
            "Plus" => "+".to_owned(),
            other => other.trim_start_matches("Arrow").to_ascii_lowercase(),
        });
        key
    }

    pub fn hint(&self, action: Shortcut, title: &str) -> String {
        format!("{title} ({})", self.display(action))
    }

    pub fn resolve(&self, key: &Keystroke) -> Option<Shortcut> {
        let m = key.modifiers;
        if !(m.control || m.platform || m.alt) && key.key.chars().count() == 1 {
            return None;
        }
        let binding = Binding::normalize(key.modifiers, &key.key)?;
        self.0
            .iter()
            .find_map(|(&id, b)| (*b == binding).then_some(id))
    }

    pub fn assign(&mut self, action: Shortcut, key: &Keystroke) -> Result<(), String> {
        let binding = Binding::normalize(key.modifiers, &key.key)
            .filter(|b| b.valid(action))
            .ok_or(if cfg!(target_os = "macos") {
                "请使用未被系统或编辑操作占用的 ⌘、⌥、⌃ 组合或功能键。"
            } else {
                "请使用 Ctrl、Alt 组合或功能键。命令行也支持方向键等单键。"
            })?;
        if let Some(other) = self.conflict(action, &binding) {
            return Err(format!("此组合已用于「{}」", other.label()));
        }
        self.0.insert(action, binding);
        Ok(())
    }

    fn conflict(&self, action: Shortcut, key: &Binding) -> Option<Shortcut> {
        self.0
            .iter()
            .find_map(|(&other, b)| (other != action && b == key).then_some(other))
    }

    fn from_saved(map: BTreeMap<String, String>) -> Option<Self> {
        let mut keys = Self::default();
        for &action in Shortcut::ALL {
            if let Some(text) = map.get(action.id()) {
                let key = Binding::parse(text).filter(|b| b.valid(action))?;
                keys.0.insert(action, key);
            }
        }
        // Check after loading all bindings so a pair of swapped keys is legal.
        keys.0
            .iter()
            .all(|(&action, key)| keys.conflict(action, key).is_none())
            .then_some(keys)
    }
}

impl Serialize for Shortcuts {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_map(self.0.iter().map(|(&id, b)| (id.id(), b.text(false))))
    }
}

impl<'de> Deserialize<'de> for Shortcuts {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        // A damaged shortcut map must not discard layouts, history or startup settings.
        let value = serde_json::Value::deserialize(deserializer)?;
        Ok(serde_json::from_value(value)
            .ok()
            .and_then(Self::from_saved)
            .unwrap_or_default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Shortcut::*;
    use serde_json::json;

    #[cfg(target_os = "macos")]
    #[test]
    fn mac_shortcuts_and_custom_bindings_round_trip() {
        let mut keys = Shortcuts::default();
        for (action, key) in [
            (OpenRepository, "cmd-o"),
            (Replace, "alt-cmd-f"),
            (Submit, "cmd-enter"),
            (TerminalInterrupt, "ctrl-c"),
            (OpenTerminal, "ctrl-\u{60}"),
            (SaveFile, "cmd-s"),
        ] {
            assert_eq!(keys.resolve(&Keystroke::parse(key).unwrap()), Some(action));
            assert_eq!(keys.menu_key(action), key);
        }
        assert_eq!(keys.display(Replace), "⌥⌘F");
        assert_eq!(keys.display(SaveFile), "⌘S");
        for reserved in ["cmd-q", "cmd-w", "cmd-h", "cmd-o", "cmd-c"] {
            assert!(
                keys.assign(Refresh, &Keystroke::parse(reserved).unwrap())
                    .is_err()
            );
        }
        keys.assign(Refresh, &Keystroke::parse("cmd-shift-r").unwrap())
            .unwrap();
        assert_eq!(keys.display(Refresh), "⇧⌘R");
        assert_eq!(
            serde_json::from_value::<Shortcuts>(serde_json::to_value(&keys).unwrap()).unwrap(),
            keys
        );
        let saved: Shortcuts = serde_json::from_value(json!({"refresh":"Win+Shift+R"})).unwrap();
        assert_eq!(saved, keys);
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn shortcuts_defaults_and_windows_recording_round_trip() {
        let mut keys = Shortcuts::default();
        assert_eq!(keys.0.len(), 21);
        assert_eq!(
            serde_json::from_value::<Shortcuts>(json!({})).unwrap(),
            keys
        );
        assert_eq!(
            keys.resolve(&Keystroke::parse("ctrl-shift-p").unwrap()),
            None
        );
        assert_eq!(
            keys.resolve(&Keystroke::parse("ctrl-`").unwrap()),
            Some(OpenTerminal)
        );
        assert!(
            keys.assign(Refresh, &Keystroke::parse("ctrl-o").unwrap())
                .unwrap_err()
                .contains("打开仓库")
        );
        keys.assign(Refresh, &Keystroke::parse("f5").unwrap())
            .unwrap();
        assert_eq!(keys.display(Refresh), "F5");
        assert_eq!(keys.resolve(&Keystroke::parse("ctrl-r").unwrap()), None);
        assert_eq!(
            serde_json::from_value::<Shortcuts>(serde_json::to_value(&keys).unwrap()).unwrap(),
            keys
        );
        let keys: Shortcuts = serde_json::from_value(
            json!({"openRepository":"Ctrl+P","quickOpen":"Ctrl+O","refresh":"Ctrl+Plus"}),
        )
        .unwrap();
        assert_eq!(keys.display(OpenRepository), "Ctrl+P");
        assert_eq!(keys.display(QuickOpen), "Ctrl+O");
        assert_eq!(
            keys.resolve(&Keystroke::parse("ctrl-+").unwrap()),
            Some(Refresh)
        );
    }

    #[test]
    fn retired_shortcut_is_ignored_without_losing_other_bindings() {
        let keys: Shortcuts =
            serde_json::from_value(json!({"commandPalette": "F9", "refresh": "F5"})).unwrap();
        assert_eq!(keys.resolve(&Keystroke::parse("f9").unwrap()), None);
        assert_eq!(keys.display(Refresh), "F5");
        assert!(
            serde_json::to_value(keys)
                .unwrap()
                .get("commandPalette")
                .is_none()
        );
    }

    #[test]
    fn shortcuts_reject_invalid_or_colliding_keys_and_keep_other_preferences() {
        for bad in [
            if cfg!(target_os = "macos") {
                "Cmd+O"
            } else {
                "Ctrl+O"
            },
            "Shift+A",
            "Ctrl+F25",
            "Ctrl+Ctrl+O",
            "X",
            "Enter",
            "Alt+",
            "Win+Win+A",
        ] {
            let data = json!({"light":true,"shortcuts":{"refresh":bad,"openTerminal":"F6"}});
            let prefs: crate::preferences::Preferences = serde_json::from_value(data).unwrap();
            assert!(prefs.light);
            assert_eq!(prefs.shortcuts, Shortcuts::default(), "{bad}");
        }
    }
}
