# Changelog

All notable changes are listed here. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project uses [Semantic Versioning](https://semver.org).

## [Unreleased]

### Fixed

- The app no longer freezes without a window when it is opened again while a session is still running, for example after a restart or a power cut.
- Force-closing a blocked app no longer takes down other programs that app had started, or Disturbless itself when it was opened from that app.
- The description of the Medium level now says that apps refusing to close are force-closed, as they always were.
- A damaged data file (after a power cut, for example) no longer wipes your history. The app goes back to a spare copy it now keeps, tells you, and leaves the damaged file next to it.
- Blocking websites can no longer wipe your own lines in the hosts file when that file cannot be read, and comments saved in an old encoding stay as they are.
- Stopping, pausing or resuming a session while Windows is still asking for permission no longer leaves websites blocked afterwards, or unblocked during the session.
- A block left over from an earlier session is replaced by the websites you picked, instead of being taken for them.
- Tabs whose title keeps changing, such as a chat with new messages or a video list that plays on, are now closed too. They used to start a new warning every time.
- Websites whose address ends in two parts, such as 24h.com.vn or bbc.co.uk, are now blocked with their www. and m. addresses, and their tabs are recognised.
- The ready-made lists now have the names games and apps really run under: League of Legends, Valorant, the Steam window, the Riot Client, Minecraft and the new WhatsApp. Threads is also blocked at its new address, threads.com.
- Tabs of X, Instagram, Threads, Steam and Discord are recognised by their titles, also with a counter such as (20+). Tabs in Cốc Cốc and in private Firefox windows are recognised too.
- Apps from the Microsoft Store that run inside a Windows frame, such as Calculator or Media Player, can now be blocked and allowed like any other app. "Only allow apps I pick" closes them unless you pick them.
- "Only allow apps I pick" no longer takes invisible overlays, such as NVIDIA's, for open apps.
- The lock screen covers the whole screen. It used to leave a thin strip on the left.
- With the largest text, the page where you choose what to block no longer scrolls sideways.

### Security

- The command that asks for administrator rights is started by its full path, so a file named `cmd.exe` placed next to the app cannot run in its place.

## [0.1.0] - 2026-11-20

First public release. The app began as an Electron prototype and was rewritten in Rust with Tauri.

### Added

- Focus sessions you cannot quit before the time is up, with quick starts of 25, 50 and 90 minutes and a step-by-step wizard.
- Blocking by block-list or allow-list, website blocking through the hosts file, and closing the active browser tab when its title matches a banned site.
- Pause gate: five seconds to stop and pick a reason when a blocked app or tab appears. Reasons feed the stats page.
- Early exit with a cooldown and a retyped paragraph, and an emergency button (10 minute pause or stop with a reason) that keeps the streak.
- Cat mascot with a sharp-tongued personality that cheers, scolds and slaps, with optional speech.
- Stats: streaks, daily minutes, completion rate, and what pulls you away most.
- Vietnamese and English interface, three text sizes, light and dark theme following Windows.
- A goal line shown on the clock and the lock screen.

### Changed

- The interface uses SVG icons instead of emoji and a softer layout.
- Core logic moved into a separate `core` crate. The tab matcher, hosts text, blocking rules and stats were checked against the original JavaScript with rust-anything.

[Unreleased]: https://github.com/Khanh1916/disturbless/compare/v0.1.0...HEAD
[0.1.0]: https://github.com/Khanh1916/disturbless/releases/tag/v0.1.0
