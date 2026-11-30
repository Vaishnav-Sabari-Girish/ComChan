// telemetry.rhai — example ComChan script
fn on_start() {
    comchan::log("telemetry.rhai loaded");
}

fn on_serial(line) {
    if !line.starts_with("Temperature:") { return; }

    // "Temperature: 21.5, Humidity: ..." -> "21.5"
    let first = line.split(",")[0];
    let raw = first.split(":")[1];
    raw.trim();

    let temp = parse_float(raw);
    comchan::plot("temp_c", temp);

    if temp > 40.0 {
        comchan::log("too hot: " + temp);
        comchan::write("FAN:ON\n");
    }
}
