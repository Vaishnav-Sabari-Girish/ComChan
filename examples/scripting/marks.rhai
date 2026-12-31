// Adds a mark when a value goes above its limit, or a line reports an error.
// Run with: comchan --simulate --plot --script marks.rhai --log session.log

fn on_start() {
    this.limits = #{ Temperature: 40.0, Pitch: 40.0 };
    this.above = #{};
}

fn on_serial(line) {
    if line.to_lower().contains("error") {
        comchan::mark("Error reported");
    }

    for part in line.split(",") {
        let pair = part.split(":");
        if pair.len() != 2 { continue; }

        let name = pair[0];
        name.trim();
        if !(name in this.limits) { continue; }

        let raw = pair[1];
        raw.trim();
        let value = 0.0;
        try { value = parse_float(raw); } catch { continue; }

        // Mark only on the way up, not on every line above the limit
        let high = value > this.limits[name];
        if high && this.above[name] != true {
            comchan::mark(`${name} high`);
        }
        this.above[name] = high;
    }
}
