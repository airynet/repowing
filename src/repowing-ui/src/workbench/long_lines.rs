use super::Workbench;
use gpui_kit::{
    App,
    component::{ActiveTheme, Theme},
};

// With Consolas, DirectWrite can repeatedly scan a missing-glyph run when
// Han and emoji alternate. ASCII interrupts the run. A long line of just
// one script is cheap and should keep the normal code font.
pub(super) fn needs_cjk_font(text: &str) -> bool {
    const MIN_BYTES: usize = 4096;
    const MIN_SWITCHES: usize = 512;
    if !cfg!(windows) || text.len() < MIN_BYTES || text.is_ascii() {
        return false;
    }
    text.lines()
        .filter(|line| line.len() >= MIN_BYTES)
        .any(|line| {
            let mut last = None;
            let mut switches = 0;
            for ch in line.chars() {
                let han = match ch {
                    '\u{3400}'..='\u{4dbf}' | '\u{4e00}'..='\u{9fff}' => true,
                    '\u{2600}'..='\u{27bf}' | '\u{1f000}'..='\u{1faff}' => false,
                    _ if ch.is_ascii() => {
                        last = None;
                        switches = 0;
                        continue;
                    }
                    _ => continue,
                };
                if last.replace(han).is_some_and(|previous| previous != han) {
                    switches += 1;
                    if switches >= MIN_SWITCHES {
                        return true;
                    }
                }
            }
            false
        })
}

fn installed_font(names: &[String]) -> Option<&'static str> {
    // DirectWrite lists localized family names on Chinese installations.
    ["SimHei", "黑体", "NSimSun", "新宋体"]
        .into_iter()
        .find(|family| names.iter().any(|name| name == family))
}

impl Workbench {
    // GPUI Diff measures its scroll range and draws rows with the theme's
    // monospace family. Keep both in sync with the active editor in our
    // single workbench window, including when a tab closes or a merge ends.
    pub(super) fn sync_code_font(&self, cx: &mut App) {
        let prefer_cjk = match self.active_merge() {
            Some(merge) => merge.prefer_cjk,
            None => !self.refresh_required && self.tabs.current().is_some_and(|t| t.prefer_cjk(cx)),
        };
        // GPUI substitutes an installed family when Consolas is missing.
        // Restore that resolved default so we never retry a missing font
        // (and trigger another window refresh) on every frame.
        let family = if prefer_cjk {
            self.cjk_font
                .get_or_init(|| installed_font(&cx.text_system().all_font_names()))
                .map(Into::into)
                .unwrap_or_else(|| self.code_font.clone())
        } else {
            self.code_font.clone()
        };
        if cx.theme().mono_font_family != family {
            Theme::update(cx, |theme| theme.mono_font_family = family);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{installed_font, needs_cjk_font};

    #[test]
    fn long_lines_require_repeated_han_symbol_switches_in_one_run() {
        for s in [
            "a".repeat(32770),
            "汉".repeat(10923),
            "😀".repeat(8192),
            "长行😀".repeat(200),
            "长行😀\n".repeat(3277),
            "长行x😀".repeat(3277),
            format!("{}{}", "长行".repeat(3277), "😀".repeat(3277)),
        ] {
            assert!(!needs_cjk_font(&s));
        }
        let s = format!("title\r\n+{}\r\nfooter", "长行😀".repeat(3277));
        assert_eq!(needs_cjk_font(&s), cfg!(windows));
        assert_eq!(needs_cjk_font(&"天☀️地🌏".repeat(512)), cfg!(windows));
    }

    #[test]
    fn long_lines_match_localized_monospace_families_or_keep_the_default() {
        assert_eq!(installed_font(&[]), None);
        assert_eq!(installed_font(&["Consolas".into(), "SimSun".into()]), None);
        assert_eq!(installed_font(&["新宋体".into()]), Some("新宋体"));
        assert_eq!(installed_font(&["NSimSun".into()]), Some("NSimSun"));
        assert_eq!(
            installed_font(&["新宋体".into(), "黑体".into()]),
            Some("黑体")
        );
        assert_eq!(installed_font(&["SimHei".into()]), Some("SimHei"));
    }
}
