# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.22.0](https://github.com/instantOS/instantCLI/compare/v0.21.0...v0.22.0) - 2026-12-25

### Added

- add previews and padded menus to backup setup

### Other

- fix builds

## [0.21.0](https://github.com/instantOS/instantCLI/compare/v0.20.0...v0.21.0) - 2026-12-25

### Breaking changes

- Regenerate the system_info table in saved configs. The cpu_vendor field replaces has_amd_cpu and has_intel_cpu. Bump the resume schema to invalidate incompatible checkpoints.

### Added

- let instantWM own its preferences
- add sorting and controller shortcuts to setup picker
- share gamepad input and add Yazi controller support
- resolve dependency commands during ensure
- add mise backend and UMU dependency pilot
- add Mise fallbacks for bundled tools
- group ins shortcuts in dedicated Steam collection
- add shortcut management submenu and safe Steam sync
- show detailed scrollable shortcut sync results
- show spinner while restarting Steam
- show structured launch command previews
- launch Steam menu fullscreen in Game Mode
- create initial backup when adding a game
- add Kitty dependency with MISE fallback
- ensure Kitty when adding menu shortcuts
- add scoped optional dependency prompts

### Changed

- simplify menu selection, ownership and status options
- represent clone access with one mode and reject conflicting flags
- use a single CPU vendor for detection and package selection
- rename install tests to dependency probes
- model package specs per manager
- extract Steam collection sync submodule
- make raw launch commands authoritative
- simplify Steam shortcut mutation results

### Fixed

- clarify discovery previews and verify save matches
- make rename and move reject folder destinations
- set GPG_TTY for pass subprocesses
- bundle supported fzf in AppImage and avoid retry loop
- size preview rules to the pane on narrow terminals
- prevent invalid transcript timing and unrelated cue edits
- plan dual-boot layouts and verify filesystem sizes before shrinking partitions
- honor encryption across destination selection and tracked updates
- enforce mutually exclusive picker and list modes
- report current and legacy services independently of dependencies
- share session settings across setup, package selection and summaries
- preserve explicit Steam shortcut app IDs
- only suggest Steam for known app IDs
- discover Junk Store Epic prefixes
- allow universal package fallbacks on immutable systems
- show and manage menu Steam and desktop shortcuts
- shell-quote Mise tool specs in install hints
- exclude system installers on immutable systems
- preserve resolved Flatpak arguments and Mise paths
- keep Steam shortcuts with distinct app IDs
- scan Epic save candidates across prefixes and confirm uncertain matches
- keep Steam-launched menu attached to terminal
- refresh menu shortcut during Steam sync
- strip deleted suffix from resolved executable path
- update instantos-terminal for Konsole compatibility
- recover from missing fzf under minimal PATH
- hydrate PATH from MISE for minimal launchers
- clear Steam preload from preview processes
- remove decorative gaps on compact terminals
- reap detached terminal helpers in Steam menus
- lazygit bootstrapping

### Other

- better new game experience
- isolate polkit tests from the graphical session
- bump stuff
- make preview assertions independent of terminal width
- Add launcher-specific configuration actions to the game menu
- steam shortcut sync planning mode
- fix token thingy

## [0.20.0](https://github.com/instantOS/instantCLI/compare/v0.19.0...v0.20.0) - 2026-12-08

### Added

- mark and hide added games in discovery menu
- support the Lichii emulator
- Warn when the running kernel needs a reboot

### Fixed

- outdated test
- android compilation and changelog processing

### Other

- rename game menu entry
- init controller support for menus
- Refresh terminal choices while checking game backups
- delete gemini md
- Expose live choice row payloads
- Unify game setup and keep background work off the terminal
- Keep background restic out of the terminal foreground group
- Remove em dashes from menu and prompt text
- Support section separators in live choice menus
- Polish game setup rows and split frame construction
- Make setup previews read as steps, not errors
- fix outdated test
- Add remove from tracking to the game menu
- Refresh notification and clipboard history menus live
- Report game restore results at the caller
- Clarify game save setup and sync guidance
- Update the local game chooser as discovery runs
- Speed up pacman removal cascade previews
- Show orphaned state in installed package previews
- Sort installed Pacman packages by size on demand
- more sorting options

## [0.19.0](https://github.com/instantOS/instantCLI/compare/v0.18.0...v0.19.0) - 2026-12-04

### Added

- allow non-interactive --repo/--subdir for add
- add per-game Sync Now action with live preview
- improve Windows executable selection menu

### Changed

- cache and streamline Ludusavi manifest scans
- parallelize launcher save discovery

### Fixed

- prevent restores to unmounted save drives
- protect sensitive selections and migrate capture safely
- run previews and bindings with Bash
- make open save directory fail loudly and use the current terminal

### Other

- select menu rows by label
- Show directory status through unit-aware summary
- better password add UX

### Changed

- clear copied pass secrets from the clipboard after a configurable timeout
- mark copied pass secrets as sensitive on X11 and Wayland (Wayland secret copying requires wl-clipboard 2.3+)
- start clipboard capture reliably after login and across X11/Wayland switches
- migrate clipboard capture to a single service

## [0.18.0](https://github.com/instantOS/instantCLI/compare/v0.17.0...v0.18.0) - 2026-11-28

### Added

- offer Git initialization during setup
- add OTP entries from clipboard
- add flat-list shortcuts and rename tree view
- add explicit interactive menu command

### Changed

- call usage-based ranking "Smart"
- split menu code and fix rename safety
- rename primary entry action
- split long orchestrators into named phases
- share SessionAnswers across install layers

### Fixed

- keep diagnostics menu alive and clarify results
- reject invalid OTP secrets before storing them
- generate TOTP codes locally instead of using pass-otp
- clarify remediation and harden check runs
- build escalated batch fix command explicitly

### Other

- fix pass otp input
- ins pass settings niceties
- detect unchanged passwords
- fix default-no confirmation and isolate host side effects
- remove unneeded crap
- fix cutting words

## [0.17.0](https://github.com/instantOS/instantCLI/compare/v0.16.0...v0.17.0) - 2026-11-27

### Added

- reuse an existing home partition
- sort notification center with Ctrl+S
- add default_no option
- use native fzf preview word wrapping
- offer a back row in the sort chooser
- add ctrl-a shortcut in edit browser
- improve menu icons, colors, and navigation
- add file import and lazygit shortcut
- add Ctrl-S sort menu
- keep entry focus when entering edit mode
- move entries between password store folders
- add instant menu mode
- add guided first-run setup

### Changed

- extract reusable sort chooser
- remove dead empty-state branch
- prepare and resume disk storage in the Disk step

### Fixed

- default destructive prompts to No
- require explicit update confirmation
- make repository removal confirmations safe
- preserve Wayland output modes in layout presets
- select NVIDIA drivers by GPU family
- fall back to ordinary preview wrapping on older fzf
- default edit browser sorting to alphabetical
- protect existing stores during guided setup

### Other

- bump stuff
- update bundled restic and rclone
- make unread toggleable in ins notify

## [0.16.0](https://github.com/instantOS/instantCLI/compare/v0.15.1...v0.16.0) - 2026-11-24

### Added

- expose noninteractive dual-boot discovery

### Fixed

- long standing xdg bug workaround
- guide game launches through backup dependency setup
- improve installer navigation and partition previews
- support installation from Ubuntu live media
- ins video cutting out words
- tests

### Other

- Add Artix installation support and separate wizard availability from relevance
- Resolve installer compatibility during immutable plan construction
- Fix OpenRC shell quoting and saved mirror fallback
- Refactor screen recording modules and guard audio cleanup
- Refactor dot reset flow and repository action menus
- improve ins open menu
- add graphical ins open
- fix placeholder thingy
- add execute to ins open
- sanity check for open
- frecency for ins open binaries
- bump
- add agent friendly installer editing
- clippy happy
- Prepare live installer keyrings and isolate test fixtures
- ins open retain ability to set itself as default
- proper clearvoice progress reporting
- init frecency sorting for games
- prettier game setup
- remove unused code and stale lint allowances
- publish ins and ins-bin to the AUR

## [0.15.1](https://github.com/instantOS/instantCLI/compare/v0.15.0...v0.15.1) - 2026-11-16

### Fixed

- restore android compat

### Other

- bump deps
- allow editing clipboard contents
- fix missin testing dep

## [0.15.0](https://github.com/instantOS/instantCLI/compare/v0.14.24...v0.15.0) - 2026-11-16

### Breaking changes

- scratchpad commands accept argv after --. Use --shell-command for shell scripts instead of --command.

### Added

- support apk in settings on Alpine and postmarketOS
- deal with busy package managers
- add bluetui settings entry
- install from foreign hosts through a verified bootstrap
- add shared-menu open-with picker and MIME frecency

### Changed

- split keyhelp into focused modules
- share conversion logic and repository display helpers
- split install summary into facts and renderers
- stream preferred open-with applications before full discovery
- open file picker before MIME detection finishes

### Fixed

- better error messages for default links
- improve assist recording reliability and clipboard persistence
- restore good game output
- add proper postmarket OS deps
- unify serialization
- allow changing partitioning method after cfdisk
- reset targets to current repository sources
- bootstrap shell during installation
- unify preview layout and guard padded menu submissions

### Other

- add apk release workflow
- add postmarket os instructions
- Add TTY font selection to appearance settings
- Restore game sync feedback and avoid redundant restores
- fix
- optimize game sync perf
- Unify terminal launches with instantos-terminal
- Handle package database contention across uninstall backends
- Fix KWin scratchpad status and restore emulator menu help
- Add terminal launcher mode and initial search queries
- Wait for APK locks and offer retries for dependency installation
- sync PKGBUILD version
- fix polkit agent startup
- Fix parsing generated video cue references
- bump
- Harden audio cut refinement and validate retained speech
- update agents md
- audio stuff
- Improve video speech review, download progress, and voice mastering
- Refactor dotfile status rendering and game action menus
- allow uninstalling multiple flatpaks
- move IPC stuff to shared crat
- improve hashing speed
- make game previews async
- add ability to defer game save setup
- better backup prompts
- fetch instantos-ipc from git
- refactor menu server and ensure request cleanup
- fix scratchpad invalid name thing
- remove redundant default hints
- fmt
- remove unneeded old research
- deslop readme
- better readme
- nicer transcription process
- fix CI revealed bugs
- replace release-plz with GitHub release PR workflow

## [0.14.24](https://github.com/instantOS/instantCLI/compare/v0.14.23...v0.14.24) - 2026-10-24

### Added

- show a tray indicator during assist screen recording
- add display subcommand

### Fixed

- postmarket
- match recording tray stop behavior and instantWM styling
- encrypted grub theming and password
- better welcome UI
- instantWM dependencies
- unreadable tty text
- live iso bootstrap problem
- console mode selections hard to view
- add nerd font fallback icons

### Other

- Discover PCSX2 games independently of memory-card ownership
- Keep PS2 save histories per card and support safe group migration
- Implement shared save ownership and automatic newest-save sync
- simplify appimage scanning
- unify game discovery and emulator launcher handling
- bump
- Merge branch 'dev' of github.com:instantOS/instantCLI into dev
- pass
- Discover console fonts and persist portable installer font snapshots
- Add installer console font picker with live previews and persistence
- Bootstrap instantOS signing key offline and add Doctor repair
- activate npm
- init npm js support
- bump stuff
- Use persistent UUIDs for freshly formatted swap in fstab

## [0.14.23](https://github.com/instantOS/instantCLI/compare/v0.14.22...v0.14.23) - 2026-09-30

### Fixed

- fix zig setup

### Other

- Refuse foreign source hosts before arch exec writes state or disks
- Allow target disk answer validation during chroot re-entry
- Create the install log directory on live media

## [0.14.22](https://github.com/instantOS/instantCLI/compare/v0.14.21...v0.14.22) - 2026-09-30

### Fixed

- test bug

## [0.14.21](https://github.com/instantOS/instantCLI/compare/v0.14.20...v0.14.21) - 2026-09-30

### Fixed

- fix ghostty image previews
- instantWM wayland stuff
- freeze screenshot on other backends

### Other

- Merge branch 'dev' into feature/non-live-install
- require declared provider outputs
- more explicit data providers
- Document string_value contract and mark code for review
- Test flathub remote detection without touching the system
- Clean up downloaded questions config after the OS installer exits
- Warn when a selected game save path is very large
- Handle stale session environments in clipboard services
- Add X11 clipboard capture with cliphist
- bluetooth arch install gate
- make freeze borderless

## [0.14.20](https://github.com/instantOS/instantCLI/compare/v0.14.19...v0.14.20) - 2026-09-20

### Added

- dry run for install script

### Fixed

- optimize install size and duration
- flaky ssh key test

### Other

- bette support for hand-written configs
- add profiling, human written config support and optimize plymouth

## [0.14.19](https://github.com/instantOS/instantCLI/compare/v0.14.18...v0.14.19) - 2026-09-19

### Added

- add more wallpaper sources

### Fixed

- fix keyboard variant UX

### Other

- Merge branch 'dev'
- add wallpaper fallback chain
- add best effort command support in `ins arch`
- add keyboard variant support

## [0.14.18](https://github.com/instantOS/instantCLI/compare/v0.14.17...v0.14.18) - 2026-09-18

### Other

- Support instantWM display configuration on both backends
- unify policy
- more solid reporting
- more solid setup UX
- better game setup flow
- use explicit values in assist menus
- better emoji assist

## [0.14.17](https://github.com/instantOS/instantCLI/compare/v0.14.16...v0.14.17) - 2026-09-16

### Added

- bump

### Fixed

- raise glibc
- fix bash

### Other

- dedupe stuff, fix nerd font usage

## [0.14.16](https://github.com/instantOS/instantCLI/compare/v0.14.15...v0.14.16) - 2026-09-16

### Fixed

- help not working on instantmenu stuff

### Other

- add shared key
- parallelize more
- artifact name matrix
- parallelize builds
- attempt toolchain install fix

## [0.14.15](https://github.com/instantOS/instantCLI/compare/v0.14.14...v0.14.15) - 2026-09-16

### Added

- *(arch)* prevent duplicate installations with config fingerprints
- add wallpaper `ins assist` stuff

### Fixed

- fix logging issues
- more solid user creation flow
- fix dual boot and test portability
- better installer validation
- add missing fzf arg combinations
- combinatorial explosion in fzf wrapper methods
- preselect previous answers on revisiting questions
- wipe stuff before formatting
- prettier look in tty/live iso

### Other

- sync PKGBUILD version
- release v0.14.15
- init better logging menu
- add foreign user ssh key editing
- add copy button to ssh key settings
- unify validation stuff
- dedupe stuff
- way more typesafe `ins arch`
- safer ins arch
- less representable invalid state
- better model stuff
- default suggested_answer to a step's declared default
- consolidate step helper thingy
- better suggestion architecture
- better installer log handling
- Merge branch 'annotate-more' into dev
- implement padded streaming
- simplify fzf stuff
- add none option for display manager
- dedupe theme
- Merge pull request #166 from instantOS/release-plz-2026-09-04T20-33-51Z
- bump stuff
- migrate to actions runners
- improve async startup time
- more memoization
- optimize launch speed
- bump stuff
- loads of deduping
- make invalid state inexpressible
- menu feature parity
- more consistent imports
- refactor duplications
- fzf choice method
- add ins menu keybind support
- add frecency and ins menu streaming

## [0.14.15](https://github.com/instantOS/instantCLI/compare/v0.14.14...v0.14.15) - 2026-09-15

### Added

- *(arch)* prevent duplicate installations with config fingerprints
- add wallpaper `ins assist` stuff

### Fixed

- fix logging issues
- more solid user creation flow
- fix dual boot and test portability
- better installer validation
- add missing fzf arg combinations
- combinatorial explosion in fzf wrapper methods
- preselect previous answers on revisiting questions
- wipe stuff before formatting
- prettier look in tty/live iso

### Other

- init better logging menu
- add foreign user ssh key editing
- add copy button to ssh key settings
- unify validation stuff
- dedupe stuff
- way more typesafe `ins arch`
- safer ins arch
- less representable invalid state
- better model stuff
- default suggested_answer to a step's declared default
- consolidate step helper thingy
- better suggestion architecture
- better installer log handling
- Merge branch 'annotate-more' into dev
- implement padded streaming
- simplify fzf stuff
- add none option for display manager
- dedupe theme
- Merge pull request #166 from instantOS/release-plz-2026-09-04T20-33-51Z
- bump stuff
- migrate to actions runners
- improve async startup time
- more memoization
- optimize launch speed
- bump stuff
- loads of deduping
- make invalid state inexpressible
- menu feature parity
- more consistent imports
- refactor duplications
- fzf choice method
- add ins menu keybind support
- add frecency and ins menu streaming

### Changed

- breaking: `ins dot alternative` now uses subcommands instead of flags (`browse`, `list`, `reset`, `set <path> <repo[/subdir]>`, `create`); contradictory flag combinations are no longer silently resolved by precedence
- breaking: `ResizeInfo.can_shrink`/`min_size_bytes`/`reason` replaced by a `Shrinkability` enum so "shrinkable but minimum unknown" is explicit instead of a `bool`/`Option` pairing that consumers interpreted differently
- breaking: installer TOML now stores stable machine values such as `automatic`, `dual_boot`, and `manual` instead of partitioning menu labels; old answer files are intentionally unsupported
- installer execution now validates wizard answers into a typed `InstallPlan`; storage strategies and filesystem-specific options are represented structurally so invalid combinations cannot reach destructive operations
- installer identities, secrets, locales, timezones, keymaps, and device paths now cross into execution as validated domain types; unsafe password delimiters and path traversal are rejected before installation starts

## [0.14.14](https://github.com/instantOS/instantCLI/compare/v0.14.13...v0.14.14) - 2026-09-04

### Added

- support `ins menu` streaming

### Fixed

- fix image previews
- fix keybind support
- fix picker types
- refactor huge doctor function
- replace kill invocation

### Other

- notify and clip keybinds and streaming keybinds
- refactor fzf stuff
- overhaul keybinds rendering
- add keybind support
- bump stuff
- consolidate types
- refine menu result types
- refactor menu concepts
- remove claude md

## [0.14.13](https://github.com/instantOS/instantCLI/compare/v0.14.12...v0.14.13) - 2026-09-03

### Added

- better model non-question steps in install wizards

### Fixed

- fix command edit buttons
- fix autostart, copy thingy and streaming suggestions
- non fatal game launches when another one is missing
- fix instantwm monitor settings

## [0.14.12](https://github.com/instantOS/instantCLI/compare/v0.14.11...v0.14.12) - 2026-08-31

### Added

- better header styling
- better menu styling with icons

### Fixed

- fix lightdm config editing
- fix install resuming
- fix summary
- fix instantassist icons
- fix pkgbuild
- fix stuff
- fix allow_multiple

### Other

- Merge branch 'dev'
- unify locale handling
- unify config editing
- improve install script tests
- refactor question engine
- improve question architecture, fix oversights
- more solid question invalidation
- rewrite setup flow
- dont trigger releases on non release paths
- Merge branch 'main' of github.com:instantOS/instantCLI
- minor fixes
- refactor install script
- merge install script
- rainbow thingy
- add logo anim
- remove redundant setting
- rename arg

## [0.14.11](https://github.com/instantOS/instantCLI/compare/v0.14.10...v0.14.11) - 2026-08-25

### Fixed

- fix tty a assist slider
- fixes
- fixes
- fix mount message color
- fix new instantMENU

### Other

- bump stuff
- add menu server toast
- add `ins menu toast`
- add instantmenu menu backend
- switch to hyprpaper

## [0.14.10](https://github.com/instantOS/instantCLI/compare/v0.14.9...v0.14.10) - 2026-08-23

### Added

- add hyprland support for keyhelp

### Fixed

- fix repo add menu not showing file path
- fix some menus not following best practices, make keyhelp prettier
- fix keyhelp appearance
- fix back state for keyhelp
- fix keyhelp

### Other

- switch to hyprpaper
- fmt
- rework hyprland lua thingy
- bump stuff
- make compatible with new hyprland
- new instantmenu
- rank heuristic
- add extra keyhelp keywords
- async and better practice previews for keyhelp
- prettier key help
- init keyhelp
- refactor large arg groups
- proberoot struct

## [0.14.9](https://github.com/instantOS/instantCLI/compare/v0.14.8...v0.14.9) - 2026-08-14

### Fixed

- fix gdm session name
- fix normalizer
- fix timing issues
- fix timing issue
- fix granite driver
- fix joke assist

### Other

- sync PKGBUILD version
- release v0.14.8
- make autostart ensure notification daemon
- auto launch live iso autostart if necessary
- install pre-flight checks
- Merge branch 'dev' of github.com:instantOS/instantCLI into dev
- remove dead code
- add help submenus
- refactor old video systems
- type safe ffmpeg graph
- eq
- get rid of audio popping issue
- Merge branch 'dev'
- better conflict resolution

## [0.14.9](https://github.com/instantOS/instantCLI/compare/v0.14.8...v0.14.9) - 2026-08-14

### Fixed

- fix gdm session name
- fix normalizer
- fix timing issues
- fix timing issue
- fix granite driver
- fix joke assist

### Other

- make autostart ensure notification daemon
- auto launch live iso autostart if necessary
- install pre-flight checks
- Merge branch 'dev' of github.com:instantOS/instantCLI into dev
- remove dead code
- add help submenus
- refactor old video systems
- type safe ffmpeg graph
- eq
- get rid of audio popping issue
- Merge branch 'dev'
- better conflict resolution

## [0.14.8](https://github.com/instantOS/instantCLI/compare/v0.14.7...v0.14.8) - 2026-08-08

### Fixed

- fix normalizer
- fix menu chord navigation state tracking

### Other

- Migrate workflows to Blacksmith
- init clearvoice enhancer
- rename preprocessor
- add Granite ASR backend via transcribe.cpp
- dedupe video module copy-paste
- remove duplication from previewriter
- dedupe game disco
- remove old xsetroot instantwm command
- clippy
- better instantwm ins assist
- bump stuff
- dedupe wayland copying
- fmt
- Merge pull request #157 from instantOS/release-plz-2026-07-22T21-01-58Z
- bette git repo preview
- clippy
- better chord menu columns
- nicer looking package installation headr
- init better looking key chord menu
- rework fzf api

## [0.14.7](https://github.com/instantOS/instantCLI/compare/v0.14.6...v0.14.7) - 2026-07-26

### Added

- init ins clipboard

### Fixed

- fix clip mismatch error
- fix clipmenu target thingy
- fix instantWM scratchpad sizing
- fix daemon installation
- fix instantWM integration

### Other

- enhance ins clip performance
- init ins clip settings menu
- make ins clip preview use preview builder, and do syntax highlighting
- init better ins clipboard previews
- add package installed status to preview
- cleaner TUI UX
- TUI fixes
- improve ins notify TUI
- more ins notify features
- ins notifiy fixes
- init ins notify feature
- Merge branch 'dev' of github.com:instantOS/instantCLI into dev

## [0.14.6](https://github.com/instantOS/instantCLI/compare/v0.14.5...v0.14.6) - 2026-07-20

### Fixed

- fix mktemp installation
- fix archinstall.sh
- fix escalation and installer opening

### Other

- add dev install package arg
- Make sure ins arch install is run in a terminal

## [0.14.5](https://github.com/instantOS/instantCLI/compare/v0.14.4...v0.14.5) - 2026-07-11

### Fixed

- fix pkgbuild
- fix steam otp

### Other

- Merge branch 'dev'
- fmt

## [0.14.4](https://github.com/instantOS/instantCLI/compare/v0.14.3...v0.14.4) - 2026-07-06

### Added

- ins arch btrfs support

### Fixed

- fix sway idle and lock
- fix weird nerd font icons
- prevent dev drift

### Other

- accellprofile for ins settings sway
- fmt
- add language specific arch deps
- fmt
- Merge branch 'dev' of github.com:instantOS/instantCLI into dev
- add gdm test
- add gdm choice
- better btrfs cleanup
- better replace
- more robust mkinitcpio parsing
- support scroll wheel for slider

## [0.14.3](https://github.com/instantOS/instantCLI/compare/v0.14.2...v0.14.3) - 2026-06-29

### Fixed

- fix home dir on bazzite

### Other

- fmt
- add ssh menu
- Merge branch 'dev' of github.com:instantOS/instantCLI into dev
- doc choose

## [0.14.2](https://github.com/instantOS/instantCLI/compare/v0.14.1...v0.14.2) - 2026-06-23

### Other

- better deletion root handling
- refactor deletion
- add support for cleaning files when deleted from dotfile repos

## [0.14.1](https://github.com/instantOS/instantCLI/compare/v0.14.0...v0.14.1) - 2026-06-18

### Fixed

- fix apt removal thingy

### Other

- inline trivial forwarding functions
- add apt support for removal cascade
- make wine save scanning more robust
- add orbit compat

## [0.14.0](https://github.com/instantOS/instantCLI/compare/v0.13.37...v0.14.0) - 2026-06-14

### Fixed

- fix pretty config
- fix ugly settings serialization
- fix file previews with huge path lengths
- fix buggy yazi/recommendation picker

### Other

- bump
- add better examples
- update docs
- add example capability
- add ins game snapshots command
- dedupe
- alias game sync

## [0.13.37](https://github.com/instantOS/instantCLI/compare/v0.13.36...v0.13.37) - 2026-06-06

### Fixed

- fix ins arch deps

### Other

- Merge branch 'dev'
- add ntfsprogs

## [0.13.36](https://github.com/instantOS/instantCLI/compare/v0.13.35...v0.13.36) - 2026-06-05

### Other

- better merge hints
- better external repo handling in CLI
- handle external repos better in root flow
- better root add dotfiles flow
- init wallpaper support for niri
- tap to click for niri
- refactor niri a bit
- unify niri and sway handling more
- improve false compositor detection
- Merge pull request #145 from instantOS/release-plz-2026-05-25T17-29-58Z
- add back button to snapshot selection
- add kooha assist
- add fastfetch preview
- add figlet to caffeine
- Merge branch 'main' into dev
- better theme preview

## [0.13.36](https://github.com/instantOS/instantCLI/compare/v0.13.35...v0.13.36) - 2026-06-02

### Other

- better external repo handling in CLI
- handle external repos better in root flow
- better root add dotfiles flow
- init wallpaper support for niri
- tap to click for niri
- refactor niri a bit
- unify niri and sway handling more
- improve false compositor detection
- Merge pull request #145 from instantOS/release-plz-2026-05-25T17-29-58Z
- add back button to snapshot selection
- add kooha assist
- add fastfetch preview
- add figlet to caffeine
- Merge branch 'main' into dev
- better theme preview

## [0.13.35](https://github.com/instantOS/instantCLI/compare/v0.13.34...v0.13.35) - 2026-05-25

### Other

- make recursive package uninstaller faster
- better recursive package uninstaller
- rename skip feature
- add password manager setting

## [0.13.34](https://github.com/instantOS/instantCLI/compare/v0.13.33...v0.13.34) - 2026-05-25

### Fixed

- fix konsole not launching

### Other

- include paths in eden shortcut
- Merge pull request #143 from instantOS/release-plz-2026-05-19T21-30-35Z
- get layout choices from instantwmctl

## [0.13.33](https://github.com/instantOS/instantCLI/compare/v0.13.32...v0.13.33) - 2026-05-20

### Fixed

- fix error messages
- fix TOCTOU
- fix misuse of fzf wrapper
- fix key test
- fix add encrypt
- fix duplication
- fix `ins dot` encryption fetching
- fix encryption bugs

### Other

- Merge pull request #142 from instantOS/release-plz-2026-05-10T13-49-34Z
- refactor tests
- add better ssh key support
- rename encryption things to be more UX friendly
- add prompt to generate identity
- rework encryption menu
- upgrade deps
- improve encryption menu UX
- improve order, code reuse and performance
- deduplicate DB operations
- deletion CLI
- init ins dot delete functionality
- make clippy happy
- more atomic writes
- do clippy suggestions
- some encryption operation hardening
- update plans
- add `ins dot menu` encryption menu
- support for configuring the age identity paths
- collapsible if chains
- some encryption hardening
- add `ins dot key identity` command
- fmt, no emojis in output
- better decrypt warning
- better warning messages
- init `ins dot key`
- init `ins dot decrypt` feature
- add `ins dot encrypt` command
- add age tests
- improve encryption support
- init encryption support
- add encryption design plan
- make delta use the deps system
- add description to installer questions
- prettier question review

## [0.13.32](https://github.com/instantOS/instantCLI/compare/v0.13.31...v0.13.32) - 2026-05-10

### Fixed

- fix test failure

### Other

- remove redundant tests

## [0.13.31](https://github.com/instantOS/instantCLI/compare/v0.13.30...v0.13.31) - 2026-05-08

### Other

- Merge pull request #140 from instantOS/release-plz-2026-05-07T10-07-15Z

## [0.13.30](https://github.com/instantOS/instantCLI/compare/v0.13.29...v0.13.30) - 2026-05-07

### Fixed

- fix completions check messing with progress bar
- fix missing deps bug

### Other

- sync PKGBUILD version
- release v0.13.30
- prettier doctor checks
- upgrade deps
- init steam orphan doctor check
- deduplicate arch setup

## [0.13.30](https://github.com/instantOS/instantCLI/compare/v0.13.29...v0.13.30) - 2026-05-06

### Fixed

- fix completions check messing with progress bar
- fix missing deps bug

### Other

- prettier doctor checks
- upgrade deps
- init steam orphan doctor check
- deduplicate arch setup

## [0.13.29](https://github.com/instantOS/instantCLI/compare/v0.13.28...v0.13.29) - 2026-05-05

### Fixed

- fix CI

### Other

- dedupe xdg dir retrieval

## [0.13.28](https://github.com/instantOS/instantCLI/compare/v0.13.27...v0.13.28) - 2026-05-04

### Fixed

- fix i3 getting sway only config
- fix unnecessary reloads
- fix messed up menus
- fix back button for warning questions
- fix resolvething bugs
- fix resolvething errors

### Other

- centralize some utils
- finish old module refactor
- make disk operations more testable
- more thorough lvm probing
- better `ins dev chroot` reports
- deduplicate `ins dev chroot`
- init ins dev chroot
- more semantic fzf improvements
- better compile time safety for fzf builder
- Merge pull request #136 from instantOS/release-plz-2026-04-27T23-02-41Z
- remove libgit2 references
- context aware menu filtering for dotfile dirs
- adjust `ins menu` for root owned dotfiles
- init support for root owned dotfiles
- better enforce deletion invariants
- add trashbin size doctor check
- simplify resolvething
- account for more resolvething edge cases
- add singleton skip reason
- add dry-run for resolvething
- more sensitive resolvething behavior
- auto resolve stversions duplicates
- add way to show ignored duplicates
- rework resolvething
- do not hardcode tmp dir, fix trash on termux
- more robust yazi handling
- add resolvething
- Merge branch 'dev' of github.com:instantOS/instantCLI into dev
- update deps

## [0.13.27](https://github.com/instantOS/instantCLI/compare/v0.13.26...v0.13.27) - 2026-04-27

### Other

- update readme
- better `ins arch` error handling
- add desktop environment question to `ins arch`
- more encapsulation
- better push handling of local only repos
- cleaner preview method
- cleaner exit
- skip repos which ignore file in menu
- earlier ignore checks
- home dir support for ins ignore

## [0.13.26](https://github.com/instantOS/instantCLI/compare/v0.13.25...v0.13.26) - 2026-04-24

### Fixed

- fix pass gui handling
- fix extra otp noise
- fix OTP behavior
- fix key issues with ins pass

### Other

- Merge pull request #134 from instantOS/release-plz-2026-04-21T17-40-57Z
- Merge branch 'dev'
- add better ins pass file filtering
- better edit thingy
- separate pass and pass menu
- better default fzf key implementation
- clean up pass
- make wine discovery more readable
- Merge branch 'dev' of github.com:instantOS/instantCLI into dev
- desloppify pass menu
- better pass CLI
- add ignore dep
- init ins dot insignore feature
- password edit menu
- prettier pass preview
- init `ins pass`
- speed up `ins launch`
- add more niri support

## [0.13.25](https://github.com/instantOS/instantCLI/compare/v0.13.24...v0.13.25) - 2026-04-21

### Fixed

- fix users with other home dirs

### Other

- handle cloudinit in hostname settings
- add hostname settings

## [0.13.24](https://github.com/instantOS/instantCLI/compare/v0.13.23...v0.13.24) - 2026-04-20

### Fixed

- fix wheel permission error
- fix swapescape for instantwm

### Other

- make ins arch more testable
- more tests

## [0.13.23](https://github.com/instantOS/instantCLI/compare/v0.13.22...v0.13.23) - 2026-04-11

### Fixed

- fix whisperx
- fix instantwmctl natural scrolling

### Other

- Merge branch 'dev' of github.com:instantOS/instantCLI into dev
- consolidate instantwm helper

## [0.13.22](https://github.com/instantOS/instantCLI/compare/v0.13.21...v0.13.22) - 2026-04-10

### Other

- Merge pull request #130 from instantOS/release-plz-2026-04-09T18-23-28Z
- Merge branch 'main' of github.com:instantOS/instantCLI
- add vendored deps to appimage

## [0.13.21](https://github.com/instantOS/instantCLI/compare/v0.13.20...v0.13.21) - 2026-04-09

### Fixed

- fix test
- fix sudo settings on non-wheel systems

### Other

- add swap escape setting for instantwm
- init german support for `ins video`
- create instantwm config if not present
- init instantwm setup support

## [0.13.20](https://github.com/instantOS/instantCLI/compare/v0.13.19...v0.13.20) - 2026-04-07

### Fixed

- fix scanner for more games

### Other

- add file picker mock
- init new mock system
- better add UX
- add executable kind to launch builder
- better file picker UX
- add umu dep checking
- add open save dir feature
- better UX for file prompts
- better UX
- better display labels
- improve preview
- better display settings previews
- init support for display settings on hyprland
- split games add.rs
- add directory scanner to menu
- async game save previews
- support root placeholder
- find more epic games

## [0.13.19](https://github.com/instantOS/instantCLI/compare/v0.13.18...v0.13.19) - 2026-04-03

### Fixed

- fix icon formatting

### Other

- Merge branch 'main' into dev
- share more appimage logic
- better finder
- recommend eden paths
- better launcher recommendations
- unify more selection logic
- handle existing games better
- better start path
- less side effects in discovery
- refactor launch command builder
- better command builder

## [0.13.18](https://github.com/instantOS/instantCLI/compare/v0.13.17...v0.13.18) - 2026-04-02

### Fixed

- fix duplicate entry
- fix keys

### Other

- dedupe fzf builder
- refactor fzf builder
- refactor keyboard
- better `ins game` ux
- remove dead code
- improve streaming and fzf api
- proper streaming preview
- add preview cache
- cleaner streaming model
- cleaner streaming API
- add prefilled streaming option
- better add UX
- more interactive game adding experience
- add cache to `ins game discover`
- file size tiebreaker
- better userId expansion
- unify more wine streaming
- make wine discovery streaming
- init wine discovery

## [0.13.17](https://github.com/instantOS/instantCLI/compare/v0.13.16...v0.13.17) - 2026-04-01

### Fixed

- fix CI again
- fix release-plz
- fix glob
- fix streaming fzf input
- fix ticks
- fix steam
- fix instantwm detection
- fix instantwm scratchpad
- fix instantwm wayland scratchpad
- fix?
- fix changelog

### Other

- add faugus as source
- better streaming
- better scan prefix
- dedupe shiat
- better progress bar
- more speed ups
- rename add to steam
- speed up ludusavi
- steam discovery
- add filter option for discover
- make epic scanner use ludusavi
- init ludusavi scanner
- test discover
- async game discovery
- init epic games
- better instantWM json integration
- check for corrupted zsh files
- add x11 support to display settings
- add instantwmctl pointer settings
- more instantwm scratchpad improvements
- add compositor to ins arch info
- faster compositor detection
- proper instantwm detection
- instantwm wallpaper support
- instantwm wl keyboard layout support
- new instantWM integration
- doctor keyword
- update release-plz to use self-hosted
- Merge branch 'main' into dev

## [0.13.16](https://github.com/instantOS/instantCLI/compare/v0.13.15...v0.13.16) - 2026-02-24

### Other

- sync PKGBUILD version
- release v0.13.15

## [0.13.15](https://github.com/instantOS/instantCLI/compare/v0.13.14...v0.13.15) - 2026-02-23

### Fixed

- fix release thingy

## [0.13.14](https://github.com/instantOS/instantCLI/compare/v0.13.13...v0.13.14) - 2026-02-23

### Fixed

- fix release (hopefully)

### Other

- something is deeply wrong with github
- make mime preview streaming
- make package previews streaming
- init streaming preview generation

## [0.13.13](https://github.com/instantOS/instantCLI/compare/v0.13.12...v0.13.13) - 2026-02-22

### Fixed

- fix release?

## [0.13.12](https://github.com/instantOS/instantCLI/compare/v0.13.11...v0.13.12) - 2026-02-20

### Other

- better sync status

## [0.13.11](https://github.com/instantOS/instantCLI/compare/v0.13.10...v0.13.11) - 2026-02-19

### Fixed

- fix ownership issue
- fix arm build
- fix steam deck using wrong path
- fix more css
- fix video code block parsing
- fix timestamp parsing issue
- fix ffmpeg progress

### Other

- ins video preview
- init slide format
- clean up js
- better wrapping
- better looking title code blocks
- better code block scale handling
- prettier status bar
- refactor overlay filters
- use filterchain more
- init filterchain refactor
- init better ffmpeg progress bar
- remove redundant index function
- remove unused profile
- use new sourcemap
- refactor filter thingy
- cleaner categorization
- remove redundant struct
- add renderjob abstraction
- init render structure refactor
- refactor render handle
- remove redundant map
- document better
- remove old function

## [0.13.10](https://github.com/instantOS/instantCLI/compare/v0.13.9...v0.13.10) - 2026-02-17

### Fixed

- fix sync again, fix settings being slow

### Other

- add deb packaging
- dont do silly shiat
- add db index
- init lazygit command
- dedupe username validation and current_exe
- remove redundant deps
- refactor slider
- refactor all thingy
- add `ins menu all`

## [0.13.9](https://github.com/instantOS/instantCLI/compare/v0.13.8...v0.13.9) - 2026-02-17

### Fixed

- fix screen recording failure on gnome
- fix mouse sensitivity detection
- fix whisper python compat issues

### Other

- make use of message server feature
- init menu server message
- init settings assist
- add gnome keyboard settings support
- add ins doctor ssh check
- better behavior for update on non-read-only repos
- better ffmpeg handling
- some renames
- consolidate video source thingy
- consolidate frontmatter handling
- remove reduntant metadata
- structure video dims
- init timewindow refactor
- make clippy happier

## [0.13.8](https://github.com/instantOS/instantCLI/compare/v0.13.7...v0.13.8) - 2026-02-11

### Fixed

- fix back menu
- fix appimage on SteamOS game mode
- fix keywords on wide terminals
- fix termux filter

### Other

- simplify add.rs
- refactor discovery to trait
- better azahar previews
- init azahar discovery
- add duckstation previews
- duckstation discovery
- standardize some stuff
- split manager.rs
- refactor manager.rs
- clean up function names
- pcsx2 discovery
- better eden behavior
- filter already added games
- init eden discovery
- better shortcut thingy
- add emudeck pcsx2 support
- better builder
- clean up duplicates
- add to desktop feature
- remove old test
- better steam shortcut handling
- better self-update
- better flatpak manage flow
- some cleanup
- prettier doctor
- prettier flatpak menu
- better flatpak list

## [0.13.7](https://github.com/instantOS/instantCLI/compare/v0.13.6...v0.13.7) - 2026-02-10

### Fixed

- fix flatpak
- fix snap menu
- fix preview matching
- fix bugs
- fix separators

### Other

- more detailled previews
- more clear previews
- prettier snap installer
- better categorization
- prettier installable packages menu
- reinvent less menu stuff
- less unnecessary string
- consolidate fzf exit checking
- better slider builder
- remove unused code
- cleaner args
- init support for separators
- consolidate stats feature
- better video project menu
- better post render menu
- remove unneeded function
- cleaner audio resolver
- rename oddly named functions
- refactor disk execution
- refactor compiler.rs
- rename to better names
- rename dotfilerepo
- Merge branch 'dev' of github.com:instantOS/instantCLI into dev
- better builder offer behavior
- better clone behavior
- better dev previews
- init dev menu
- refactor discover_dotfiles
- refactor dotfile merge
- more sensible merge
- add keyword
- refactor snapshots
- even better snapshot preview
- better snapshot preview

## [0.13.6](https://github.com/instantOS/instantCLI/compare/v0.13.5...v0.13.6) - 2026-02-08

### Fixed

- fix mouse sensitivity
- fix video project thingy
- fix missing audio
- fix math in reels mode
- fix b-roll not playing frames
- fix sway picker
- fix toggle
- fix silence parsing
- fix plymouth application
- fix fzf wrapper
- fix yes/no menu
- fix modified detection

### Other

- init ability to remove from steam
- better previews
- ask for confirmation
- offer command removal
- better game menu setup flow
- case insensitive appimage search
- init `add to steam` support
- azahar support for ins game
- more clippy
- make use of transform abstraction
- cleaner OS detection
- make clippy happy
- less duplication
- add duckstation/mgba support to ins game launch
- init PCSX2
- update location
- init launch builder
- refactor package install
- remove unused field
- remove unused shit
- faster hashing algorithm
- better locale preview
- type safe sliders
- add ability to create a group
- better previews
- better sudo remove warning
- add sudoers setting
- more keywords, pacman cache clear option
- more refactor
- init refactor
- better normalize
- use podcast preset
- make normalization more aggressive
- improve title scaling
- init removal of separate title handling
- make b-roll distinguishable
- more b-roll tests
- change how broll works
- Merge branch 'dev' of github.com:instantOS/instantCLI into dev
- merge refactor
- better menu
- add subtitle support for standard mode
- more display traits
- better sink flow
- implement display for some enums
- better preprocessor preview
- better vidoe name conflict resolution
- better flow
- add recording option
- better menu flow
- better video preview
- video menu refactor
- restructure video menu
- change from : to @ for sources
- remove legacy frontmatter support
- init ffmpeg compile work
- more multi source support
- cli commands for multi source
- init support for multiple video sources
- file picker previews
- add path suggestions to picker
- init video menu
- init units menu
- remove dead code
- allow overlapping units
- refactor flatpak installer
- add unit support to `ins status`
- refactor grub handling
- refactor mkinitcpio requirements
- add flatpak dep
- refactor ask command
- init detection of existing answers
- move out previews
- more consistent error handling
- make ins arch use correct wrapper
- init review menu previews
- better settings location
- remove old mod
- better positioning
- init screen freeze thingy
- refactor recording source settings
- refactor ins assist mode generation
- refactor sway setup
- refactor dotfile source detection
- refactor keychord TUI
- refactor yazi run
- more keywords
- better snap search
- Merge branch 'dev' of github.com:instantOS/instantCLI into dev
- init snap support
- refactor swapescape and args
- refactor mirror
- add ability to mirror
- init better x11 mirroring
- init X11 support for display mirror
- add x11 support for screen recordings
- init ffmpeg dep
- better lang preview

## [0.13.5](https://github.com/instantOS/instantCLI/compare/v0.13.4...v0.13.5) - 2026-01-29

### Fixed

- fix audio source building
- fix sway bug
- fix mixed previews

### Other

- better naming
- better audio source settings
- add recording framerate setting
- recording refactor
- refactor audio source handling
- add default mode
- add audio source previews
- add preview support to checklists
- better source selection
- init audio setting
- file action
- use existing utils
- init screenrecording
- better app selection preview
- init appimage management setting
- init bluetooth detection setting
- better structure
- better keyboard menu
- better previews
- add ts assist, make apply restore wallpaper
- prettier `ins arch` menu
- better xdg mime detection
- refactor preview
- actual command
- init migration away from bash previews
- better keyboard previews
- better keyboard settings

## [0.13.4](https://github.com/instantOS/instantCLI/compare/v0.13.3...v0.13.4) - 2026-01-27

### Other

- add preview wrapping for doctor

## [0.13.3](https://github.com/instantOS/instantCLI/compare/v0.13.2...v0.13.3) - 2026-01-26

### Fixed

- fix picker
- fix subdir enablement bug
- fix crash
- fix help tree order
- fix unsupported

### Other

- prettier repo select
- better args
- better structure
- better status
- better status message
- more intuitive UX
- less io
- display status in alternative picker
- better alternative flow
- init better auto option and checkbox actions
- refactor subdir actions
- better empty default handling
- better default subdir handling
- default subdirs action
- add unsupported thingy
- better help menu
- better assist help tree
- add sync all option
- better looking `ins game menu`
- better label
- better ins game previews
- better edit pattern
- better text edit helper
- refactor long functions
- refactor repo actions
- better preview
- better repo actions
- prettier preview
- check systemd

## [0.13.2](https://github.com/instantOS/instantCLI/compare/v0.13.1...v0.13.2) - 2026-01-22

### Fixed

- fix file extension detection
- fix the shell preview builder escaping
- fix repo readable action
- fix circular dependency issue

### Other

- add more common file extensions
- better archive manager setting
- better group descriptions
- improve styling
- prettier subcategory preview
- prettier color preview
- better back button preview
- add better colored wallpaper preview
- better source for gtk themes
- init faillock doctor
- skip topgrade self-update
- better looking command settings
- better bluetooth settings preview
- better repo preview
- improve self_update
- implement auto dualboot
- add doctor concurrency flag
- optimize config/db handling
- prettier confirm
- better looking confirm menu
- better disk previews
- add more previews
- previews for `ins arch` questions
- refactor `ins arch`
- more video refactor
- init video refactor
- improve mime type preview
- dot repo refactor
- refactor defaultapps

## [0.13.1](https://github.com/instantOS/instantCLI/compare/v0.13.0...v0.13.1) - 2026-01-19

### Other

- improve audio player setting

## [0.12.2](https://github.com/instantOS/instantCLI/compare/v0.12.1...v0.12.2) - 2026-01-15

### Fixed

- fix menu loop
- fix dotfile dir being hidden
- fix which

### Other

- add dotfiles to settings
- better alternative creation
- better orphan handling
- better error handling
- refactor alternative menu
- better override preview
- pick up on odd overrides
- better preselection
- better menu loop
- get rid of insane type
- make clippy happy
- more sane destination menu
- add new file tracker for alternative menu
- add better alternative menu
- better subdir menu editing
- refactor add menu
- refactor ins dot alternative
- ins dot alternative create now supports dirs
- remove redundant code
- more refactors
- remove redundant helpers
- remove redundant helpers
- better package manager abstraction
- flatpak manage setting
- refactor doctor command
- better terminology
- add back option to menu
- add alternate files option to ins dot menu
- add support for listing alternatives in directory

## [0.12.1](https://github.com/instantOS/instantCLI/compare/v0.12.0...v0.12.1) - 2026-01-14

### Other

- init fzf doctor check

## [0.11.2](https://github.com/instantOS/instantCLI/compare/v0.11.1...v0.11.2) - 2026-01-10

### Fixed

- fix empty vs invalid selection
- fix mistype crash
- fix cursor position being odd
- fix checklist
- fix responsive fzf
- fix piper
- fix json
- fix restore bug
- fix bugs
- fix header color
- fix padding
- fix overlay positioning
- fix issue

### Other

- make checklist read stdin
- init checklist
- more ansi support
- migrate some previews
- init preview builder
- better fix viewing
- prettier fix menu
- improve doctor integration
- make settings responsive
- init responsive layout for previews
- add line wrapping to messages
- add git config check
- limit buffer amount
- more friendly doctor settings
- better settings doctor integration
- add bazzite support
- add SteamOS support to `ins doctor`
- change fix list to args
- init better batch fixing
- better outpout for dot reset
- init `ins dot pull`
- less awful function names
- init completions check
- add descriptions to assist completions
- more custom completions
- add doctor name completions
- remove unnecessary loop
- init backup skipper
- add checkpoint checkout menu
- add close menu option
- better game edit dialogues
- remove wrong deprecated markers
- better display settings UX
- init fzf refactor
- better header interface
- default padding
- better header styling
- better game menu styling
- add move entry
- better init prompt
- init move game
- add setup option to menu

## [0.11.1](https://github.com/instantOS/instantCLI/compare/v0.11.0...v0.11.1) - 2026-01-03

### Other

- better edit preview

## [0.10.9](https://github.com/instantOS/instantCLI/compare/v0.10.8...v0.10.9) - 2025-12-15

### Added

- Implement scratchpad support for Gnome

### Other

- Add newline after save path in setup installation

## [0.10.8](https://github.com/instantOS/instantCLI/compare/v0.10.7...v0.10.8) - 2025-12-12

### Fixed

- fix script?
- fix signature issues
- fix settings sorting
- fix dark/light switching for GTK 3
- fix GTK4 not being reset correctly

### Other

- add fatal installer error message
- implement mirrorlist fallback
- fallback plans
- settings refactor
- simpler deduplication approach
- deduplicate restore
- add gtk menu icons setting
- better batch terminology
- refactor fzf select
- refactor dark/light mode setting
- refactor apply function
- more gtk icon light/dark theme variants
- init icon theme dark/light variants
- init new doctor check
- add 'install more' for browsers
- add 'install more' setting to default file managers
- add adapta theme
- replace outdated themes
- migrate to builder pattern for terminal launch
- unify qrcode terminal use
- further unify terminal use
- refactor terminal handling
- add network config to welcome
- better welcome app disabling experience
- add archive manager install more options
- use nerd fonts
- init `install more`

## [0.10.7](https://github.com/instantOS/instantCLI/compare/v0.10.6...v0.10.7) - 2025-12-10

### Fixed

- fix handling
- fix non-UTF8 appearing

### Other

- add batch support to flatpak installations
- make instantASSIST handle package installation decline
- remove redundant messages
- handle package installation decline
- clean up setting state computation
- batch package ensure requests
- clean up package installation flow

## [0.10.6](https://github.com/instantOS/instantCLI/compare/v0.10.5...v0.10.6) - 2025-12-10

### Fixed

- fix pacman-contrib missing
- fix instant repo order
- fix iso pacman
- fix package installation order
- fix dual boot efi dir
- fix ESP detection
- fix disk cache
- fix wrong partition being used?
- fix dual boot handling
- fix dual boot partition creation

### Other

- plans
- installmore idea
- add jank plans
- better checks
- set up default user with wallpaper
- better error management
- better error handling
- install packages earlier
- partition deletion detection
- cap swap so it's not absurd
- use largest free region instead of total space
- I hate disk stuff
- another fix?
- better json
- reduce amount of needed cowspace
- more sfdisk fixes
- switch to json
- create dualboot root in appropriate space
- account for fragmented storage
- deduplicate some stuff
- check sizes after creating partitions
- proper types for partitions
- dynamically update shrinking message
- refactor disk preparation

## [0.10.5](https://github.com/instantOS/instantCLI/compare/v0.10.4...v0.10.5) - 2025-12-09

### Fixed

- fix GPU driver installation
- fix cfdisk for resizing
- fix indent
- fix efi partition detection
- fix settings previews

### Other

- auto disk unmounting
- notify the user no resize is necessary
- handle free space appropriately
- use colored
- better messaging
- refactor dual boot verifier
- check if partition can actually be used now
- init btrfs size detection
- more nerd fonts icons
- account for unused space
- better detection of odd stuff
- improve dualboot detection
- more typesafe dualboot detection
- deduplicate checks
- threshold 10GB
- init resize_instructions
- remove custom dualboot slider
- init dualboot questions
- init UI
- remove redundant field
- add efi detection
- better output
- init dual boot detection
- make git shorthands accept git commands
- better package messaging
- init sway display check
- add qt reset setting
- add preview command to dark mode
- add moon icon
- init dark mode setting
- add instantwm interaction module

## [0.10.4](https://github.com/instantOS/instantCLI/compare/v0.10.3...v0.10.4) - 2025-12-07

### Fixed

- fix tests?

### Other

- add a bit of timestamp tolerance
- Merge branch 'dev'
- init beads
- *(beads)* commit untracked JSONL files

## [0.10.3](https://github.com/instantOS/instantCLI/compare/v0.10.2...v0.10.3) - 2025-12-07

### Fixed

- fix race condition?
- fix pacman check with temp files
- fix GTK 4 symlink handling

### Other

- make pacman checks skip non-arch
- add stale pacman dirs check
- better base distro detection
- better OS detection
- show skip hints
- add system doctor setting

## [0.10.2](https://github.com/instantOS/instantCLI/compare/v0.10.1...v0.10.2) - 2025-12-07

### Fixed

- fix spinner
- fix fixing logic
- fix colors

### Other

- add progress bar to `ins doctor`
- consolidate checking
- clean up privilege checks
- introduce checks for root-only tests
- add a fix function for SMART
- add pacman sync warning
- init drive health check
- add update check warning
- add swap check
- add fix hints for warnings
- add doctor check sorting
- better color handling
- add more statuses to doctor
- conditional check for instantOS repo
- add more doctor checks
- improve `ins arch setup`
- make sudo setup idempotent
- disable notifications on settings apply
- make user previews prettier
- sync PKGBUILD version
- release v0.9.3
- remove dead code

## [0.10.1](https://github.com/instantOS/instantCLI/compare/v0.10.0...v0.10.1) - 2025-12-06

### Other

- remove inventory crate
- make setting tree the single source of truth for setting location
- init flatpak setting

## [0.9.2](https://github.com/instantOS/instantCLI/compare/v0.9.1...v0.9.2) - 2025-12-06

### Fixed

- fix install category not showing
- fix setting entry colors
- fix instantassist error

### Other

- remove autotheming setting
- remove unused constants
- make default layout settings actually work
- better multiple choice behavior
- update agents md
- add close button to settings
- make further use of terminal utils
- deduplicate terminal logic and boolean toggles
- init welcome app
- init welcome plan
- auto generate breadcrumbs
- remove unneeded default
- test builder pattern
- use builder pattern
- add icon color override
- add back removed settings
- clean up more old files
- clean up settings which launch external commands
- remove old registry
- more cleanup
- remove old stuff
- deduplicate settings vectors
- more migration
- migrate settings UI
- migrate more settings
- migrate more settings
- migrate more settings
- init setting refactor
- add sway support for swapescape setting
- more plans
- add swapescape setting
- merge desktop and layout settings

## [0.9.1](https://github.com/instantOS/instantCLI/compare/v0.9.0...v0.9.1) - 2025-12-05

### Other

- add path displays
- refactor writable repo handling
- remove old plan
- add git convenience helpers
- display modified repos path
- adjust pkgbuild

## [0.8.6](https://github.com/instantOS/instantCLI/compare/v0.8.5...v0.8.6) - 2025-12-03

### Fixed

- *(arch)* respect kernel selection and install correct headers/drivers
- fix info assists
- fix tests
- fix a lot of warnings

### Other

- refactor custom kernel handling
- init X11 support for keyboard layouts
- init keyboard settings
- new plans
- init info assists
- clear up confusion
- clean up changelog
- init some cleanup
- better alias

## [0.8.5](https://github.com/instantOS/instantCLI/compare/v0.8.4...v0.8.5) - 2025-12-03

### Other

- add dot clone alias

## [0.8.4](https://github.com/instantOS/instantCLI/compare/v0.8.3...v0.8.4) - 2025-12-03

### Fixed

- fix CI, make default dotfile repo read-only

## [0.8.3](https://github.com/instantOS/instantCLI/compare/v0.8.2...v0.8.3) - 2025-12-03

### Fixed

- fix aliasing
- fix outline
- fix logo compositing
- fix random wallpaper
- fix swaymsg path quoting
- fix arg parsing

### Other

- init random wallpaper
- add wallpaper setting
- add dwm support for `ins wallpaper`
- X11 support for `ins wallpaper`
- make autostart apply wallpaper
- init sway wallpaper support
- init wallpaper command
- make ins dot use menu utils
- better icons
- better logging for read-only
- init read-only dotfile repos
- document stuff

## [0.8.2](https://github.com/instantOS/instantCLI/compare/v0.8.1...v0.8.2) - 2025-12-03

### Fixed

- fix ins binary conflict
- fix plymouth
- fix cfdisk sigint handling
- fix cfdisk again
- fix cfdisk

### Other

- make ins arch setup better
- ilovecandy
- add clipmenud dep
- tty is finicky
- better get_default
- add mirror shuffling

## [0.8.1](https://github.com/instantOS/instantCLI/compare/v0.8.0...v0.8.1) - 2025-12-02

### Fixed

- fix swaymsg bug
- fix mouse assist

### Other

- better icons
- refactor questions
- validate ESP partition
- make mouse accell flat
- init manual partitioning
- init mouse instantassist
- init color picker assist
- skip plymouth in minimal mode
- refactor minimal mode
- init minimal mode
- allow dynamic defaults for booleanquestions
- make lightdm question a boolquestion
- configure lightdm
- Merge branch 'dev' of github.com:instantOS/instantCLI into dev
- set GRUB theme

## [0.7.14](https://github.com/instantOS/instantCLI/compare/v0.7.13...v0.7.14) - 2025-12-01

### Other

- better password loop
- init warnings
- better inf arch info print
- add distro to `ins arch info`
- better looking `ins arch info`
- add architecture detection to instantARCH
- move more stuff to GpuKind
- add GpuKind enum
- init arch info
- add intel GPU support
- amd detection
- better vm support
- auto install drivers
- make plymouth on the default
- refactor boolean questions
- simplify initramfs handling
- init plymouth

## [0.7.13](https://github.com/instantOS/instantCLI/compare/v0.7.12...v0.7.13) - 2025-11-30

### Fixed

- fix LUKS for ins arch

### Other

- refactor repo init
- init support for stow/yadm repos

## [0.7.12](https://github.com/instantOS/instantCLI/compare/v0.7.11...v0.7.12) - 2025-11-28

### Fixed

- fix lint

## [0.7.11](https://github.com/instantOS/instantCLI/compare/v0.7.10...v0.7.11) - 2025-11-28

### Fixed

- fix scratchpad init on sway
- fix encryption not booting
- fix distro detection
- fix LUKS?
- fix logging

### Other

- increase cowspace
- init dev setup command
- init plan for devsetup
- add option to force log upload
- auto upload logs
- encryption still broken, attempt fix
- continue scrachpad refactor
- init refactor for scratchpad
- init scratchpad support for i3
- limit retry amount for pacman
- init pacman retry loop
- upload install script
- add some tests to grub config parsing
- experimental LUKS
- add password encryption question
- remove plaintext password from installation
- refactor logging
- init better logging
- Merge branch 'main' into dev

## [0.7.10](https://github.com/instantOS/instantCLI/compare/v0.7.9...v0.7.10) - 2025-11-27

### Other

- better error handling
- remove problematic test

## [0.7.9](https://github.com/instantOS/instantCLI/compare/v0.7.8...v0.7.9) - 2025-11-26

### Fixed

- fix icons

### Other

- add install script
- init "finished" menu
- improve live iso dep installation
- add missing deps

## [0.7.8](https://github.com/instantOS/instantCLI/compare/v0.7.7...v0.7.8) - 2025-11-26

### Other


## [0.7.7](https://github.com/instantOS/instantCLI/compare/v0.7.6...v0.7.7) - 2025-11-26

### Fixed

- fix setting up the pacman repo
- fix default groups
- fix chroot bug

### Other

- change state location
- better chroot state handling
- detect and deal with TTY

### Security

- security plans

## [0.7.6](https://github.com/instantOS/instantCLI/compare/v0.7.5...v0.7.6) - 2025-11-26

### Fixed

- fix requirements on live iso

### Other

- Merge branch 'main' into dev
- add live testing stuff

## [0.7.5](https://github.com/instantOS/instantCLI/compare/v0.7.4...v0.7.5) - 2025-11-26

### Other

- update os-release
- add sway
- make autostart run nvidia-settings -l
- smarter timedatectl behavior
- make dotfile cloning idempotent
- smarter user detection
- be mindful of other display managers
- init `ins arch setup`
- use localectl instead of editing /etc...
- deduplicate internet check
- init autostart command

## [0.7.4](https://github.com/instantOS/instantCLI/compare/v0.7.3...v0.7.4) - 2025-11-25

### Fixed

- fix test for containers

### Other

- Merge branch 'dev'
- make archinstall command refuse non-arch distros
- init distro detection

## [0.7.3](https://github.com/instantOS/instantCLI/compare/v0.7.2...v0.7.3) - 2025-11-25

### Fixed

- fix test for CI
- fix typos
- fix deps

### Other

- rename repo.rs
- init postinstall step
- sync PKGBUILD version
- release v0.7.2
- add step dependency system
- init bootloader step
- better chroot handling
- init config step
- init fstab step
- init base step
- init mirrorlist fetching
- improve dry run output
- better disk verification
- make RAM determine swap space
- better command runner
- init disk step
- add dry-run mode
- scaffold install execution

## [0.7.2](https://github.com/instantOS/instantCLI/compare/v0.7.1...v0.7.2) - 2025-11-25

### Other

- better chroot handling
- init config step
- init fstab step
- init base step
- init mirrorlist fetching
- improve dry run output
- better disk verification
- make RAM determine swap space
- better command runner
- init disk step
- add dry-run mode
- scaffold install execution

## [0.7.1](https://github.com/instantOS/instantCLI/compare/v0.7.0...v0.7.1) - 2025-11-25

### Fixed

- fix output

### Other

- support AUR for package installation
- more display trait'
- refactor display for bootmode
- better output
- add more disk validation
- update deps
- better icons
- better icon
- mask password
- sort annotated values
- even better annotation provider
- better annotation provider
- init annotations
- add proper keymap provider
- more icons
- add icons
- refactor very long engine function
- better question fetching system
- trigger review at the end of question asking
- add question review
- add output option
- utf
- better locale ask
- implement real time zone provider
- better requirement handling
- add proper locale asking
- make arch install require root
- init disk provider
- init data provider system
- real mirrorlist parsing
- implement going back
- add list and ask commands
- add input validation
- init arch installer
- add option to disable auphonic
- make video renderer use auphonic
- add self-update to ins update
- init update command
- refactor packages

## [0.6.12](https://github.com/instantOS/instantCLI/compare/v0.6.11...v0.6.12) - 2025-11-19

### Other

- Migrate workflows to Blacksmith
- remove redundant compilation

## [0.6.11](https://github.com/instantOS/instantCLI/compare/v0.6.10...v0.6.11) - 2025-11-19

### Fixed

- *(ci)* use cargo-ndk for android termux builds to resolve linking issues

### Other

- make self hosted
- refactor launch handle function

## [0.6.10](https://github.com/instantOS/instantCLI/compare/v0.6.9...v0.6.10) - 2025-11-19

### Fixed

- fix android compilation

### Other

- Merge branch 'dev'

## [0.6.9](https://github.com/instantOS/instantCLI/compare/v0.6.8...v0.6.9) - 2025-11-18

### Other

- Configure release-plz to include changelog in GitHub releases

## [0.6.8](https://github.com/instantOS/instantCLI/compare/v0.6.7...v0.6.8) - 2025-11-18

### Other

- better release checking
- sync PKGBUILD version
- release v0.6.7
- add xdg utils requirement

## [0.6.7](https://github.com/instantOS/instantCLI/compare/v0.6.6...v0.6.7) - 2025-11-18

### Fixed

- fix legacy fzf
- fix ignoring

### Other

- no more fzf fuckery
- more fzf debugging
- better debugging
- document deps
- better fzf fallback

## [0.6.6](https://github.com/instantOS/instantCLI/compare/v0.6.5...v0.6.6) - 2025-11-17

### Fixed

- fix termux builds
- fix install script

### Other

- add shfmt

## [0.6.5](https://github.com/instantOS/instantCLI/compare/v0.6.4...v0.6.5) - 2025-11-17

### Other

- horrible awk code to find newest working release
- init ARM support

## [0.6.4](https://github.com/instantOS/instantCLI/compare/v0.6.3...v0.6.4) - 2025-11-17

### Other

- repair debug
- refactor command handling

## [0.6.3](https://github.com/instantOS/instantCLI/compare/v0.6.2...v0.6.3) - 2025-11-17

### Other

- update agents
- init ignore command
- refactor main function
- remove old help message
- add steamOS installer

## [0.6.2](https://github.com/instantOS/instantCLI/compare/v0.6.1...v0.6.2) - 2025-11-17

### Fixed

- fix self-update

### Other

- add exec command
- Release ins version 0.6.0
- sync PKGBUILD version
- release v0.5.6

## [0.6.1](https://github.com/instantOS/instantCLI/compare/v0.6.0...v0.6.1) - 2025-11-16

### Fixed

- fix self-update

## [0.5.6](https://github.com/instantOS/instantCLI/compare/v0.5.5...v0.5.6) - 2025-11-16

### Fixed

- fix install script on ubuntu

### Other

- compat with older fzf versions
- self update
- format and sudo
- make deps cleaner
- init qr screenshotting
- add icons to assist help menu

## [0.5.5](https://github.com/instantOS/instantCLI/compare/v0.5.4...v0.5.5) - 2025-11-16

### Fixed

- fix invalid test

## [0.5.4](https://github.com/instantOS/instantCLI/compare/v0.5.3...v0.5.4) - 2025-11-16

### Fixed

- fix install script

### Other

- dynamic swaymsg reload
- switch out pactl with wpctl
- rename add to clone and make init more user friendly
- add area to pictures assist
- add notification utils
- add fullscreen assist
- add cmatrix assist
- add asciiquarium assist

## [0.5.3](https://github.com/instantOS/instantCLI/compare/v0.5.2...v0.5.3) - 2025-11-14

### Other

- improve install script
- init install script
- allow installing assist deps inside a terminal
- refactor dependency handling
- refactor slider assists
- init brightness assist
- add q to valid chord keys
- deduplicate screenshot logic
- add ocr assist

## [0.5.2](https://github.com/instantOS/instantCLI/compare/v0.5.1...v0.5.2) - 2025-11-13

### Fixed


### Other

- better key hints
- add key hints to sway
- add help message on sway
- unify dependencies and descriptions
- add password assist
- auphonic plans
- better help assist
- add help assist
- add assist sway setup command
- export instant assists as sway modes
- prevent TUI interference
- Revert "add exponential backoff"
- abstract away copying logic
- add exponential backoff
- add bruh moment
- better icons
- swap p and n assists
- init flatpak dependency system
- dedup packages
- add full screen screenshot assist
- abstract away area selection
- make imgur uploader more rusty
- refactor assist registry

## [0.5.1](https://github.com/instantOS/instantCLI/compare/v0.5.0...v0.5.1) - 2025-11-11

### Other

- screenshotpretty
- init sc assist
- add flameshot assist
- extract display server stuff
- remove unnecessary wrapper
- deduplicate terminal logic
- init more assists
- make assists tree-like
- implement playerctl assist
- init assist command

## [0.4.1](https://github.com/instantOS/instantCLI/compare/v0.4.0...v0.4.1) - 2025-11-10

### Other

- replace unsafe usage
- add menu fallback
- init fallback plans
- remove old function
- add chord support to menu server
- add chords ability from stdin
- some fixes
- init more generic chords
- init keychords

## [0.2.10](https://github.com/instantOS/instantCLI/compare/v0.2.9...v0.2.10) - 2025-11-03

### Other

- deduplicate single file logic
- init work on single file dependencies
- simplify restic handling

## [0.2.9](https://github.com/instantOS/instantCLI/compare/v0.2.8...v0.2.9) - 2025-11-02

### Fixed

- fix directory choosing for single file saves
- fix single file flow again
- fix more single file issues
- fix single file restore

### Other

- try another fix
- refactor setup
- add ability to cancel setup
- resolve single file conflicts

## [0.2.8](https://github.com/instantOS/instantCLI/compare/v0.2.7...v0.2.8) - 2025-11-01

### Other


## [0.2.7](https://github.com/instantOS/instantCLI/compare/v0.2.6...v0.2.7) - 2025-10-29

### Fixed

- fix snapshot inference
- fix compilation
- fix non-existent thing
- fix typo
- fix prompts
- fix tests
- fix single file security
- fix single file backup
- fix compilation
- *(game)* picker scope for ins game deps

### Other

- validate usernames
- make system the single source of truth for user settings
- refactor users module
- unify launch settings
- prettier settings
- implement network settings
- init network settings
- rename more settings
- more friendly setting names
- refactor handle_settings
- better multiple choice settings
- better settings serialization
- init cockpit settings
- remove old fields
- add bug md
- init editor refactor
- refactor game install
- refactor game display
- resolve game add details
- init game manager refactor
- init refactor
- more setup flow
- tests and further implementation
- init better setup
- add TODO comments
- more filegone
- init filegone
- filegone
- hacky single file fix
- make tests more silent
- debug
- init single file tests
- init supporting files as saves and deps
- fetchadd plans
- file support plans
- better deps flow

## [0.2.6](https://github.com/instantOS/instantCLI/compare/v0.2.5...v0.2.6) - 2025-10-17

### Fixed

- fix CI

## [0.2.5](https://github.com/instantOS/instantCLI/compare/v0.2.4...v0.2.5) - 2025-10-17

### Fixed

- fix typo

### Other

- yamlfmt

## [0.2.4](https://github.com/instantOS/instantCLI/compare/v0.2.3...v0.2.4) - 2025-10-17

### Fixed

- fix appimage build

## [0.2.3](https://github.com/instantOS/instantCLI/compare/v0.2.2...v0.2.3) - 2025-10-17

### Fixed

- fix appimage

### Other

- add appimage to CI
- change appimage icon
- simplify appimage
- init appimage build
- desus christ

## [0.2.2](https://github.com/instantOS/instantCLI/compare/v0.2.1...v0.2.2) - 2025-10-15

### Other

- init binstall compatibility
- add comment tests

## [0.2.1](https://github.com/instantOS/instantCLI/compare/v0.2.0...v0.2.1) - 2025-10-14

### Other

- refactor edit
- init edit implementation
- init edit command
- add cargo lock
- Merge branch 'dev' of github.com:instantOS/instantCLI into dev
- Merge branch 'dev'

## [0.1.13](https://github.com/instantOS/instantCLI/compare/v0.1.12...v0.1.13) - 2025-10-10

### Other


## [0.1.12](https://github.com/instantOS/instantCLI/compare/v0.1.11...v0.1.12) - 2025-10-09

### Fixed

- fix sorting
- fix overlay not appearing
- fix some document stuff
- fix typo
- fix description
- fix titlecard stuff

### Other

- move css to own file
- do not make overlays transparent
- init new NLE pipeline
- init new NLE
- init video render dry run
- more wine plans
- downscale overlays
- init new stats command and prerendering
- init overlay support
- improve markdown card caching
- parse separators
- init titlecard command
- improve fetch pring

## [0.1.11](https://github.com/instantOS/instantCLI/compare/v0.1.10...v0.1.11) - 2025-10-07

### Added

- change mimetype sorting to prioritize commonly used ones

### Fixed

- fix title cards
- fix render format
- fix out file
- fix typo
- fix fzf command previews and adjust defaultapps preview
- fix stuff

### Other

- plan music
- init title card generator
- document state machine
- init rendering
- video render CLI
- init video document parsing
- ignore testing file
- add output args
- ignore webm
- init whisper transcription
- init video feature
- video plans
- init wineprefix plans
- add confirm dialog for adding game save paths
- refactor settings menu logic
- init icons for default settings
- make mime type settings faster
- init default apps setting
- make strings selectable
- add new plan
- remove
- remove further
- only dependency folders for now
- more dependency stuff
- deps display
- game deps CLI
- init deps
- ensure restic package on ins game commands

## [0.1.10](https://github.com/instantOS/instantCLI/compare/v0.1.9...v0.1.10) - 2025-10-03

### Added

- *(fix)* bump minor version hopefully

### Fixed

- fix CI
- better edit icon
- filepicker preselection
- fix fzf confirm colors
- fix icon
- fix nerd fonts
- fix conflict
- fix package command
- fix multi select
- fix snake case
- fix compilation
- fix password prompt
- fix release workflow

### Other

- add setup helpful message
- restructure setup
- refactor game setup
- better file picker handling of incorrect selections
- better setup process
- improve setup
- add easier setup for uninstalled games
- add path picker to game manager
- file path picker in add
- add placeholder notices
- make picker return a pathbuf
- refactor
- add hints to yazi picker
- add yazi picker
- rename menu wrapper
- init file picker plan
- remove configmanager wrapper
- update further
- update agents files
- finish toggle rework
- init better toggle icons
- init migration to own nerd fonts crate
- deduplicate, make more intuitive
- add direct settings access via CLI
- add upgrade settings entry
- add package installer
- add about section
- better settings preview
- better shell editing
- remove old code
- init user password management
- better group management
- massively simplify
- systemd root support
- migrate to systemd module
- add systemd management module
- add disk settings
- better settings requirements
- bluetooth plans
- what
- huh
- init bluetooth setting
- styling
- remove initialkey
- more settings value stuff
- init settings value preselection
- init optional preselection
- improve toggling
- change how toggling works
- change settings UI loop
- further refactor
- further refactor
- more refactor
- init settings menu refactor
- style
- add password to server
- implement password prompt
- add requirements prompt
- manageduser stuff
- init user editing mod
- init user settings
- init arch for applying settings
- more implementation for external stuff
- init requirements system
- better category preview
- more intuitive stuff
- add search and back and new plans
- init settings
- add old settings

## [0.1.10] - 2025-10-11

### Features

- **(video)** Add video editing commands
- **(completions)** Add shell completion commands

## [0.1.9] - 2025-09-26

### Fixed

- fix again, I am stupid
- fix?
- project needs cmake now
- fixes
- fix some stuff
- fix git error

### Other

- add restic to CI
- fix runuser
- init mise toml
- better path arg handling
- add json tests
- more json output
- format and more json output
- better output
- better repo output
- make compile again
- start manually iconning again
- faster test times
- refactor git
- more output fixes
- remove duplicate icons
- more nerd icons
- use nerd_fonts crate
- more json output
- add nf dep
- help
- more json output features
- init better ouput everywhere
- init better output
- init warp md
- update readme

## [0.1.8](https://github.com/instantOS/instantCLI/compare/v0.1.7...v0.1.8) - 2025-09-27

### Fixed

- fix permission error

## [0.1.7](https://github.com/instantOS/instantCLI/compare/v0.1.6...v0.1.7) - 2025-09-27

### Other

- use custom build action
- ignore better
- ignore build artifacts

## [0.1.6](https://github.com/instantOS/instantCLI/compare/v0.1.5...v0.1.6) - 2025-09-27

### Fixed

- fix missing

## [0.1.5](https://github.com/instantOS/instantCLI/compare/v0.1.4...v0.1.5) - 2025-09-27

### Fixed

- *(ci)* missing deps

### Other

- restore game upon setup if no game save present

## [0.1.4](https://github.com/instantOS/instantCLI/compare/v0.1.3...v0.1.4) - 2025-09-27

### Fixed

- *(CI)* syntax error

### Other

- add sync pkgbuild workflow

## [0.1.3](https://github.com/instantOS/instantCLI/compare/v0.1.2...v0.1.3) - 2025-09-27

### Fixed

- fix completions and releasing

## [0.1.2](https://github.com/instantOS/instantCLI/compare/v0.1.1...v0.1.2) - 2025-09-27

### Fixed

- fix workflows

### Other

- init release-plz
- better PKGBUILD
