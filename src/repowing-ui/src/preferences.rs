use gpui_kit::component::ThemeMode;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    path::PathBuf,
};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum OpenMethod {
    Editor,
    Preview,
    Hex,
    System { id: String, name: String },
    Custom { path: String },
}

pub fn load_profile() -> Preferences {
    // Explicit profiles stay isolated from the user's default settings.
    for key in ["REPOWING_CONFIG_DIR", "REPONOOK_CONFIG_DIR"] {
        if let Some(dir) = std::env::var_os(key).map(PathBuf::from)
            && dir.is_absolute()
        {
            repowing_core::settings::load(&dir.join("settings.json"));
            return Preferences::load(Some(dir));
        }
    }
    let Some(root) = dirs::config_dir() else {
        return Preferences::default();
    };
    let (prefs, settings) = default_profile(&root);
    repowing_core::settings::load(&settings);
    prefs
}

fn default_profile(root: &std::path::Path) -> (Preferences, PathBuf) {
    let current = root.join("app.repowing.desktop");
    let legacy = root.join("app.reponook.desktop");
    // The two files are saved independently. Fall back per file, but always
    // write to the new directory so an older installation keeps its own copy.
    let source = |name: &str| {
        if matches!(current.join(name).try_exists(), Ok(false)) && legacy.join(name).is_file() {
            &legacy
        } else {
            &current
        }
    };
    let settings = source("settings.json").join("settings.json");
    let mut prefs = Preferences::load(Some(source("native-ui.json").clone()));
    prefs.directory = Some(current);
    (prefs, settings)
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    #[serde(skip)]
    directory: Option<PathBuf>,
    pub light: bool,
    pub font_size: Option<u8>,
    pub window_size: Option<[u32; 2]>,
    pub maximized: bool,
    pub shortcuts: crate::shortcuts::Shortcuts,
    pub recent: Vec<String>,
    pub pinned: BTreeSet<String>,
    pub startup: Option<String>,
    pub unified: bool,
    pub disable_unified_wrap: bool,
    pub conflict_layout: ConflictLayout,
    pub expand_change_folders: bool,
    pub staged_only: BTreeSet<String>,
    pub templates: BTreeMap<String, String>,
    pub open_defaults: BTreeMap<String, OpenMethod>,
    pub push_remotes: BTreeMap<String, String>,
    pub favorite_branches: BTreeMap<String, BTreeSet<String>>,
    pub recent_branches: BTreeMap<String, Vec<String>>,
    pub history_columns: HistoryColumns,
    // Preserve the legacy global dimensions as defaults for new repositories.
    #[serde(flatten)]
    pub defaults: Layout,
    pub layouts: BTreeMap<String, Layout>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HistoryColumns {
    pub author: u16,
    pub date: u16,
    pub hash: u16,
}

impl Default for HistoryColumns {
    fn default() -> Self {
        Self {
            author: 80,
            date: 105,
            hash: 70,
        }
    }
}

impl HistoryColumns {
    pub fn widths(self) -> [u16; 3] {
        [self.author, self.date, self.hash].map(|n| if n == 0 { 0 } else { n.clamp(65, 230) })
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ConflictLayout {
    #[default]
    Mixed,
    Columns,
    Stacked,
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Layout {
    pub hide_left: bool,
    pub hide_right: bool,
    pub hide_output: bool,
    pub left_width: Option<f32>,
    pub right_width: Option<f32>,
    pub output_height: Option<f32>,
    pub collapsed: BTreeSet<String>,
    pub expanded_directories: BTreeSet<String>,
}

impl Preferences {
    pub fn restored_size(&self, available: [u32; 2]) -> [u32; 2] {
        let [width, height] = self.window_size.unwrap_or([1280, 800]);
        [
            width.clamp(1050, available[0].max(1050)),
            height.clamp(680, available[1].max(680)),
        ]
    }

    pub fn font_px(&self) -> u8 {
        self.font_size.unwrap_or(13).clamp(11, 16)
    }

    pub fn settings_path(&self) -> Option<PathBuf> {
        self.directory.as_ref().map(|dir| dir.join("settings.json"))
    }

    pub fn load(directory: Option<PathBuf>) -> Self {
        let mut prefs: Self = directory
            .as_ref()
            .and_then(|dir| fs::read(dir.join("native-ui.json")).ok())
            .and_then(|data| serde_json::from_slice(&data).ok())
            .unwrap_or_default();
        prefs.directory = directory;
        prefs
    }

    pub fn remember(&mut self, path: &str) {
        self.recent.retain(|p| p != path);
        self.recent.insert(0, path.to_string());
        self.recent.sort_by_key(|p| !self.pinned.contains(p));
        // Pinned paths stay accessible even after 20 other repositories.
        self.recent.truncate(20 + self.pinned.len());
    }

    pub fn remember_branch(&mut self, path: &str, name: &str) {
        let recent = self.recent_branches.entry(path.to_owned()).or_default();
        recent.retain(|branch| branch != name);
        recent.insert(0, name.to_owned());
        recent.truncate(10);
    }

    pub fn update_local_branch(&mut self, path: &str, name: &str, new_name: Option<&str>) {
        if let Some(favorites) = self.favorite_branches.get_mut(path)
            && favorites.remove(&format!("refs/heads/{name}"))
            && let Some(new_name) = new_name
        {
            favorites.insert(format!("refs/heads/{new_name}"));
        }
        if let Some(recent) = self.recent_branches.get_mut(path) {
            if let Some(new_name) = new_name {
                if recent.iter().any(|b| b == name) {
                    recent.retain(|b| b != new_name);
                    if let Some(entry) = recent.iter_mut().find(|b| *b == name) {
                        *entry = new_name.to_owned();
                    }
                }
            } else {
                recent.retain(|b| b != name);
            }
        }
    }

    pub fn toggle_pin(&mut self, path: &str) {
        if !self.pinned.remove(path) {
            self.pinned.insert(path.into());
        }
        self.remember(path);
    }

    pub fn forget(&mut self, path: &str) {
        self.recent.retain(|p| p != path);
        self.pinned.remove(path);
        if self.startup.as_deref() == Some(path) {
            self.startup = None;
        }
    }

    pub fn layout(&self, path: &str) -> Layout {
        self.layouts.get(path).unwrap_or(&self.defaults).clone()
    }

    pub fn save(&self) -> io::Result<()> {
        let dir = self
            .directory
            .as_ref()
            .ok_or_else(|| io::Error::other("无法定位应用配置目录"))?;
        fs::create_dir_all(dir)?;
        let file = tempfile::NamedTempFile::new_in(dir)?;
        serde_json::to_writer_pretty(file.as_file(), self)?;
        file.persist(dir.join("native-ui.json"))?;
        Ok(())
    }

    pub fn mode(&self) -> ThemeMode {
        if self.light {
            ThemeMode::Light
        } else {
            ThemeMode::Dark
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn renamed_profile_reads_each_missing_file_without_overwriting_the_original() {
        let root = tempfile::tempdir().unwrap();
        let old = root.path().join("app.reponook.desktop");
        let new = root.path().join("app.repowing.desktop");
        fs::create_dir(&old).unwrap();
        fs::write(old.join("settings.json"), "{}").unwrap();
        let original = r#"{"light":true,"recent":["demo"]}"#;
        fs::write(old.join("native-ui.json"), original).unwrap();
        let (mut prefs, settings) = default_profile(root.path());
        assert_eq!(settings, old.join("settings.json"));
        assert_eq!(prefs.settings_path(), Some(new.join("settings.json")));
        assert_eq!(prefs.recent, ["demo"]);
        assert!(prefs.light);
        prefs.light = false;
        prefs.save().unwrap();
        assert_eq!(
            fs::read_to_string(old.join("native-ui.json")).unwrap(),
            original
        );
        let (prefs, settings) = default_profile(root.path());
        assert!(!prefs.light);
        assert_eq!(settings, old.join("settings.json"));
        fs::write(new.join("settings.json"), "{}").unwrap();
        assert_eq!(default_profile(root.path()).1, new.join("settings.json"));
    }

    #[test]
    fn pinned_paths_and_repo_layouts_survive_restart() {
        let dir = tempfile::tempdir().unwrap();
        let config = Some(dir.path().to_path_buf());
        fs::write(dir.path().join("native-ui.json"), r#"{"left_width":204.0}"#).unwrap();
        let mut prefs = Preferences::load(config.clone());
        prefs.toggle_pin("固定");
        prefs.startup = Some("固定".into());
        for i in 0..25 {
            prefs.remember(&format!("仓库-{i}"));
        }
        let mut layout = prefs.layout("固定");
        layout.left_width = Some(262.);
        layout.collapsed.insert("refs/heads/feature".into());
        prefs.layouts.insert("固定".into(), layout);
        prefs.save().unwrap();
        let mut prefs = Preferences::load(config);
        assert_eq!(prefs.recent[0], "固定");
        assert_eq!(prefs.layout("固定").left_width, Some(262.));
        assert!(
            prefs
                .layout("固定")
                .collapsed
                .contains("refs/heads/feature")
        );
        assert_eq!(prefs.layout("其他").left_width, Some(204.));
        prefs.forget("固定");
        assert_eq!(prefs.recent.len(), 20);
        assert!(prefs.pinned.is_empty() && prefs.startup.is_none());
    }

    #[test]
    fn recent_paths_are_unique_and_bounded() {
        let mut prefs = Preferences::default();
        for i in 0..25 {
            prefs.remember(&format!("仓库-{i}"));
        }
        prefs.remember("仓库-10");
        assert_eq!(prefs.recent.len(), 20);
        assert_eq!(prefs.recent[0], "仓库-10");
        assert_eq!(prefs.recent[1], "仓库-24");
        assert_eq!(prefs.recent.iter().filter(|p| *p == "仓库-10").count(), 1);
    }
}
