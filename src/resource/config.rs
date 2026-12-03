use std::{collections::BTreeSet, num::NonZeroUsize};

use crate::{
    lang::{self, Language},
    prelude::{Error, StrictPath, app_dir},
    resource::{ResourceFile, SaveableResourceFile, visualizer::CustomVisualizers},
};

#[derive(Debug, Clone)]
pub enum Event {
    Theme(Theme),
    Language(Language),
    CheckRelease(bool),
    ImageDurationRaw(String),
    MinimumAnimationLoopsRaw(String),
    PauseWhenWindowLosesFocus(bool),
    ConfirmWhenDiscardingUnsavedPlaylist(bool),
    ShowFullscreenControls(bool),
    ShowMediaBorders(bool),
    MediaPadding(u8),
    GridPadding(u8),
    GroupPadding(u8),
    VisualizerMode(VisualizerMode),
    VisualizerEffectEnabled(VisualizerEffect, bool),
    VisualizerTheme(Option<Theme>),
}

/// Settings for `config.yaml`
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[serde(default)]
pub struct Config {
    pub release: Release,
    pub view: View,
    pub playback: Playback,
}

impl ResourceFile for Config {
    const FILE_NAME: &'static str = "config.yaml";
}

impl SaveableResourceFile for Config {}

impl Config {
    fn file_archived_invalid() -> StrictPath {
        app_dir().joined("config.invalid.yaml")
    }

    pub fn load() -> Result<Self, Error> {
        ResourceFile::load().map_err(|e| Error::ConfigInvalid { why: format!("{e}") })
    }

    pub fn archive_invalid() -> Result<(), Box<dyn std::error::Error>> {
        Self::path().move_to(&Self::file_archived_invalid())?;
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[serde(default)]
pub struct Release {
    /// Whether to check for new releases.
    /// If enabled, the application will check at most once every 24 hours.
    pub check: bool,
}

impl Default for Release {
    fn default() -> Self {
        Self { check: true }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[serde(default)]
pub struct View {
    pub language: Language,
    pub theme: Theme,
    pub confirm_discard_playlist: bool,
    pub show_fullscreen_controls: bool,
    pub show_media_borders: bool,
    pub media_padding: u8,
    pub grid_padding: u8,
    pub group_padding: u8,
}

impl Default for View {
    fn default() -> Self {
        Self {
            language: Default::default(),
            theme: Default::default(),
            confirm_discard_playlist: true,
            show_fullscreen_controls: false,
            show_media_borders: true,
            media_padding: 5,
            grid_padding: 5,
            group_padding: 5,
        }
    }
}

/// Visual theme.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Theme {
    Light,
    #[default]
    Dark,
}

impl Theme {
    pub const ALL: &'static [Self] = &[Self::Light, Self::Dark];
}

impl ToString for Theme {
    fn to_string(&self) -> String {
        match self {
            Self::Light => lang::state::light(),
            Self::Dark => lang::state::dark(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[serde(default)]
pub struct Playback {
    #[serde(skip)]
    pub paused: bool,
    /// Whether all players are muted.
    pub muted: bool,
    /// Volume level when not muted. 1.0 is 100%, 0.01 is 1%.
    pub volume: f32,
    /// How long to show images, in seconds.
    pub image_duration: NonZeroUsize,
    /// How many times to loop animated images.
    pub minimum_animation_loops: usize,
    /// Whether to pause when window loses focus.
    pub pause_on_unfocus: bool,
    /// Whether to synchronize play/pause/seek events in media of the same category.
    pub synchronized: bool,
    /// Audio visualizer settings.
    pub visualizer: Visualizer,
}

impl Playback {
    pub fn with_paused(&self, paused: bool) -> Self {
        Self { paused, ..self.clone() }
    }

    pub fn with_paused_maybe(&self, paused: Option<bool>) -> Self {
        Self {
            paused: paused.unwrap_or(self.paused),
            ..self.clone()
        }
    }

    pub fn with_muted(&self, muted: bool) -> Self {
        Self { muted, ..self.clone() }
    }

    pub fn with_muted_maybe(&self, muted: Option<bool>) -> Self {
        Self {
            muted: muted.unwrap_or(self.muted),
            ..self.clone()
        }
    }

    pub fn with_synchronized(&self, synchronized: bool) -> Self {
        Self {
            synchronized,
            ..self.clone()
        }
    }

    pub fn with_visualizer_mode(&self, mode: VisualizerMode) -> Self {
        Self {
            visualizer: Visualizer {
                mode,
                ..self.visualizer.clone()
            },
            ..self.clone()
        }
    }
}

impl Default for Playback {
    fn default() -> Self {
        Self {
            paused: false,
            muted: false,
            volume: 1.0,
            image_duration: NonZeroUsize::new(10).unwrap(),
            minimum_animation_loops: 1,
            pause_on_unfocus: false,
            synchronized: false,
            visualizer: Default::default(),
        }
    }
}

/// Audio visualizer settings.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[serde(default)]
pub struct Visualizer {
    pub mode: VisualizerMode,
    pub disabled: BTreeSet<VisualizerEffect>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub theme: Option<Theme>,
}

impl Visualizer {
    pub fn is_effect_enabled(&self, effect: &VisualizerEffect) -> bool {
        !self.disabled.contains(effect)
    }

    fn is_effect_available(effect: &VisualizerEffect, custom: &CustomVisualizers) -> bool {
        match effect {
            VisualizerEffect::Custom(name) => custom.contains(name),
            _ => true,
        }
    }

    /// Returns all enabled, currently available visualizer effects (built-ins + loaded custom visualizers).
    pub fn enabled_effects(&self, custom: &CustomVisualizers) -> Vec<VisualizerEffect> {
        custom
            .all_effects()
            .into_iter()
            .filter(|e| self.is_effect_enabled(e))
            .collect()
    }

    /// Picks a visualizer effect for a player or track based on the resolved mode.
    pub fn pick_effect(
        &self,
        mode: &VisualizerMode,
        seed: f32,
        custom: &CustomVisualizers,
    ) -> Option<VisualizerEffect> {
        match mode {
            VisualizerMode::Off => None,
            VisualizerMode::Fixed(fixed) => Self::is_effect_available(fixed, custom).then(|| fixed.clone()),
            VisualizerMode::Random => self.pick_random(custom),
            VisualizerMode::Deterministic => self.pick_deterministic(seed, custom),
        }
    }

    /// Reconciles an existing player's visualizer effect after settings or custom visualizers change.
    /// Keeps the current effect when it is still valid and enabled under random mode,
    /// and switches immediately if it was disabled, removed, or the mode changed.
    pub fn reconcile_effect(
        &self,
        mode: &VisualizerMode,
        seed: f32,
        current: Option<&VisualizerEffect>,
        custom: &CustomVisualizers,
    ) -> Option<VisualizerEffect> {
        match mode {
            VisualizerMode::Off => None,
            VisualizerMode::Fixed(fixed) => Self::is_effect_available(fixed, custom).then(|| fixed.clone()),
            VisualizerMode::Random => match current {
                Some(effect) if Self::is_effect_available(effect, custom) && self.is_effect_enabled(effect) => {
                    Some(effect.clone())
                }
                _ => self.pick_random(custom),
            },
            VisualizerMode::Deterministic => self.pick_deterministic(seed, custom),
        }
    }

    fn pick_random(&self, custom: &CustomVisualizers) -> Option<VisualizerEffect> {
        use rand::RngExt;
        let pool = self.enabled_effects(custom);
        if pool.is_empty() {
            return None;
        }
        let idx = rand::rng().random_range(0..pool.len());
        Some(pool[idx].clone())
    }

    fn pick_deterministic(&self, seed: f32, custom: &CustomVisualizers) -> Option<VisualizerEffect> {
        let pool = self.enabled_effects(custom);
        if pool.is_empty() {
            return None;
        }
        let idx = ((seed.clamp(0.0, 0.999_999) * pool.len() as f32) as usize) % pool.len();
        Some(pool[idx].clone())
    }
}

/// An individual audio visualizer effect.
#[derive(
    Clone,
    Debug,
    Default,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    serde::Serialize,
    serde::Deserialize,
    schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum VisualizerEffect {
    ChladniPlate,
    ChromagramAstrolabe,
    LiquidMarbling,
    #[default]
    PhosphorVectorscope,
    PillarSpectrum,
    RidgelineTerrain,
    ShimmerLattice,
    TectonicMosaic,
    WavePool,
    /// User-supplied visualizer identified by its filename including extension (e.g. `my_shader.wgsl`).
    Custom(String),
}

impl VisualizerEffect {
    pub const ALL: &'static [Self] = &[
        Self::ChladniPlate,
        Self::ChromagramAstrolabe,
        Self::LiquidMarbling,
        Self::PhosphorVectorscope,
        Self::PillarSpectrum,
        Self::RidgelineTerrain,
        Self::ShimmerLattice,
        Self::TectonicMosaic,
        Self::WavePool,
    ];

    pub fn is_custom(&self) -> bool {
        matches!(self, Self::Custom(_))
    }

    pub fn label(&self) -> &str {
        match self {
            Self::ChladniPlate => "chladni_plate",
            Self::ChromagramAstrolabe => "chromagram_astrolabe",
            Self::LiquidMarbling => "liquid_marbling",
            Self::PhosphorVectorscope => "phosphor_vectorscope",
            Self::PillarSpectrum => "pillar_spectrum",
            Self::RidgelineTerrain => "ridgeline_terrain",
            Self::ShimmerLattice => "shimmer_lattice",
            Self::TectonicMosaic => "tectonic_mosaic",
            Self::WavePool => "wave_pool",
            Self::Custom(name) => name.as_str(),
        }
    }
}

impl ToString for VisualizerEffect {
    fn to_string(&self) -> String {
        match self {
            Self::ChladniPlate => lang::thing::visualizer::chladni_plate(),
            Self::ChromagramAstrolabe => lang::thing::visualizer::chromagram_astrolabe(),
            Self::LiquidMarbling => lang::thing::visualizer::liquid_marbling(),
            Self::PhosphorVectorscope => lang::thing::visualizer::phosphor_vectorscope(),
            Self::PillarSpectrum => lang::thing::visualizer::pillar_spectrum(),
            Self::RidgelineTerrain => lang::thing::visualizer::ridgeline_terrain(),
            Self::ShimmerLattice => lang::thing::visualizer::shimmer_lattice(),
            Self::TectonicMosaic => lang::thing::visualizer::tectonic_mosaic(),
            Self::WavePool => lang::thing::visualizer::wave_pool(),
            Self::Custom(name) => name.to_string(),
        }
    }
}

/// How the visualizer chooses which effect to run.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum VisualizerMode {
    Off,
    Fixed(VisualizerEffect),
    #[default]
    Random,
    Deterministic,
}

impl VisualizerMode {
    pub const ALL: &'static [Self] = &[
        Self::Off,
        Self::Fixed(VisualizerEffect::PhosphorVectorscope),
        Self::Random,
        Self::Deterministic,
    ];

    pub fn normalized(&self) -> Self {
        match self {
            Self::Fixed(_) => Self::Fixed(VisualizerEffect::default()),
            other => other.clone(),
        }
    }
}

impl ToString for VisualizerMode {
    fn to_string(&self) -> String {
        match self {
            Self::Off => lang::state::off(),
            Self::Fixed(_) => lang::state::fixed(),
            Self::Random => lang::state::random(),
            Self::Deterministic => lang::state::deterministic(),
        }
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    #[test]
    fn can_parse_minimal_config() {
        let config = Config::load_from_string("{}").unwrap();

        assert_eq!(Config::default(), config);
    }

    #[test]
    fn can_parse_optional_fields_when_present_in_config() {
        let config = Config::load_from_string(
            r#"
                release:
                  check: false
                view:
                  theme: light
                  confirm_discard_playlist: false
                playback:
                  muted: true
                  volume: 0.5
                  image_duration: 2
                  minimum_animation_loops: 2
                  pause_on_unfocus: true
                  synchronized: true
                  visualizer:
                    mode:
                      fixed: pillar_spectrum
                    disabled:
                      - liquid_marbling
                      - custom: my_shader.wgsl
                    theme: dark
            "#,
        )
        .unwrap();

        assert_eq!(
            Config {
                release: Release { check: false },
                view: View {
                    language: Language::English,
                    theme: Theme::Light,
                    confirm_discard_playlist: false,
                    show_media_borders: true,
                    show_fullscreen_controls: false,
                    media_padding: 5,
                    grid_padding: 5,
                    group_padding: 5,
                },
                playback: Playback {
                    paused: false,
                    muted: true,
                    volume: 0.5,
                    image_duration: NonZeroUsize::new(2).unwrap(),
                    minimum_animation_loops: 2,
                    pause_on_unfocus: true,
                    synchronized: true,
                    visualizer: Visualizer {
                        mode: VisualizerMode::Fixed(VisualizerEffect::PillarSpectrum),
                        disabled: BTreeSet::from([
                            VisualizerEffect::LiquidMarbling,
                            VisualizerEffect::Custom("my_shader.wgsl".to_string()),
                        ]),
                        theme: Some(Theme::Dark),
                    },
                },
            },
            config,
        );
    }

    #[test]
    fn can_be_serialized() {
        assert_eq!(
            r#"
---
release:
  check: true
view:
  language: en-US
  theme: dark
  confirm_discard_playlist: true
  show_fullscreen_controls: false
  show_media_borders: true
  media_padding: 5
  grid_padding: 5
  group_padding: 5
playback:
  muted: false
  volume: 1.0
  image_duration: 10
  minimum_animation_loops: 1
  pause_on_unfocus: false
  synchronized: false
  visualizer:
    mode: random
    disabled: []
"#
            .trim(),
            serde_yaml::to_string(&Config::default()).unwrap().trim(),
        );
    }
}
