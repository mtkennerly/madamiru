use std::{collections::BTreeMap, path::Path, sync::Arc};

use crate::{
    lang,
    prelude::{StrictPath, app_dir},
    resource::config::VisualizerEffect,
};

const DIRECTIVE_PREFIX: &str = "// @vis";
const DEFAULT_PARTICLE_COUNT: u32 = 200_000;
const MAX_PARTICLE_COUNT: u32 = 500_000;

/// Parsed `// @vis` header directives for a WGSL visualizer shader.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Metadata {
    pub display_name: Option<String>,
    pub particles: Option<u32>,
}

impl Metadata {
    pub fn parse(source: &str) -> Self {
        let mut meta = Self::default();

        for line in source.lines() {
            let Some(rest) = line.trim().strip_prefix(DIRECTIVE_PREFIX) else {
                continue;
            };
            // Require whitespace or end-of-line after `// @vis` so we don't match e.g. `// @visualizer`.
            if !rest.is_empty() && !rest.starts_with(char::is_whitespace) {
                continue;
            }
            let body = rest.trim();
            if body.is_empty() {
                continue;
            }

            if let Some((key, value)) = body.split_once(':') {
                let key = key.trim();
                let value = value.trim();
                match key {
                    "name" => {
                        if meta.display_name.is_none() && !value.is_empty() {
                            meta.display_name = Some(value.to_string());
                        }
                    }
                    "particles" => match value.parse::<u32>() {
                        Ok(count) if count > 0 => {
                            let clamped = count.min(MAX_PARTICLE_COUNT);
                            if clamped != count {
                                log::warn!(
                                    "Shader particle count {count} exceeds maximum {MAX_PARTICLE_COUNT}; clamping"
                                );
                            }
                            meta.particles = Some(clamped);
                        }
                        _ => {
                            log::warn!("Ignoring invalid `// @vis particles:` value '{value}'");
                        }
                    },
                    _ => {
                        // Unknown directives are ignored for forward compatibility.
                    }
                }
            } else if body == "particles" {
                meta.particles.get_or_insert(DEFAULT_PARTICLE_COUNT);
            }
        }

        meta
    }
}

#[derive(Clone, Debug)]
struct CustomVisualizer {
    metadata: Metadata,
    #[cfg_attr(not(feature = "audio"), allow(unused))]
    source: Arc<str>,
}

/// Registry of user-supplied visualizers loaded from `<config_dir>/visualizers/`.
#[derive(Clone, Debug, Default)]
pub struct CustomVisualizers {
    entries: Arc<BTreeMap<String, CustomVisualizer>>,
    generation: u64,
}

impl CustomVisualizers {
    pub fn dir() -> StrictPath {
        app_dir().joined("visualizers")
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
                        let Some(file_name) = path.file_name().and_then(|s| s.to_str()) else {
                            continue;
                        };
                        let id = file_name.trim();
                        if id.is_empty() {
                            continue;
                        }
                        match std::fs::read_to_string(&path) {
                            Ok(source) => {
                                let metadata = Metadata::parse(&source);
                                found.insert(
                                    id.to_string(),
                                    CustomVisualizer {
                                        metadata,
                                        source: Arc::<str>::from(source),
                                    },
                                );
                            }
                            Err(e) => {
                                log::warn!("Unable to read custom visualizer '{}': {e}", path.display());
                            }
                        }
                    }
                }
                Err(e) => {
                    log::warn!(
                        "Unable to read custom visualizers directory '{}': {e}",
                        std_dir.display()
                    );
                }
            }
        }

        self.entries = Arc::new(found);
        self.generation = self.generation.wrapping_add(1);
    }

    #[cfg(feature = "audio")]
    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn contains(&self, id: &str) -> bool {
        self.entries.contains_key(id)
    }

    pub fn is_available(&self, effect: &VisualizerEffect) -> bool {
        match effect {
            VisualizerEffect::Custom(name) => self.contains(name),
            _ => true,
        }
    }

    #[cfg(feature = "audio")]
    pub fn get(&self, id: &str) -> Option<Arc<str>> {
        self.entries.get(id).map(|entry| entry.source.clone())
    }

    /// Plain display name (uses `// @vis name:` if present, otherwise the file stem).
    pub fn display_name(&self, effect: &VisualizerEffect) -> String {
        match effect {
            VisualizerEffect::Custom(id) => self
                .entries
                .get(id)
                .and_then(|entry| entry.metadata.display_name.clone())
                .unwrap_or_else(|| {
                    Path::new(id)
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .filter(|s| !s.is_empty())
                        .unwrap_or(id.as_str())
                        .to_string()
                }),
            builtin => builtin.to_string(),
        }
    }

    /// Display name with a `(Custom)` tag for flat lists.
    pub fn display_name_tagged(&self, effect: &VisualizerEffect) -> String {
        match effect {
            VisualizerEffect::Custom(_) => format!("{} ({})", self.display_name(effect), lang::state::custom()),
            builtin => builtin.to_string(),
        }
    }

    pub fn effects(&self) -> Vec<VisualizerEffect> {
        self.entries.keys().cloned().map(VisualizerEffect::Custom).collect()
    }

    /// All built-in and loaded custom visualizer effects.
    pub fn all_effects(&self) -> Vec<VisualizerEffect> {
        VisualizerEffect::ALL
            .iter()
            .cloned()
            .chain(self.entries.keys().cloned().map(VisualizerEffect::Custom))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_vis_directives() {
        let src = r#"
            // @vis name: My Cool Shader
            // @vis particles: 50000
            // @vis future_feature: foo
            // @visualizer ignored
        "#;
        let meta = Metadata::parse(src);
        assert_eq!(meta.display_name.as_deref(), Some("My Cool Shader"));
        assert_eq!(meta.particles, Some(50_000));
    }

    #[test]
    fn parses_bare_particles_flag_and_clamps_max() {
        let bare = Metadata::parse("// @vis particles\n");
        assert_eq!(bare.particles, Some(DEFAULT_PARTICLE_COUNT));

        let huge = Metadata::parse("// @vis particles: 9999999\n");
        assert_eq!(huge.particles, Some(MAX_PARTICLE_COUNT));

        let invalid = Metadata::parse("// @vis particles: 0\n");
        assert_eq!(invalid.particles, None);
    }
}
