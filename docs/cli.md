This is the raw help text for the command line interface.

## `--help`
```
Play multiple videos at once

Usage: madamiru.exe [OPTIONS] [SOURCES]... [COMMAND]

Commands:
  complete
          Generate shell completion scripts
  schema
          Display schemas that the application uses
  help
          Print this message or the help of the given subcommand(s)

Arguments:
  [SOURCES]...
          Files and folders to load. Alternatively supports stdin (one value per line)

Options:
      --config <DIRECTORY>
          Use configuration found in DIRECTORY
      --glob <GLOB>
          Glob patterns to load
      --order <ORDER>
          Playback order for any sources specified [default: random] [possible values: random,
          sequential]
      --media <TYPE>
          Media types to include for any sources specified. Defaults to all supported types. Can be
          repeated or comma-separated [possible values: audio, video, image]
      --recursive
          Include subfolders for any path sources specified
      --players <COUNT>
          Number of players to open when not loading a playlist
  -h, --help
          Print help
  -V, --version
          Print version
```

## `complete --help`
```
Generate shell completion scripts

Usage: madamiru.exe complete <COMMAND>

Commands:
  bash
          Completions for Bash
  fish
          Completions for Fish
  zsh
          Completions for Zsh
  powershell
          Completions for PowerShell
  elvish
          Completions for Elvish
  help
          Print this message or the help of the given subcommand(s)

Options:
  -h, --help
          Print help
```

## `schema --help`
```
Display schemas that the application uses

Usage: madamiru.exe schema [OPTIONS] <COMMAND>

Commands:
  config
          Schema for config.yaml
  playlist
          Schema for playlist.madamiru
  help
          Print this message or the help of the given subcommand(s)

Options:
      --format <FORMAT>
          [possible values: json, yaml]
  -h, --help
          Print help
```
