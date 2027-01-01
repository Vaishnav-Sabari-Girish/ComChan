# ComChan (Communication Channel)

![Banner](./images/ComChan.png)

<div align="center">

**A Blazingly Fast Serial Monitor for Embedded Systems and Serial
Communication**

</div>

[![Crates info](https://img.shields.io/crates/v/comchan.svg)](https://crates.io/crates/comchan)
[![License: MIT](https://img.shields.io/github/license/Vaishnav-Sabari-Girish/ComChan?color=blue)](LICENSE)
![Rust](https://img.shields.io/github/languages/top/Vaishnav-Sabari-Girish/ComChan?color=orange)
[![ComChan on The Terminal Index](https://cli.masoko.net/badge/comchan.svg)](https://cli.masoko.net/tools/comchan/)
[![Total downloads](https://img.shields.io/github/downloads/Vaishnav-Sabari-Girish/ComChan/total?label=Total%20downloads&color=brightgreen)](https://github-release-stats.ghostbyte.dev/Vaishnav-Sabari-Girish/ComChan)

For detailed instructions with images and videos, take a look at `comchan`'s
[wiki](https://github.com/Vaishnav-Sabari-Girish/ComChan/wiki)

## Installation

Choose your preferred installation method:

### From crates.io

> [!NOTE]
> The easiest way to install ComChan is via `cargo install`

```bash
# Install from source (Standard Braille Engine)
cargo install comchan

# Install with all features (Hardware-Accelerated 3D support (Ratty), BLE, Rhai and Lua scripting) 
cargo install comchan --all-features


```

Verify the installation:

```bash
comchan --version


```

### From AUR

[![AUR package](https://repology.org/badge/version-for-repo/aur/comchan.svg)](https://repology.org/project/comchan/versions)
[![VAUR package](https://repology.org/badge/version-for-repo/vaur/comchan.svg)](https://repology.org/project/comchan/versions)

For Arch Linux users, ComChan is available in the AUR (thanks to
[orhun](https://github.com/orhun)!):

```bash
## Using yay
yay -S comchan
## Using paru 
paru -S comchan
```

> [!IMPORTANT]
> As of `v0.16.0`, the `comchan-ratty` package has been deleted and the
> `comchan` package itself enables all the features when installing.

### Fedora COPR

[![Copr build status](https://copr.fedorainfracloud.org/coprs/vaishnavs/ComChan/package/comchan/status_image/last_build.png)](https://copr.fedorainfracloud.org/coprs/vaishnavs/ComChan/package/comchan/)

ComChan is now available in the Fedora COPR repository. Install it using the
below steps

```bash
sudo dnf copr enable vaishnavs/comchan
sudo dnf install comchan
```

> [!NOTE]
> The COPR package now ships the pre-built binary from GitHub releases, so even
> the `ratty` feature is enabled now

### OpenSUSE Tumbleweed (OBS)

[![build result](https://build.opensuse.org/projects/home:vaishnavs/packages/comchan/badge.svg?type=default)](https://build.opensuse.org/package/show/home:vaishnavs/comchan)

To install ComChan run :

```bash
# If you have not installed any of my packaged tools before run this or else start from refresh
sudo zypper addrepo https://download.opensuse.org/repositories/home:/OBS_USER/openSUSE_Tumbleweed/home:vaishnavs.repo

sudo zypper refresh
sudo zypper install comchan
```

### The Binary

```bash
# Using binstall (Has ratty and BLE)
cargo binstall comchan

# AUR 
yay -S comchan-bin
paru -S comchan-bin

```

> [!NOTE]
> The binary is packaged with the `ratty`, `ble`, `rhai` and `lua` features
> enabled, which means you can install the binary if your machine is unable to
> compile `comchan` with the `ratty`, `ble`, `rhai` and `lua` features.

### Using `elda`

`comchan` can also be installed using
[`elda`](https://github.com/Mjoyufull/Elda)

```bash
elda i https://github.com/Vaishnav-Sabari-Girish/ComChan

```

> [!NOTE]
> Credits for `elda` go to **[Rikona](https://github.com/Mjoyufull)**

### From source

Build from source for the latest development version:

```bash
# Clone from GitHub
git clone https://github.com/Vaishnav-Sabari-Girish/ComChan.git

# Build and run with all features
cd ComChan
cargo run --release --all-features -- --version


```

---

## 🪄 Magic Workflow (Powered by Grimoire)

ComChan uses [Grimoire](https://github.com/Vaishnav-Sabari-Girish/grimoire) as
its official task runner to make building, running, and installing completely
effortless. Grimoire provides interactive Terminal UI menus so you never have to
memorize Cargo feature flags again!

If you have Grimoire installed (`cargo install grim`), you can cast these spells
(tasks) directly in the cloned repository:

```bash
# Compile the project (Interactive prompt for 'ratty' / 'ble' features)
grim cast build     # You can also use grim run (cast and run are the same commands)

# Run the project locally 
grim cast run --simulate

# Install the binary directly to ~/.cargo/bin/ (Interactive feature prompt)
grim cast install

# Clean all build artifacts
grim cast clean

```

To view all the commands, refer to the [`Grimoire.toml`](./Grimoire.toml) or
just run

```bash
grim sigils   # Or grim list
```

---

## CLI Usage

```text
Blazingly Fast Minimal Serial Monitor with Plotting

Usage: comchan [OPTIONS]

Options:
      --completions <COMPLETIONS>      Generate Shell completions
  -p, --port <PORT>                    Serial port to connect to (or 'BLE_STREAM' for Bluetooth)
      --ble                            Start ComChan in Bluetooth Low Energy (BLE) stream mode
  -r, --baud <BAUD>                    Baud Rate of the Serial Monitor
  -l, --log <LOG_FILE>                 Log data into a file
  -v, --verbose                        Enable verbose output
      --plot                           Launch the serial plotter
  -c, --config <CONFIG_FILE>           Path to config file
  -x, --hex                            Display incoming data in hex dump format
      --script <SCRIPT>                Run a Rhai script (.rhai) on every received line
  -h, --help                           Print help
  -V, --version                        Print version
  # ... (and many more)


```

---

## Common Commands

### BLE Streaming (Nordic UART Service)

ComChan supports streaming data wirelessly from BLE-enabled embedded devices
(like the nRF52 series) using the standard Nordic UART Service (NUS).

```bash
# Start ComChan in BLE mode to scan and connect to a peripheral
comchan --ble
```

ComChan will scan for devices, prompt you to select your target, and
automatically subscribe to the NUS TX characteristic. You can seamlessly switch
between the raw monitor and the plotter (`--plot`) using `Ctrl+P` while the BLE
stream is active.

### Basic Serial Monitor

```bash
comchan -p /dev/ttyUSB0 -r 115200
```

### Dual Monitor Side-by-Side View

Monitor two serial ports simultaneously in a split-pane TUI. Perfect for
debugging UART/CAN bridges or inter-microcontroller communication.

```bash
comchan -p /dev/ttyUSB0 /dev/ttyUSB1 -r 115200

# Test it out using the built-in simulator!
comchan --simulate -p mock1 mock2
```

> [!TIP]
> The dual monitor features independent pane auto-scrolling. Press `?` at any
> time to open the interactive help modal for shortcuts to switch active panes,
> scroll through history, and more. Logging (`--log`) and CSV streaming
> (`--csv`) will also automatically split into two separate files to prevent
> data mixing!

### RTT & Defmt Debug Probe Mode

Bypass physical UART serial ports entirely! ComChan can stream zero-latency logs
directly from your microcontroller's memory via SWD.

```bash
comchan --rtt --elf path/to/firmware.elf --chip nRF52840_xxAA
```

### Plotter & 3D Spatial Telemetry

Visualize sensor data in real-time. Use `Tab` or `2` to toggle between the 2D
Line Chart and the 3D Telemetry Dashboard.

```bash
comchan --port /dev/ttyUSB0 --baud 115200 --plot
```

### Scripting (Rhai/Lua)

ComChan can run a [Rhai](https://rhai.rs) or [Lua](https://www.lua.org) (5.4)
script on every line it receives, so you can parse custom protocols, transform
values, react to data and send replies without recompiling. The engine is
picked by file extension. Scripting is optional and needs the `rhai` and/or
`lua` feature (`cargo install comchan --features rhai,lua`).

```bash
comchan -p /dev/ttyUSB0 -r 115200 --script telemetry.rhai
comchan -p /dev/ttyUSB0 -r 115200 --script telemetry.lua

# Try it without hardware
comchan --simulate --plot --script examples/scripting/telemetry.rhai
comchan --simulate --plot --script examples/scripting/telemetry.lua
```

```rust
fn on_serial(line) {
    if !line.starts_with("Temperature:") { return; }

    let raw = line.split(":")[1];
    raw.trim();
    let temp = parse_float(raw);

    comchan::plot("temp_c", temp);

    if temp > 40.0 {
        comchan::log("too hot: " + temp);
        comchan::write("FAN:ON\n");
    }
}
```

The same script in Lua

[`examples/scripting/telemetry.lua](./examples/scripting/telemetry.lua)):

```lua
function on_serial(line)
    local temp = tonumber(line:match("^Temperature:%s*([%-%d%.]+)"))
    if not temp then return end

    comchan.plot("temp_c", temp)

    if temp > 40 then
        comchan.log("too hot: " .. temp)
        comchan.write("FAN:ON\n")
    end
end
```

See [`examples/scripting/telemetry.rhai`](./examples/scripting/telemetry.rhai)
for a fuller version with error handling and state.

* `fn on_serial(line)` - **required**. Called for every complete line
  (ANSI codes stripped). In Lua: `function on_serial(line) ... end`.
* `fn on_start()` - optional. Called once after the script loads.
* `comchan::log(message)` / Lua (`comchan.log(message)`) - print a message (also
  written to `--log`).
* `comchan::write(data)` / Lua (`comchan.write(message)`) - send raw text over
  the serial port. Include the `\n` yourself if the device needs it.
* `comchan::plot(name, value)` / Lua (`comchan.plot(name, value)`) - add a value
  to a named plot series.
* `comchan::mark(label)` / Lua (`comchan.mark(label)`) - mark the current point
  in the log and the plot, for example when a value crosses a limit.
* `this` (Rhai only) - a map that persists between calls, for keeping state.

> [!NOTE]
> Scripts work in the plotter (`--plot`) with every input, and in the normal
> monitor for serial and `--simulate`. They are not supported in `--tui` or
> dual-port mode yet. In the normal monitor `plot` values only go to the
> `--csv` file, whose columns are fixed by the first row written. Each call is
> limited to about 1,000,000 operations (Lua: VM instructions) so a runaway
> script cannot freeze ComChan. Lua scripts have no `io`, `os`, `package`,
> `debug`, `load` or `dofile`, and are capped at 16 MiB of memory.

For detailed information on Scripting, check out the Wiki page here:
<https://github.com/Vaishnav-Sabari-Girish/ComChan/wiki/Scripting>

---

## Features

### Current Features ✅

* **BLE Support** - Stream data wirelessly via Nordic UART Service (NUS).
* **Dual Monitor Side-by-Side View** - View two serial ports simultaneously in a
split-pane TUI with independent scrollbars and auto-split logging.
* **Read & Write Serial Data** - Monitor incoming data and send commands.
* **Instant Mode Hot-Swapping** - Seamlessly toggle between Monitor and Plotter
via `Ctrl+P`.
* **RTT & Defmt Support** - Stream logs via SWD/J-Link directly from memory.
* **Auto-Recovery & Graceful Exit** - Robust handling of connection drops and
hardware resets.
* **Terminal-Based Serial Plotter** - Visualize sensor values with auto-scaling.
  Now supports the following chart types:
  * Line Chart (Default)
  * Bar Chart
  * Scatter Plot
  * Histogram
* **3D Spatial Telemetry (IMU)** - Real-time 3D rotation dashboard.
* **Real-Time Session Replay** - Replay previously recorded `.log` or `.csv`
files in the TUI. Set the speed with `--replay-speed` (or `replay_speed` in the
config file), and change it live with `+` / `-`.
* **Continuous CSV Streaming** - Stream parsed numeric data to CSV on-the-fly.
* **Hex Dump View** - Inspect raw binary payloads with `--hex` or
`--hex-pretty`.
* **Export Plot to image** - Save visualizations as high-quality images (SVG,
  PNG, JPEG and WEBP).
* **Configurable Export format** - Change the export format in the config file.
  You can also choose with `--export-format`. Config file supports lists such as
  "png,svg" which produces the same export in multiple file formats
  simultaneously.
* **Single Sensor View** - In the plotter, press `Alt+1` to `Alt+9` to show only
  that sensor (press it again, or `Alt+0`, to show all), or `s` to cycle.
* **Export Modes** - `Ctrl+S` asks whether to export all streams, the current
  view or each stream as a separate image. Skip the popup with
  `--export-mode all|current|separate` or `export_mode` in the config file.
* **Marks** - Press `m` in the plotter or TUI to mark the moment something looks
  wrong. Marks are written to `--log`. Plotter marks are also drawn on the live
  chart and on exported time-series images (histograms have no time axis, so
  they omit them). TUI marks are log entries only. Scripts can add marks with
  `comchan.mark("label")`.
* **Hardware Simulation** - Generate mock sensor data for testing without
hardware.
* **Rhai / Lua Scripting** - Parse custom protocols, transform and plot values
  and reply over serial with a `.rhai` or `.lua` script (`--script`, needs the
  `rhai` / `lua` feature).
* **Detach from running session**: Users can now detach from a running session,
  flash new code and return to the session without having to run `comchan` from
  scratch.

## Similar tools

1. [`scope-rs`](https://github.com/matheuswhite/scope-rs)

## Stargazers over time (Graph)

<!-- star-history:start -->
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/star-history/star-history-dark.svg">
  <img alt="Star history" src="assets/star-history/star-history-light.svg">
</picture>
<!-- star-history:end -->

## 🧠 (mostly) Brain made

**This project was NOT vibe-coded BUT AI is still involved in some parts of
it.**

* **Generating test code:** Because it's something I always skip so I would
rather have some AI generated tests than none at all.
* **Micro-improvements:** I have used AI as an advisor to improve some bits of
code here and there. Big refactors or new features are done by my hand though.

<br>

![img](https://brainmade.org/white-logo.svg)

[⬆ Back to Top](https://www.google.com/search?q=%23comchan-communication-channel)
