// telemetry.rhai — example ComChan script
//
// `this` is a map that persists between callbacks; use it for state.
// With --csv, plotted names become columns. The CSV header is fixed by the
// first row written, so plot every name you need from the first line on.

fn on_start() {
    this.fan_on = false;
    comchan::log("telemetry.rhai loaded");
}

fn on_serial(line) {
    if !line.starts_with("Temperature:") { return; }

    // "Temperature: 21.5, Humidity: ..." -> "21.5"
    let fields = line.split(",")[0].split(":");
    if fields.len() < 2 { return; }

    let raw = fields[1];
    raw.trim();

    // Ignore truncated or noisy lines instead of raising a script error.
    let temp = 0.0;
    try {
        temp = parse_float(raw);
    } catch {
        return;
    }

    comchan::plot("temp_c", temp);

    // Act only when crossing a threshold, not on every sample (hysteresis).
    if temp > 40.0 && !this.fan_on {
        this.fan_on = true;
        comchan::log("too hot: " + temp);
        comchan::write("FAN:ON\n");
    } else if temp < 35.0 && this.fan_on {
        this.fan_on = false;
        comchan::log("cooled down: " + temp);
        comchan::write("FAN:OFF\n");
    }
}
