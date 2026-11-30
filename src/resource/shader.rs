use std::{collections::BTreeMap, sync::Arc};

use crate::{
    prelude::{StrictPath, app_dir},
    resource::config::Shader,
};

/// Registry of user-supplied `.wgsl` shaders loaded from `<config_dir>/shaders/`.
#[derive(Clone, Debug, Default)]
pub struct CustomShaders {
    sources: Arc<BTreeMap<String, Arc<str>>>,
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
                                found.insert(name.to_string(), Arc::<str>::from(source));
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

        self.sources = Arc::new(found);
        self.generation = self.generation.wrapping_add(1);
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn is_empty(&self) -> bool {
        self.sources.is_empty()
    }

    pub fn contains(&self, name: &str) -> bool {
        self.sources.contains_key(name)
    }

    pub fn get(&self, name: &str) -> Option<Arc<str>> {
        self.sources.get(name).cloned()
    }

    pub fn shaders(&self) -> Vec<Shader> {
        self.sources.keys().cloned().map(Shader::Custom).collect()
    }

    /// All built-in shaders followed by all loaded custom shaders.
    pub fn all_shaders(&self) -> Vec<Shader> {
        Shader::ALL
            .iter()
            .cloned()
            .chain(self.sources.keys().cloned().map(Shader::Custom))
            .collect()
    }
}
