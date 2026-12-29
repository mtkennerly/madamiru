## v0.8.0 (2026-12-29)

* Added:
  * You can now disable audio, video, and/or images per source in a playlist.
    On the CLI, you can pass `--media audio` to enable only that media type.
  * You can now temporarily disable individual sources in a playlist.
  * You can now enable subfolder recursion for plain path sources.
    On the CLI, you can pass `--recursive` to enable this.
  * CLI: You can now pass `--players <COUNT>` to open multiple players on launch.
  * Number inputs now have plus/minus buttons and support up/down arrow keys, in addition to editing directly as text.
  * You can now set the theme to `System` to match the computer's light/dark mode.
* Changed:
  * Idle players are now hidden instead of taking up space when a group has fewer media items than player slots.
  * Sequential sources now use case-insensitive natural sorting (e.g., `ep2` before `ep10`).
  * The Mac download is now packaged as `Madamiru.app` for more standard integration.
    To use the CLI, run `Madamiru.app/Contents/MacOS/Madamiru` (or symlink it into your `PATH`).
  * When the config file is invalid, the application now asks whether to initialize default settings or exit.
    Previously, it would automatically reset to default.
  * When GStreamer is unavailable, the error dialog now includes a button to open the GStreamer download page.
  * Player hover overlays now use top/bottom edge gradients and a compact center pill
    instead of dimming the entire media area.
* Fixed:
  * The UI could freeze or become choppy while loading media or scanning large/network folders.
  * Setting minimum animation loops to 0 in settings no longer reverts to the previous value when closing the modal.
  * On Windows, RivaTuner Statistics Server (RTSS) no longer hooks into Madamiru to show its overlay by default.
  * On Windows, a console window no longer briefly flashes when the application starts.
  * On Windows, Madamiru can now find GStreamer via its environment variable or default installation folders even when it is not on `PATH`.
  * Closing the app within 1 second of editing a setting could discard the unsaved change.
  * CLI: Passing a relative path to `--config` (or an invalid `RUST_LOG` value) crashed on startup.
  * Deleting a source row while its browse dialog was open crashed when confirming the selection.
  * Improved spacing within menus.
  * Modals now resize more smoothly and don't touch the window edges.
  * Audio visualizer overrides set on a player were forgotten when switching through non-audio media (e.g., audio to video and back to audio).
  * Refreshing no longer has a chance of picking the same media twice in a row.

## v0.7.0 (2026-12-04)

* Added:
  * Support for new audio formats: AAC, AIFF, CAF, M4B, MKA, MP2, Ogg, and WebA.
  * Support for new static image formats: AVIF, Farbfeld, HDR, JPEG XL, OpenEXR, PNM, QOI, and TGA.
  * Support for new animated image formats: AVIF, JPEG XL, and WebP images.
  * Improved detection for additional video formats: 3GP, IVF, M2TS, MXF, OGV, RealMedia, and TS.
  * Visualizers for audio files, including 9 built-in visualizers
    and support to provide your own custom ones in WGSL.
  * You can now set a source to sequential mode rather than random.
    Any media from that source will be played in path/name order.
    On the CLI, you can also pass `--order sequential`.
* Changed:
  * On Windows, the application can now load with video support disabled
    when GStreamer is not installed.
    Previously, it would just crash because of missing DLLs.
  * The light theme is now less blinding.
* Fixed:
  * If a file is renamed or deleted, it will now be skipped automatically
    instead of getting stuck on an error message until you refresh.
  * TypeScript (`.ts`) files are no longer misidentified as MPEG-TS video.
  * Previously, the first media selected would tend to be the same
    due to the order in which the application would scan your files.
    Now, the scan order is properly randomized (excluding sequential sources).

## v0.6.0 (2026-11-21)

* Added:
  * Support for Opus audio files.
  * GIF/APNG: You can now seek and jump through the animation frames.
  * GIF/APNG: You can now set a minimum number of animation loops.
    Animated images will play until both the minimum loops and minimum seconds are satisfied.
  * Updated translations, including support for Italian.
    (Thanks to contributors on the [Crowdin project](https://crowdin.com/project/madamiru))
* Fixed:
  * M4A audio files could be misinterpreted as video,
    resulting in a "failed to get media capabilities" error from GStreamer.
  * GIF/APNG: Pausing stays on the current frame instead of resetting to the first frame.

## v0.5.0 (2026-10-14)

* Added:
  * Fullscreen mode (press `F` or `F11`).
  * Option to disable border around each media.
  * Options to customize the amount of padding in the application.
* Fixed:
  * Unmuting videos did not work consistently on some systems.
    ([Contributed by thearialume](https://github.com/mtkennerly/madamiru/pull/13))

## v0.4.1 (2025-12-14)

* Fixed:
  * Crash when using the left arrow key to step earlier than the start of the media.

## v0.4.0 (2025-12-12)

* Added:
  * Support for animated PNG images.
* Fixed:
  * Text can now be entered using input method editors.
* Changed:
  * The Mac release is now compiled on Mac OS 14 (ARM) instead of Mac OS 13 (Intel)
    because of [a change by GitHub](https://github.com/actions/runner-images/issues/13046).
  * Updated translations.
    (Thanks to contributors on the [Crowdin project](https://crowdin.com/project/madamiru))

## v0.3.0 (2025-08-06)

* Added:
  * There is now a "synchronize" toggle (link icon in the top bar),
    which synchronizes play/pause/seek events for all media of the same category
    (image, audio, video).
  * Each grid now has an icon to view the available media for its configured sources.
  * Several actions now have keyboard shortcuts.
    For more information, [click here](/docs/help/keyboard-controls.md).
  * You can cycle through grids or individual players with the tab key
    and then use keyboard controls on that selection.
* Changed:
  * In the top bar, the playlist actions are now grouped together in a submenu.
* Fixed:
  * Glob sources did not load correctly.
    This was related to v0.2.1's incremental media loading behavior.
  * CLI: When a source was specified, you had to click "add player" for media to start playing.
  * If you tried to add another player when no more media was available,
    the playlist would still be marked as having unsaved changes.
  * If you tried to load an invalid playlist,
    the original playlist would no longer be marked as having unsaved changes.

## v0.2.1 (2025-07-22)

* Fixed:
  * When loading a playlist,
    the application would wait until all sources were scanned before playing any media,
    which could take a while for large collections or slow network folders.
    Now, it will play media as each file is scanned.
* Changed:
  * If the `WGPU_POWER_PREF` environment variable is not set,
    then Madamiru will automatically set it to `high` while running.
    This has fixed application crashes on several users' systems,
    but is ultimately dependent on graphics hardware and drivers.
    If you experience any issues with this, please report it.
  * The standalone Linux release is now compiled on Ubuntu 22.04 instead of Ubuntu 20.04
    because of [a change by GitHub](https://github.com/actions/runner-images/issues/11101).
  * Previously, when loading a playlist,
    if there weren't enough media to fill all of the configured grid slots,
    the application would automatically remove slots that it couldn't fill.
    However, now that slots are filled one-by-one in case the media scan is slow,
    we don't know right away if there's enough valid media to fill all slots.
    Therefore, empty slots will now stay on the grid,
    and you can either remove them manually or reconfigure your sources.
  * Updated translations.
    (Thanks to contributors on the [Crowdin project](https://crowdin.com/project/madamiru))

## v0.2.0 (2025-03-26)

* Added:
  * When the app can't detect a file's type,
    it will try checking the system's shared MIME database (if available on Linux/Mac),
    and then further fall back to guessing based on the file extension.
  * Partial translations into Brazilian Portuguese, French, German, and Polish.
    (Thanks to contributors on the [Crowdin project](https://crowdin.com/project/madamiru))
* Changed:
  * The app previously used a known set of supported video formats and ignored other video files.
    However, since the exact set depends on which GStreamer plugins you've installed,
    the app will now simply try loading any video file.
  * Application crash and CLI parse errors are now logged.
* Fixed:
  * The `crop` content fit now works correctly for videos.
    Previously, it acted the same as `stretch`.
  * If you drag-and-dropped multiple files into the window
    while there was more than one grid open,
    only one of the files would be inserted into the grid that you selected.
  * If a video is still being downloaded while you watch it,
    the video duration will update as the download continues.

## v0.1.0 (2024-12-12)

* Initial release.
