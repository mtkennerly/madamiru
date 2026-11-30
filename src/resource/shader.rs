use std::{collections::BTreeMap, sync::Arc};

use crate::{
    lang,
    prelude::{StrictPath, app_dir},
    resource::config::Shader,
};

const DIRECTIVE_PREFIX: &str = "// @vis";

#[derive(Clone, Debug)]
struct CustomShader {
    display_name: Option<String>,
    source: Arc<str>,
}

fn parse_display_name(source: &str) -> Option<String> {
    source.lines().find_map(|line| {
        let rest = line.trim().strip_prefix(DIRECTIVE_PREFIX)?;
        let (key, value) = rest.trim().split_once(':')?;
        if key.trim() == "name" {
            let title = value.trim();
            (!title.is_empty()).then(|| title.to_string())
        } else {
            None
        }
    })
}

/// Registry of user-supplied `.wgsl` shaders loaded from `<config_dir>/shaders/`.
#[derive(Clone, Debug, Default)]
pub struct CustomShaders {
    entries: Arc<BTreeMap<String, CustomShader>>,
    generation: u64,
}

impl CustomShaders {
    pub fn dir() -> StrictPath {
        app_dir().joined("shaders")
    }

    pub fn load() -> Self {
        let mut reg = Self::default();
        reg.reload();
        reg
    }

    pub fn reload(&mut self) {
        let mut found = BTreeMap::new();
        let dir = Self::dir();

        if let Ok(std_dir) = dir.as_std_path_buf()
            && std_dir.is_dir()
        {
            match std::fs::read_dir(&std_dir) {
                Ok(entries) => {
                    for entry in entries.flatten() {
                        let path = entry.path();
                        if !path.is_file() {
                            continue;
                        }
                        let is_wgsl = path
                            .extension()
                            .and_then(|e| e.to_str())
                            .is_some_and(|e| e.eq_ignore_ascii_case("wgsl"));
                        if !is_wgsl {
                            continue;
                        }
                        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                            continue;
                        };
                        let name = stem.trim();
                        if name.is_empty() {
                            continue;
                        }
                        match std::fs::read_to_string(&path) {
                            Ok(source) => {
                                let display_name = parse_display_name(&source);
                                found.insert(
                                    name.to_string(),
                                    CustomShader {
                                        display_name,
                                        source: Arc::<str>::from(source),
                                    },
                                );
                            }
                            Err(e) => {
                                log::warn!("Unable to read custom shader '{}': {e}", path.display());
                            }
                        }
                    }
                }
                Err(e) => {
                    log::warn!("Unable to read custom shaders directory '{}': {e}", std_dir.display());
                }
            }
        }

        self.entries = Arc::new(found);
        self.generation = self.generation.wrapping_add(1);
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn contains(&self, name: &str) -> bool {
        self.entries.contains_key(name)
    }

    pub fn get(&self, name: &str) -> Option<Arc<str>> {
        self.entries.get(name).map(|entry| entry.source.clone())
    }

    /// Plain display name (uses `// @vis name:` if present, otherwise the file stem).
    pub fn display_name(&self, shader: &Shader) -> String {
        match shader {
            Shader::Custom(stem) => self
                .entries
                .get(stem)
                .and_then(|entry| entry.display_name.clone())
                .unwrap_or_else(|| stem.clone()),
            builtin => builtin.to_string(),
        }
    }

    /// Display name with a `(Custom)` tag for flat lists and tooltips.
    pub fn display_name_tagged(&self, shader: &Shader) -> String {
        match shader {
            Shader::Custom(_) => format!("{} ({})", self.display_name(shader), lang::state::custom()),
            builtin => builtin.to_string(),
        }
    }

    pub fn shaders(&self) -> Vec<Shader> {
        self.entries.keys().cloned().map(Shader::Custom).collect()
    }

    /// All built-in shaders followed by all loaded custom shaders.
    pub fn all_shaders(&self) -> Vec<Shader> {
        Shader::ALL
            .iter()
            .cloned()
            .chain(self.entries.keys().cloned().map(Shader::Custom))
            .collect()
    }
}
