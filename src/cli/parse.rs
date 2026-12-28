use std::{num::NonZeroUsize, path::PathBuf};

use crate::{
    media::{SourceFilter, SourceOrder},
    prelude::StrictPath,
};

use clap::ValueEnum;

fn parse_strict_path(path: &str) -> Result<StrictPath, std::io::Error> {
    let cwd = StrictPath::cwd()?;
    Ok(StrictPath::relative(path.to_owned(), Some(cwd.raw())))
}

fn styles() -> clap::builder::styling::Styles {
    use clap::builder::styling::{AnsiColor, Effects, Styles};

    Styles::styled()
        .header(AnsiColor::Yellow.on_default() | Effects::BOLD)
        .usage(AnsiColor::Yellow.on_default() | Effects::BOLD)
        .literal(AnsiColor::Green.on_default() | Effects::BOLD)
        .placeholder(AnsiColor::Green.on_default())
}

#[derive(clap::Subcommand, Clone, Debug, PartialEq, Eq)]
pub enum CompletionShell {
    #[clap(about = "Completions for Bash")]
    Bash,
    #[clap(about = "Completions for Fish")]
    Fish,
    #[clap(about = "Completions for Zsh")]
    Zsh,
    #[clap(name = "powershell", about = "Completions for PowerShell")]
    PowerShell,
    #[clap(about = "Completions for Elvish")]
    Elvish,
}

#[derive(Debug, Copy, Clone, PartialEq, Eq, PartialOrd, Ord, ValueEnum)]
pub enum MediaType {
    #[cfg(feature = "audio")]
    Audio,
    #[cfg(feature = "video")]
    Video,
    Image,
}

/// Serialization format
#[derive(Debug, Default, Copy, Clone, PartialEq, Eq, PartialOrd, Ord, ValueEnum)]
pub enum SerializationFormat {
    #[default]
    Json,
    Yaml,
}

#[derive(clap::Subcommand, Clone, Debug, PartialEq, Eq)]
pub enum Subcommand {
    /// Generate shell completion scripts
    Complete {
        #[clap(subcommand)]
        shell: CompletionShell,
    },
    /// Display schemas that the application uses
    Schema {
        #[clap(long, value_enum, value_name = "FORMAT")]
        format: Option<SerializationFormat>,

        #[clap(subcommand)]
        kind: SchemaSubcommand,
    },
}

#[derive(clap::Subcommand, Clone, Debug, PartialEq, Eq)]
pub enum SchemaSubcommand {
    #[clap(about = "Schema for config.yaml")]
    Config,
    #[clap(about = "Schema for playlist.madamiru")]
    Playlist,
}

/// Play multiple videos at once
#[derive(clap::Parser, Clone, Debug, PartialEq, Eq)]
#[clap(name = "madamiru", version, max_term_width = 100, next_line_help = true, styles = styles())]
pub struct Cli {
    /// Use configuration found in DIRECTORY
    #[clap(long, value_name = "DIRECTORY")]
    pub config: Option<PathBuf>,

    /// Files and folders to load.
    /// Alternatively supports stdin (one value per line).
    #[clap(value_parser = parse_strict_path)]
    pub sources: Vec<StrictPath>,

    /// Glob patterns to load.
    #[clap(long)]
    pub glob: Vec<String>,

    /// Playback order for any sources specified.
    #[clap(long, value_enum, value_name = "ORDER", default_value_t)]
    pub order: SourceOrder,

    /// Media types to include for any sources specified.
    /// Defaults to all supported types. Can be repeated or comma-separated.
    #[clap(long, value_enum, value_delimiter = ',', value_name = "TYPE")]
    pub media: Vec<MediaType>,

    /// Include subfolders for any path sources specified.
    #[clap(long)]
    pub recursive: bool,

    /// Number of players to open when not loading a playlist.
    #[clap(long, value_name = "COUNT")]
    pub players: Option<NonZeroUsize>,

    #[clap(subcommand)]
    pub sub: Option<Subcommand>,
}

impl Cli {
    pub fn source_filter(&self) -> SourceFilter {
        if self.media.is_empty() {
            return SourceFilter::default();
        }

        let mut filter = SourceFilter {
            audio: false,
            video: false,
            image: false,
        };
        for kind in &self.media {
            match kind {
                #[cfg(feature = "audio")]
                MediaType::Audio => filter.audio = true,
                #[cfg(feature = "video")]
                MediaType::Video => filter.video = true,
                MediaType::Image => filter.image = true,
            }
        }
        filter
    }
}

#[cfg(test)]
mod tests {
    use clap::Parser;

    use super::*;

    fn check_args(args: &[&str], expected: Cli) {
        assert_eq!(expected, Cli::parse_from(args));
    }

    #[test]
    fn accepts_cli_without_arguments() {
        check_args(
            &["madamiru"],
            Cli {
                config: None,
                sources: vec![],
                glob: vec![],
                order: SourceOrder::Random,
                media: vec![],
                recursive: false,
                players: None,
                sub: None,
            },
        );
    }

    #[test]
    fn parses_players_flag() {
        let cli = Cli::parse_from(["madamiru", "--players", "4"]);
        assert_eq!(NonZeroUsize::new(4), cli.players);
        assert!(Cli::try_parse_from(["madamiru", "--players", "0"]).is_err());
    }

    #[test]
    fn parses_recursive_flag() {
        let cli = Cli::parse_from(["madamiru", "--recursive"]);
        assert!(cli.recursive);
    }

    #[test]
    fn parses_media_filter_comma_separated_and_repeated() {
        let default_cli = Cli::parse_from(["madamiru"]);
        assert_eq!(SourceFilter::default(), default_cli.source_filter());

        let image_only = Cli::parse_from(["madamiru", "--media", "image"]);
        assert_eq!(
            SourceFilter {
                audio: false,
                video: false,
                image: true,
            },
            image_only.source_filter()
        );

        #[cfg(all(feature = "audio", feature = "video"))]
        {
            let comma = Cli::parse_from(["madamiru", "--media", "video,audio"]);
            assert_eq!(vec![MediaType::Video, MediaType::Audio], comma.media);
            assert_eq!(
                SourceFilter {
                    audio: true,
                    video: true,
                    image: false,
                },
                comma.source_filter()
            );

            let repeated = Cli::parse_from(["madamiru", "--media", "video", "--media", "image"]);
            assert_eq!(vec![MediaType::Video, MediaType::Image], repeated.media);
            assert_eq!(
                SourceFilter {
                    audio: false,
                    video: true,
                    image: true,
                },
                repeated.source_filter()
            );
        }
    }
}
