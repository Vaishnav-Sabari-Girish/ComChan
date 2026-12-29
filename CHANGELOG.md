
## v0.17.0 - 2026-12-29







### :rocket: New features

- **(export)** Export to png/jpeg/webp

- **(lua)** Add lua scripting support






### :bug: Bug fixes

- **(3d_mutation)** Fix 3D mutation when pausing

- **(view)** Pause only the view and not the background file logging

- **(result)** Fix result discarding of `write_with_encoder`

- **(scripting)** Reject non-finite telemetry values, keep truncated errors distinct

- **(scripting)** Bound Lua script output and harden telemetry example



















## v0.16.0 - 2026-12-08







### :rocket: New features

- **(rhai_scripting)** Add RHAI scripting capabilities

- **(monitor)** Add scrollable TUI mode with search via --tui






### :bug: Bug fixes

- **(trigger)** Trigger Build

- **(export,tui)** Recover CSV headers on resume and fix strip_ansi

- **(tui,export)** Harden ANSI stripping and CSV export paths

- **(tui)** Harden TUI monitor parity with classic monitor

- **(star-history)** Star-history CI added














### :art: Styling

- **(lint)** Lint warnings







## v0.15.0 - 2026-08-26







### :rocket: New features

- **(plotter)** Made plotter startup faster

- **(detach)** Detach added

- **(export)** Exported chart same as chosen chart

- **(charts)** New chart types added






### :bug: Bug fixes

- **(detach)** Re-inject BLE Disconnected after nested shell

- **(detach)** Recover USB by identity and keep BLE/serial resilient

- **(detach)** Preserve BLE, hand off Ctrl+P, and reconnect after flash

- **(detach)** Release transports and rediscover port on reattach

- **(finite)** No finite points to export bug fixed

- **(plotter)** Honor --chart type in SVG export

- **(plotter)** Swap markers for line and scatter chart types



















## v0.14.0 - 2026-07-06











### :bug: Bug fixes

- **(monitor)** Correct initial log indentation in raw mode


















### :hammer: Build

- **(grimoire)** Integrate Grimoire task runner and update documentation

- Drastically reduce binary size via dependency trimming and LTO

- **(Grimoire.toml)** Fix interactive building issue with `grimoire`

- **(Grimoire)** Adding a Grimoire.toml



## v0.13.0 - 2026-06-30







### :rocket: New features

- **(plotter)** Add scrollable sensor legend and strip defmt metadata






### :bug: Bug fixes

- **(monitor, parser, plotter)** Fix UTF-8 panics, parser greediness, and scrollbar math

- **(monitor)** Implement local readline and preserve remote prompts



















## v0.12.0 - 2026-06-19







### :rocket: New features

- Add interactive TX input to dual monitor and fix hardware routing

- **(dual_monitor)** Add side-by-side dual monitor TUI and help modals






### :bug: Bug fixes

- **(keycode)** Fixed keycode edge case

- **(dual_ports)** Report serial config parse errors instead of panicking

- **(port_settings)** Added the port settings before opening port






### :zap: Performance

- **(cubic)** Edge cases were handled















## v0.11.0 - 2026-06-15







### :rocket: New features

- **(ble)** Added BLE capabilities to `comchan`






### :bug: Bug fixes

- **(stream)** Resolve Cubic diagnostics for BLE lifecycle and UI stability










### :recycle: Refactoring

- **(ble)** Use typed events for channel communication










### :hammer: Build

- **(dist-workspace)** Add the BLE feature for compilation



## v0.10.0 - 2026-06-13







### :rocket: New features

- **(3d)** 3D obj file reading for `ratatui-wireframe`

- **(switch_modes)** Switch between modes plotter -> monitor, vice-versa

- **(switch_modes)** Switch between modes plotter -> monitor, vice-versa






### :bug: Bug fixes

- **(no_std)** Auto detect std and no_std via feature flags

- **(edge)** Fixed some edge cases in the bounds checking

- **(monitor)** Allow mode-switch and quit during reconnect delays










### :recycle: Refactoring

- **(monitor)** Extract reconnect polling loop into macro











## v0.9.1 - 2026-06-11



























### :hammer: Build

- **(typos)** Fixed some typos



## v0.9.0 - 2026-06-10







### :rocket: New features

- **(rtt)** Add `rtt`/`defmt` log viewing

- **(rtt)** Add `rtt`/`defmt` log viewing






### :bug: Bug fixes

- **(error)** Better error propagation in case re-connect fails

- **(error)** Better error propagation and re-connection

- **(rtt)** Resolve reconnect failures and eager config validation

- **(cubic+reconnection)** Fixed stuff as per cubic and fixed reconnection



















## v0.8.0 - 2026-06-03







### :rocket: New features

- **(dark_mode)** Added Dark Mode for SVG exports

- **(dark_mode)** Added Dark Mode for SVG exports

- **(smooth)** Smoother 3D telemetry viewer.

- **(smooth)** Smoother 3D telemetry viewer.

- **(feature)** Added feature flags to terminal canvas

- **(rw_no_std)** Add no_std support for `ratatui-wireframe`






### :bug: Bug fixes

- **(error)** Added proper error message for drain loop

- **(trig)** Trigonometry issues

- **(default)** Removed `ratatui` default features

- **(features)** Add features






### :zap: Performance

- **(limit)** Limited the drain to prevent overloading of thread















## v0.7.0 - 2026-05-29







### :rocket: New features

- **(octahedron_plus_custom_file)** Add octahedron model

- **(file)** Add wrfm file based braille models

- **(tetrahedron)** Add tetrahedron braille model

- **(custom_obj_file)** Ability to use a custom obj file

- **(zephyr_logs)** Supports plotting from Zephyr Logs






### :bug: Bug fixes

- **(zephyr)** Logged data was not plotting

- **(edge)** Fixed some edge cases

- **(zephyr)** Logged data was not plotting

- **(model)** Cache parsed wrfm models to prevent per-frame parsing overhead

- **(tetrahedron)** Tetrahedron placement

- **(cargo)** Removed `ratty` from default features

- **(error)** Fixes silent error in obj file finding

- **(debug)** Debug logging type added

- **(better parsing)** Better parsing for logs






### :zap: Performance

- **(render)** Stop cloning mesh data inside the 60fps loop










### :art: Styling

- **(parser)** Better coding standards






### :hammer: Build

- **(version)** Add version for `ratatui-wireframe`



## v0.6.0 - 2026-05-23







### :rocket: New features

- **(3D)** Cube is proper (kinda) with a gnomon

- **(plotter)** Add hardware-accelerated 3D rendering with graceful fallback

- **(plotter)** Integrate live IMU telemetry and modularize 3D engine

- **(plotter)** Add zero-dependency 3D wireframe engine and tabbed UI






### :bug: Bug fixes

- **(plotter)** Correct Ratty terminal rendering mode detection

- **(ghosting)** Cube did not clear after changing tabs



















## v0.5.0-rc1 - 2026-05-17







### :rocket: New features

- **(hex-pretty)** Add pretty print mode for hex dump

- **(hex mode)** Basic hex mode






### :bug: Bug fixes

- **(hex)** Resolve stale buffer, simulate logic, and config types



















## v0.4.0 - 2026-05-15







### :rocket: New features

- **(session_replay)** Add Session Replay feature


















### :art: Styling

- **(clippy)** Fixed clippy warning about EOF







## v0.3.7-rc1 - 2026-05-12







### :rocket: New features

- **(csv)** Add CSV file streaming























## v0.3.6-rc4 - 2026-05-07







### :rocket: New features

- **(recovery)** Add recovery after re-connection























## v0.3.6-rc3 - 2026-05-07











### :bug: Bug fixes

- **(graceful-exit)** Add a graceful exit during disconnection



















## v0.3.6-rc2 - 2026-05-07







### :rocket: New features

- **(nushell)** Add completions for nushell























## v0.3.6-rc1 - 2026-05-07







### :rocket: New features

- **(completions)** Add completions























## v0.3.5 - 2026-05-06







### :rocket: New features

- **(simulate)** Add simulate option to simulate without hardware























## v0.3.5-beta - 2026-04-30







### :rocket: New features

- **(plot-title)** Add custom plot-title option










### :zap: Performance

- **(&str)** Change &String to &str for idiomatic rust














### :hammer: Build

- **(pre-release)** Pre-release with custom plot title



## v0.3.4 - 2026-04-30







### :rocket: New features

- **(export)** Export plot to SVG






### :bug: Bug fixes

- **(export limit)** Add export limit to prevent RAM overusage

- **(crash)** Fix crash due to less number of data points

- **(zephyr)** Add seperate mode for Zephyr shell



















## v0.3.3 - 2026-04-21







### :rocket: New features

- **(control code)** Add control codes (CTRL+L) to clear screen

- **(timestamps)** Timestamps changed from EPOCH to local time






















### :hammer: Build

- **(bump)** Version bump from 0.3.2 to 0.3.3

- **(bump)** Bumped up version [skip ci]



## v0.3.2 - 2026-04-19







### :rocket: New features

- **(zephyr)** Zephyr Shell support























## v0.3.0 - 2026-04-09











### :bug: Bug fixes

- **(clippy)** `libudev` error

- **(bug)** Fixed copy issue for variable `self.x`






### :zap: Performance

- **(Optimization)** Use Cow to reduce string cloning






### :recycle: Refactoring

- **(start)** Refactor start











### :tada: New Contributors
- @github-actions[bot] made their first contribution
- @Adez017 made their first contribution
- @ made their first contribution
- @Nimit746 made their first contribution
## v0.2.5 - 2026-02-06







### :rocket: New features

- **(replaced emojis)** Replaced emojis with Nerd Font Characters






















### :hammer: Build

- **(lock file update)** Lock file update

- **(bump ratatui)** Bump Ratatui version



## v0.1.0 - 2025-06-29




























### :tada: New Contributors
- @Vaishnav-Sabari-Girish made their first contribution
