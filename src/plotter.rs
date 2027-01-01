use crate::config::{ChartType, ExportMode, MergedConfig};
use crate::export::{Mark, clean_label, free_row};
use crate::parser::{SensorData, get_color_for_index, parse_sensor_data};
use crate::rtt_reader::RttDefmtReader;
use crate::serial::{
    buffer_rx, flush_log, get_timestamp, log_rx, parse_data_bits, parse_flow_control, parse_parity,
    parse_stop_bits,
};
use crossterm::{
    event::{self, KeyCode, KeyEventKind, KeyModifiers},
    execute,
    terminal::{EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode},
};
use inline_colorization::*;
use ratatui::{
    Terminal,
    backend::CrosstermBackend,
    layout::{Constraint, Direction, Layout, Rect},
    prelude::*,
    style::{Color, Modifier, Style},
    symbols,
    text::{Line, Span},
    widgets::*,
};
use std::collections::HashMap;
use std::fs::OpenOptions;
use std::io::{self, BufWriter, Read, Write};
use std::time::{Duration, Instant};

use crate::scripting::{ScriptAction, ScriptHost};
use ratatui_wireframe::WireframeWidget;

#[cfg(feature = "ratty")]
use ratatui_ratty::{ObjectFormat, RattyGraphic, RattyGraphicSettings};

const HIST_BINS: usize = 24;
/// Oldest marks are dropped past this, in case a script marks every line
const MAX_MARKS: usize = 1_000;
const MARK_COLOR: Color = Color::Rgb(255, 140, 0);

type HistSeries = (String, Color, Vec<(f64, f64)>);

#[derive(PartialEq)]
enum ActiveTab {
    Chart2D,
    Wireframe3D,
}

fn detect_terminal() -> String {
    if std::env::var("TERM_PROGRAM").is_ok_and(|v| v.to_lowercase() == "ratty") {
        return if cfg!(feature = "ratty") {
            "Ratty (GPU 3D)".to_string()
        } else {
            "Ratty (Braille)".to_string()
        };
    }

    if std::env::var("WEZTERM_EXECUTABLE").is_ok() {
        return "WezTerm (Braille)".to_string();
    }

    if let Ok(prog) = std::env::var("TERM_PROGRAM") {
        let prog_lower = prog.to_lowercase();
        if prog_lower == "ghostty" {
            return "Ghostty (Braille)".to_string();
        } else if prog_lower == "kitty" {
            return "Kitty (Braille)".to_string();
        }
    }

    if std::env::var("TERM").is_ok_and(|v| v.to_lowercase() == "foot") {
        return "Foot (Braille)".to_string();
    }

    "Standard TTY (Braille)".to_string()
}

fn open_serial_port(
    port_name: &str,
    baud: u32,
    timeout_ms: u64,
    data_bits: serialport::DataBits,
    stop_bits: serialport::StopBits,
    parity: serialport::Parity,
    flow_control: serialport::FlowControl,
) -> serialport::Result<Box<dyn serialport::SerialPort>> {
    serialport::new(port_name, baud)
        .timeout(Duration::from_millis(timeout_ms))
        .data_bits(data_bits)
        .stop_bits(stop_bits)
        .parity(parity)
        .flow_control(flow_control)
        .open()
}

/// Centered area for a modal, tall enough for `lines` rows plus the border
fn popup_area(width: u16, lines: usize, r: Rect) -> Rect {
    let width = width.min(r.width);
    let height = (lines as u16 + 2).min(r.height);

    Rect {
        x: r.x + (r.width - width) / 2,
        y: r.y + (r.height - height) / 2,
        width,
        height,
    }
}

/// Where `Chart` plots inside its bordered block. Ratatui does not expose this
fn graph_area(chart: Rect, first_x_label: &str, y_labels: &[String]) -> Rect {
    let inner = Block::default().borders(Borders::ALL).inner(chart);
    let left = y_labels
        .iter()
        .map(|label| label.len())
        .chain([first_x_label.len().saturating_sub(1)])
        .max()
        .unwrap_or(0) as u16;
    let left = left.min(inner.width / 3) + 1; // plus the y axis

    Rect {
        x: inner.x + left,
        y: inner.y,
        width: inner.width.saturating_sub(left),
        height: inner.height.saturating_sub(2), // x axis and its labels
    }
}

fn draw_mark_labels(buf: &mut Buffer, graph: Rect, x_bounds: [f64; 2], marks: &[(f64, String)]) {
    let span = x_bounds[1] - x_bounds[0];
    if graph.width == 0 || graph.height < 2 || span <= 0.0 {
        return;
    }

    // The top row is left for the axis title
    let mut rows = vec![Vec::new(); usize::from(graph.height - 1)];
    for (x, label) in marks {
        // Braille has two dots per column
        let dots = f64::from(graph.width) * 2.0 - 1.0;
        let column = ((x - x_bounds[0]) / span * dots) as i32 / 2;
        let width = Span::raw(label.as_str()).width() as i32;
        let start = if column > i32::from(graph.width) / 2 {
            column - width
        } else {
            column + 1
        };
        if start < 0 {
            continue;
        }
        if let Some(row) = free_row(&mut rows, start, start + width + 1) {
            buf.set_stringn(
                graph.x + start as u16,
                graph.y + 1 + row as u16,
                label,
                usize::from(graph.width).saturating_sub(start as usize),
                Style::default().fg(MARK_COLOR),
            );
        }
    }
}

struct FrozenView {
    sensors: HashMap<String, SensorData>,
    sensor_order: Vec<String>,
    global_y_min: f64,
    global_y_max: f64,
    last_x: f64,
}

// ── Plotter state ─────────────────────────────────────────────────────────────
struct PlotterState {
    sensors: HashMap<String, SensorData>,
    /// Ordered list of sensor names (insertion order)
    sensor_order: Vec<String>,
    x: f64,
    global_y_min: f64,
    global_y_max: f64,
    paused: bool,
    frozen: Option<FrozenView>,
    /// Total samples received (never paused)
    total_samples: u64,
    samples_this_second: u32,
    sample_rate: u32,
    last_rate_update: Instant,
    start_time: Instant,
    lines_discarded: usize,
    /// Buffer for incomplete serial lines
    receive_buf: String,
    /// Errors reported to the status bar
    last_error: Option<String>,

    export_data: HashMap<String, Vec<(f64, f64)>>,
    pub export_limit: usize,
    pub csv_streamer: Option<crate::export::CsvStreamer>,
    active_tab: ActiveTab,
    terminal_type: String,

    custom_model: Option<ratatui_wireframe::model::Model>,

    // Interpolation state
    display_pitch: f64,
    display_yaw: f64,
    display_roll: f64,
    last_frame_time: Instant,

    #[cfg(feature = "ratty")]
    ratty_engines: Option<RattyGraphic<'static>>,

    show_help: bool,
    /// Sensor shown on its own in the chart; `None` shows all of them
    solo: Option<String>,
    show_export_prompt: bool,
    sensor_scroll: usize,
    script: Option<ScriptHost>,
    /// Messages from `comchan::log`, shown in the status bar.
    pending_logs: Vec<String>,
    pending_writes: Vec<String>,

    marks: Vec<Mark>,
    manual_marks: u32,
    /// `SCRIPT` and `MARK` lines still to be written to --log, in the order they happened
    pending_log_lines: Vec<String>,
}

const DISCARD_FIRST_LINES: usize = 3;

impl PlotterState {
    fn new(
        export_limit: usize,
        csv_streamer: Option<crate::export::CsvStreamer>,
        _obj_file: Option<String>,
    ) -> Self {
        let now = Instant::now();

        #[cfg(feature = "ratty")]
        let ratty_engines = {
            let is_ratty = std::env::var("TERM_PROGRAM")
                .map(|v| v.to_lowercase() == "ratty")
                .unwrap_or(false);

            if is_ratty {
                // Cube
                let default_obj = b"v -1 -1 1\nv 1 -1 1\nv -1 1 1\nv 1 1 1\nv -1 -1 -1\nv 1 -1 -1\nv -1 1 -1\nv 1 1 -1\nvn 0 0 1\nvn 0 0 -1\nvn 0 1 0\nvn 0 -1 0\nvn 1 0 0\nvn -1 0 0\ns off\nf 1//1 2//1 4//1\nf 1//1 4//1 3//1\nf 6//2 5//2 7//2\nf 6//2 7//2 8//2\nf 3//3 4//3 8//3\nf 3//3 8//3 7//3\nf 5//4 6//4 2//4\nf 5//4 2//4 1//4\nf 2//5 6//5 8//5\nf 2//5 8//5 4//5\nf 5//6 1//6 3//6\nf 5//6 3//6 7//6\n";

                let (name, payload) = if let Some(path) = _obj_file {
                    match std::fs::read(&path) {
                        Ok(bytes) => (path, bytes),
                        Err(err) => {
                            eprintln!(
                                "Failed to read .obj file '{}': {err}. Falling back to default cube.",
                                path
                            );
                            ("cube.obj".to_string(), default_obj.to_vec())
                        }
                    }
                } else {
                    ("cube.obj".to_string(), default_obj.to_vec())
                };

                let name_static: &'static str = Box::leak(name.into_boxed_str());

                let graphic = RattyGraphic::new(
                    RattyGraphicSettings::new(name_static)
                        .id(1)
                        .format(ObjectFormat::Obj)
                        .scale(0.25)
                        .depth(3.0)
                        .brightness(1.8)
                        .animate(false),
                );

                let _ = graphic.register_payload(&payload);
                let _ = graphic.update();

                Some(graphic)
            } else {
                None
            }
        };

        PlotterState {
            sensors: HashMap::new(),
            sensor_order: Vec::new(),
            x: 0.0,
            global_y_min: f64::INFINITY,
            global_y_max: f64::NEG_INFINITY,
            paused: false,
            frozen: None,
            total_samples: 0,
            samples_this_second: 0,
            sample_rate: 0,
            last_rate_update: now,
            start_time: now,
            lines_discarded: 0,
            receive_buf: String::new(),
            last_error: None,
            export_data: HashMap::new(),
            export_limit,
            csv_streamer,
            active_tab: ActiveTab::Chart2D,
            terminal_type: detect_terminal(),
            custom_model: None,

            display_pitch: 0.0,
            display_yaw: 0.0,
            display_roll: 0.0,
            last_frame_time: now,

            #[cfg(feature = "ratty")]
            ratty_engines,

            show_help: false,
            solo: None,
            show_export_prompt: false,
            sensor_scroll: 0,
            script: None,
            pending_logs: Vec::new(),
            pending_writes: Vec::new(),
            marks: Vec::new(),
            manual_marks: 0,
            pending_log_lines: Vec::new(),
        }
    }

    fn snapshot(&self) -> FrozenView {
        FrozenView {
            sensors: self.sensors.clone(),
            sensor_order: self.sensor_order.clone(),
            global_y_min: self.global_y_min,
            global_y_max: self.global_y_max,
            last_x: self.last_x(),
        }
    }

    /// Sample number of the latest reading
    fn last_x(&self) -> f64 {
        (self.x - 1.0).max(0.0)
    }

    fn add_mark(&mut self, label: String, x: f64) {
        self.pending_log_lines
            .push(format!("MARK [{}]: {label} (sample {x})", get_timestamp()));
        self.last_error = Some(format!("📌 {label} at sample {x}"));
        self.marks.push(Mark { x, label });
        if self.marks.len() > MAX_MARKS {
            self.marks.remove(0);
        }
    }

    /// Mark by hand. While paused this is the end of the frozen view
    fn mark_now(&mut self) {
        self.manual_marks += 1;
        let x = self.frozen.as_ref().map_or(self.last_x(), |v| v.last_x);
        self.add_mark(format!("Mark {}", self.manual_marks), x);
    }

    fn toggle_pause(&mut self) {
        self.paused = !self.paused;
        self.frozen = self.paused.then(|| self.snapshot());
    }

    fn swap_frozen(&mut self) {
        if let Some(view) = self.frozen.as_mut() {
            std::mem::swap(&mut self.sensors, &mut view.sensors);
            std::mem::swap(&mut self.sensor_order, &mut view.sensor_order);
            std::mem::swap(&mut self.global_y_min, &mut view.global_y_min);
            std::mem::swap(&mut self.global_y_max, &mut view.global_y_max);
        }
    }

    fn is_visible(&self, name: &str) -> bool {
        self.solo.as_deref().is_none_or(|solo| solo == name)
    }

    /// Sensors drawn in the chart, in insertion order
    fn visible_sensors(&self) -> impl Iterator<Item = &SensorData> {
        self.sensor_order
            .iter()
            .filter(|name| self.is_visible(name))
            .filter_map(|name| self.sensors.get(name))
    }

    /// The sensor list on screen, which is the snapshot while paused
    fn shown_order(&self) -> &[String] {
        self.frozen
            .as_ref()
            .map_or(&self.sensor_order, |view| &view.sensor_order)
    }

    /// Show only the sensor at `index`, or all of them if it is already solo
    fn toggle_solo(&mut self, index: usize) {
        if let Some(name) = self.shown_order().get(index).cloned() {
            self.solo = (self.solo.as_ref() != Some(&name)).then_some(name);
        }
    }

    /// Step through: all, first sensor, second sensor, ..., all
    fn cycle_solo(&mut self) {
        let order = self.shown_order();
        let next = match &self.solo {
            None => 0,
            Some(solo) => order
                .iter()
                .position(|name| name == solo)
                .map_or(0, |i| i + 1),
        };
        self.solo = order.get(next).cloned();
    }

    /// Smallest and largest value among the visible sensors
    fn value_range(&self) -> (f64, f64) {
        match self.solo.as_ref().and_then(|name| self.sensors.get(name)) {
            Some(sensor) => (sensor.min_value, sensor.max_value),
            None => (self.global_y_min, self.global_y_max),
        }
    }

    fn export(&mut self, mode: ExportMode, config: &MergedConfig) {
        let timestamp = get_timestamp().replace(":", "-");
        let basename = format!("comchan_plot_{}", timestamp);

        self.last_error = Some(
            match crate::export::export_plot_with_mode(
                mode,
                self.solo.as_deref(),
                &self.export_data,
                &self.marks,
                &basename,
                &config.export_format,
                &self.sensor_order,
                &config.plot_title,
                config.dark_mode,
                config.chart.clone(),
            ) {
                Ok(files) => format!("✅ Exported to {}", files.join(", ")),
                Err(e) => format!("❌ Export failed: {}", e),
            },
        );
    }

    fn get_or_create_sensor(&mut self, name: &str) -> &mut SensorData {
        if !self.sensors.contains_key(name) {
            let color = get_color_for_index(self.sensor_order.len());
            self.sensors
                .insert(name.to_string(), SensorData::new(name.to_string(), color));
            self.sensor_order.push(name.to_string());
        }
        self.sensors.get_mut(name).unwrap()
    }

    fn handle_script_actions(
        &mut self,
        actions: Vec<ScriptAction>,
        plots: &mut Vec<(String, f64)>,
    ) {
        // Call before the readings are ingested, so marks get their sample number
        let has_readings = !plots.is_empty()
            || actions
                .iter()
                .any(|a| matches!(a, ScriptAction::Plot { .. }));
        let x = if has_readings { self.x } else { self.last_x() };

        for action in actions {
            match action {
                ScriptAction::Log(msg) => {
                    self.pending_log_lines
                        .push(format!("SCRIPT [{}]: {msg}", get_timestamp()));
                    self.pending_logs.push(msg);
                }
                ScriptAction::Write(data) => self.pending_writes.push(data),
                ScriptAction::Plot { name, value } => plots.push((name, value)),
                ScriptAction::Mark(label) => self.add_mark(clean_label(&label), x),
            }
        }
    }

    fn ingest_line(
        &mut self,
        line: &str,
        max_points: usize,
        log_writer: &mut Option<BufWriter<std::fs::File>>,
    ) {
        let clean = line.trim();

        if self.lines_discarded < DISCARD_FIRST_LINES {
            self.lines_discarded += 1;
            return;
        }

        let mut readings = parse_sensor_data(clean);
        if let Some(host) = self.script.as_mut() {
            // Scripts are documented to receive ANSI-stripped lines.
            let actions = host.on_serial(&crate::monitor::strip_ansi(clean));
            self.handle_script_actions(actions, &mut readings);
        }
        self.ingest_readings(readings, max_points);
        // Before the next line is logged, so the log stays in order
        self.write_log_lines(log_writer);
    }

    fn write_log_lines(&mut self, log_writer: &mut Option<BufWriter<std::fs::File>>) {
        for log_line in std::mem::take(&mut self.pending_log_lines) {
            if let Some(writer) = log_writer {
                let _ = writeln!(writer, "{log_line}");
                let _ = writer.flush();
            }
        }
    }

    /// Feed (name, value) pairs into the CSV stream, sensors and export buffers.
    fn ingest_readings(&mut self, readings: Vec<(String, f64)>, max_points: usize) {
        if readings.is_empty() {
            return;
        }

        if let Some(streamer) = &mut self.csv_streamer {
            let _ = streamer.write_row(&readings);
        }

        for (name, value) in readings {
            let x = self.x;
            let sensor = self.get_or_create_sensor(name.as_ref());
            sensor.add_point(x, value, max_points);

            // Feed the hashmap (Never trims data)
            let series = self.export_data.entry(name.to_string()).or_default();

            series.push((x, value));

            if series.len() > self.export_limit {
                let drop_count = self.export_limit / 10; // Drop oldest 10% of data
                series.drain(0..drop_count);
            }

            if value < self.global_y_min {
                self.global_y_min = value;
            }
            if value > self.global_y_max {
                self.global_y_max = value;
            }
        }

        self.x += 1.0;
        self.total_samples += 1;
        self.samples_this_second += 1;

        // Update sample rate every second
        let elapsed = self.last_rate_update.elapsed();
        if elapsed >= Duration::from_secs(1) {
            self.sample_rate = self.samples_this_second;
            self.samples_this_second = 0;
            self.last_rate_update = Instant::now();
        }
    }

    fn x_bounds(&self) -> [f64; 2] {
        let mut min_x = f64::INFINITY;
        let mut max_x = f64::NEG_INFINITY;

        for sensor in self.visible_sensors() {
            if let (Some(first), Some(last)) = (sensor.data.first(), sensor.data.last()) {
                if first.0 < min_x {
                    min_x = first.0;
                }
                if last.0 > max_x {
                    max_x = last.0;
                }
            }
        }

        if min_x.is_finite() && max_x.is_finite() {
            [min_x, max_x]
        } else {
            [0.0, 10.0]
        }
    }

    fn y_bounds(&self) -> [f64; 2] {
        let (min, max) = self.value_range();
        if min.is_finite() && max.is_finite() {
            if min == max {
                [min - 1.0, max + 1.0]
            } else {
                let padding = (max - min) * 0.1;
                [min - padding, max + padding]
            }
        } else {
            [-1.0, 1.0]
        }
    }

    fn uptime_str(&self) -> String {
        let secs = self.start_time.elapsed().as_secs();
        format!(
            "{:02}:{:02}:{:02}",
            secs / 3600,
            (secs % 3600) / 60,
            secs % 60
        )
    }

    fn histogram_datasets(&self) -> Vec<HistSeries> {
        let (min, max) = self.value_range();
        let (ymin, ymax) = if min.is_finite() && max.is_finite() {
            if (max - min).abs() < f64::EPSILON {
                (min - 1.0, max + 1.0)
            } else {
                (min, max)
            }
        } else {
            (-1.0, 1.0)
        };

        let range = (ymax - ymin).max(f64::EPSILON);
        let bin_width = range / HIST_BINS as f64;

        self.visible_sensors()
            .filter_map(|sensor| {
                if !sensor.has_data() {
                    return None;
                }

                let mut counts = [0u32; HIST_BINS];

                for &(_, y) in &sensor.data {
                    let idx = ((y - ymin) / bin_width).floor() as isize;
                    let idx = idx.clamp(0, (HIST_BINS as isize) - 1) as usize;
                    counts[idx] += 1;
                }

                let points: Vec<(f64, f64)> = counts
                    .iter()
                    .enumerate()
                    .map(|(i, &c)| {
                        let center = ymin + (i as f64 + 0.5) * bin_width;
                        (center, c as f64)
                    })
                    .collect();

                Some((sensor.name.clone(), sensor.color, points))
            })
            .collect()
    }
}

// ── Main entry point ──────────────────────────────────────────────────────────

pub fn run_plotter_mode(
    config: MergedConfig,
    port_name: String,
    passed_port: Option<Box<dyn serialport::SerialPort>>,
    passed_rtt: Option<crate::rtt_reader::RttDefmtReader>,
    #[cfg(feature = "ble")] active_ble_rx: Option<std::sync::mpsc::Receiver<crate::ble::BleEvent>>,
) -> Result<crate::AppExitState, Box<dyn std::error::Error>> {
    // The Fix: Prevent BLE from attempting to initialize a physical USB serial port
    let skip_serial =
        config.simulate || config.replay_file.is_some() || config.rtt || port_name == "BLE_STREAM";

    let has_passed_port = passed_port.is_some();

    let serial_settings = if !skip_serial {
        Some((
            parse_data_bits(config.data_bits)?,
            parse_stop_bits(config.stop_bits)?,
            parse_parity(&config.parity)?,
            parse_flow_control(&config.flow_control)?,
        ))
    } else {
        None
    };

    let mut port = if let Some(p) = passed_port {
        Some(p)
    } else if skip_serial {
        None
    } else {
        let (data_bits, stop_bits, parity, flow_control) = serial_settings.unwrap();

        let mut opened = None;
        for _ in 0..20 {
            match open_serial_port(
                &port_name,
                config.baud,
                config.timeout_ms,
                data_bits,
                stop_bits,
                parity,
                flow_control,
            ) {
                Ok(p) => {
                    opened = Some(p);
                    break;
                }
                Err(_) => std::thread::sleep(Duration::from_millis(50)),
            }
        }

        opened
    };
    let mut rtt_reader = if let Some(r) = passed_rtt {
        Some(r)
    } else if config.rtt {
        let elf = config.elf.as_deref().unwrap_or("");

        if elf.is_empty() {
            return Err("RTT mode requires an ELF file. Use --elf <path>".into());
        }
        Some(RttDefmtReader::new(elf, config.chip.clone())?)
    } else {
        None
    };

    let script_loaded = match &config.script {
        Some(path) => Some(ScriptHost::load(path).map_err(|e| format!("Script error: {e}"))?),
        None => None,
    };

    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen)?;
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;

    let mut log_writer: Option<BufWriter<std::fs::File>> =
        if let Some(ref log_path) = config.log_file {
            let file = OpenOptions::new()
                .create(true)
                .append(true)
                .open(log_path)?;
            Some(BufWriter::new(file))
        } else {
            None
        };

    if !has_passed_port && !skip_serial {
        let delay = config.reset_delay_ms;
        if delay > 0 {
            std::thread::sleep(Duration::from_millis(delay));
        }
    }

    if let Some(p) = port.as_mut() {
        let _ = p.clear(serialport::ClearBuffer::Input);
    }

    let csv_streamer = config
        .csv_file
        .as_ref()
        .and_then(|path| crate::export::CsvStreamer::new(path).ok());

    let mut session_replayer = if let Some(ref path) = config.replay_file {
        Some(
            crate::replay::SessionReplayer::new(path, config.replay_speed)
                .map_err(|e| format!("Failed to open replay file '{}' : {}", path, e))?,
        )
    } else {
        None
    };

    let mut state = PlotterState::new(config.export_limit, csv_streamer, config.obj_file.clone());
    if let Some((host, actions)) = script_loaded {
        state.script = Some(host);
        let mut start_plots = Vec::new();
        state.handle_script_actions(actions, &mut start_plots);
        state.ingest_readings(start_plots, config.plot_points);
        state.write_log_lines(&mut log_writer);
    }
    let mut serial_buf = [0u8; 1024];

    if let crate::config::BrailleModel::Custom(ref path) = config.braille {
        if path.to_lowercase().ends_with(".obj") {
            #[cfg(feature = "ratty")]
            {
                match std::fs::read_to_string(path) {
                    Ok(obj_data) => match ratatui_wireframe::model::Model::from_obj(&obj_data) {
                        Ok(render_model) => state.custom_model = Some(render_model),
                        Err(e) => {
                            state.last_error = Some(format!("OBJ Parse Error in {}: {}", path, e))
                        }
                    },
                    Err(e) => state.last_error = Some(format!("Failed to read {}: {}", path, e)),
                }
            }
            #[cfg(not(feature = "ratty"))]
            {
                state.last_error = Some(
                    "OBJ parsing requires the ratty feature. Recompile with --features ratty"
                        .to_string(),
                );
            }
        } else {
            // ── Route to the legacy .wrfm parser ──
            match wrfm::WrfmModel::from_file(path) {
                Ok(parsed_wrfm) => {
                    let render_model = ratatui_wireframe::model::Model::from_wrfm(parsed_wrfm);
                    state.custom_model = Some(render_model);
                }
                Err(e) => {
                    state.last_error = Some(format!("Failed to load {}: {}", path, e));
                }
            }
        }
    }

    let mut last_draw = Instant::now();
    const MIN_DRAW_INTERVAL: Duration = Duration::from_millis(33);
    let mut needs_draw = true;

    loop {
        // ── Input handling ────────────────────────────────────────────────────
        if event::poll(Duration::from_millis(5))?
            && let event::Event::Key(key) = event::read()?
            // Windows also reports releases, which would undo every toggle
            && key.kind == KeyEventKind::Press
        {
            needs_draw = true;
            if state.show_help {
                state.show_help = false;
                continue;
            }

            if state.show_export_prompt {
                let mode = match key.code {
                    KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => break,
                    KeyCode::Char('1' | 'a') => Some(ExportMode::All),
                    KeyCode::Char('2' | 'c') => Some(ExportMode::Current),
                    KeyCode::Char('3' | 's') => Some(ExportMode::Separate),
                    KeyCode::Char('q') | KeyCode::Esc => None,
                    _ => continue,
                };
                state.show_export_prompt = false;
                if let Some(mode) = mode {
                    state.export(mode, &config);
                }
                continue;
            }

            match key.code {
                // Solo a sensor. These come first so Alt+1/2 do not switch tabs
                KeyCode::Char(c @ '0'..='9') if key.modifiers.contains(KeyModifiers::ALT) => {
                    match c.to_digit(10).and_then(|n| n.checked_sub(1)) {
                        Some(index) => state.toggle_solo(index as usize),
                        None => state.solo = None,
                    }
                }
                KeyCode::Char('s') if key.modifiers.is_empty() => state.cycle_solo(),

                KeyCode::Char('?') => state.show_help = true,
                KeyCode::Char('m') if key.modifiers.is_empty() => {
                    state.mark_now();
                    state.write_log_lines(&mut log_writer);
                }
                KeyCode::Char('q') | KeyCode::Esc => break,
                KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => break,

                // Switch Modes
                KeyCode::Char('p') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                    disable_raw_mode().ok();
                    execute!(terminal.backend_mut(), LeaveAlternateScreen).ok();
                    return Ok(crate::AppExitState::SwitchToMonitor {
                        port,
                        rtt_reader,
                        #[cfg(feature = "ble")]
                        ble_rx: active_ble_rx,
                    });
                }

                // Detach
                KeyCode::Char('g') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                    disable_raw_mode().ok();
                    execute!(terminal.backend_mut(), LeaveAlternateScreen).ok();
                    return Ok(crate::AppExitState::Detach {
                        port: None,
                        rtt_reader: None,
                        #[cfg(feature = "ble")]
                        ble_rx: active_ble_rx,

                        resume_plotter: true,
                        port_name: port_name.clone(),
                    });
                }
                // Space: pause / resume
                KeyCode::Char(' ') => {
                    state.toggle_pause();
                }

                // Tab changing
                KeyCode::Char('1') => {
                    state.active_tab = ActiveTab::Chart2D;
                }
                KeyCode::Char('2') => {
                    state.active_tab = ActiveTab::Wireframe3D;
                }

                KeyCode::Tab => {
                    state.active_tab = match state.active_tab {
                        ActiveTab::Chart2D => ActiveTab::Wireframe3D,
                        ActiveTab::Wireframe3D => ActiveTab::Chart2D,
                    }
                }

                // 'c': clear all data
                KeyCode::Char('c') => {
                    state.sensors.clear();
                    state.sensor_order.clear();
                    state.export_data.clear();
                    state.marks.clear();
                    state.manual_marks = 0;
                    state.solo = None;
                    state.x = 0.0;
                    state.global_y_min = f64::INFINITY;
                    state.global_y_max = f64::NEG_INFINITY;
                    state.total_samples = 0;
                    state.display_pitch = 0.0;
                    state.display_roll = 0.0;
                    state.display_yaw = 0.0;
                    if state.paused {
                        state.frozen = Some(state.snapshot());
                    }
                }

                // "CTRL+S" to export data
                KeyCode::Char('s') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                    match config.export_mode {
                        ExportMode::Ask => state.show_export_prompt = true,
                        mode => state.export(mode, &config),
                    }
                }

                KeyCode::Up => {
                    state.sensor_scroll = state.sensor_scroll.saturating_sub(1);
                }
                KeyCode::Down => {
                    state.sensor_scroll = state.sensor_scroll.saturating_add(1);
                }

                _ => {}
            }
        }

        // ── Serial read ───────────────────────────────────────────────────────

        let samples_before = state.total_samples;

        if port.is_none()
            && let Some((data_bits, stop_bits, parity, flow_control)) = serial_settings
        {
            match open_serial_port(
                &port_name,
                config.baud,
                config.timeout_ms,
                data_bits,
                stop_bits,
                parity,
                flow_control,
            ) {
                Ok(p) => {
                    if config.reset_delay_ms > 0 {
                        std::thread::sleep(Duration::from_millis(config.reset_delay_ms));
                    }
                    let _ = p.clear(serialport::ClearBuffer::Input);
                    port = Some(p);
                    state.last_error = Some(format!("Reconnected to {port_name}"));
                    needs_draw = true;
                }
                Err(_) => {
                    state.last_error = Some(format!("Waiting for {port_name}..."));
                    needs_draw = true;
                    std::thread::sleep(Duration::from_millis(200));
                }
            }
        }

        for msg in std::mem::take(&mut state.pending_logs) {
            state.last_error = Some(format!("[script] {msg}"));
        }

        if !state.pending_writes.is_empty() {
            let writes = std::mem::take(&mut state.pending_writes);
            match port.as_mut() {
                Some(p) => {
                    for w in writes {
                        if let Err(e) = p.write_all(w.as_bytes()) {
                            state.last_error = Some(format!("[script] write failed: {e}"));
                            if let Some(ref mut writer) = log_writer {
                                let _ = writeln!(
                                    writer,
                                    "ERROR [{}]: Script write error: {}",
                                    get_timestamp(),
                                    e
                                );
                                let _ = writer.flush();
                            }
                            break;
                        }
                        if let Some(ref mut writer) = log_writer {
                            let _ = writeln!(writer, "TX [{}]: {}", get_timestamp(), w.trim_end());
                            let _ = writer.flush();
                        }
                    }
                    let _ = p.flush();
                }
                None => {
                    state.last_error = Some("[script] write ignored (no serial port)".to_string());
                }
            }
        }

        if config.simulate {
            let t = state.x * 0.1;
            let pitch = (t * 0.5).sin() * 45.0;
            let roll = (t * 0.8).cos() * 30.0;
            let yaw = (t * 2.0) % 360.0;

            for line in [
                format!("Pitch: {pitch:.2}"),
                format!("Roll: {roll:.2}"),
                format!("Yaw: {yaw:.2}"),
            ] {
                log_rx(&mut log_writer, &line);
                state.ingest_line(&line, config.plot_points, &mut log_writer);
            }

            std::thread::sleep(Duration::from_millis(50));
        }

        if let Some(ref mut replayer) = session_replayer {
            if let Some(ref mut streamer) = state.csv_streamer {
                streamer.begin_batch();
            }
            for _ in 0..crate::replay::MAX_BATCH {
                match replayer.next_payload() {
                    crate::replay::ReplayEvent::Payload(payload) => {
                        buffer_rx(&mut log_writer, &payload);
                        state.ingest_line(&payload, config.plot_points, &mut log_writer);
                    }
                    crate::replay::ReplayEvent::Waiting => break,
                    crate::replay::ReplayEvent::Eof => {
                        std::thread::sleep(Duration::from_millis(100));
                        break;
                    }
                }
            }
            flush_log(&mut log_writer);
            if let Some(ref mut streamer) = state.csv_streamer {
                let _ = streamer.end_batch();
            }
        }

        if let Some(reader) = rtt_reader.as_mut() {
            // Drain RTT/DEFMT buffer
            match reader.poll_logs() {
                Ok(logs) => {
                    for line in logs {
                        if let Some(ref mut writer) = log_writer {
                            let _ =
                                writeln!(writer, "RX [{}]: {}", get_timestamp(), line.trim_end());
                            let _ = writer.flush();
                        }
                        state.ingest_line(&line, config.plot_points, &mut log_writer);
                    }
                }
                Err(e) => {
                    state.last_error = Some(format!("RTT lost: {}. Reconnecting...", e));

                    let elf = config.elf.as_deref().unwrap_or("");
                    match RttDefmtReader::new(elf, config.chip.clone()) {
                        Ok(new_reader) => {
                            *reader = new_reader;
                            state.last_error = Some("RTT re-connected!".to_string());
                        }
                        Err(err) => {
                            state.last_error = Some(format!("RTT re-connect failed: {}", err));

                            std::thread::sleep(Duration::from_millis(500));
                        }
                    }
                }
            }
        }

        #[cfg(feature = "ble")]
        {
            if let Some(rx) = active_ble_rx.as_ref() {
                // Fix #2: Limit the number of BLE messages processed per frame iteration to prevent UI lockups
                let mut messages_processed = 0;
                const MAX_MESSAGES_PER_FRAME: usize = 32;

                while messages_processed < MAX_MESSAGES_PER_FRAME {
                    if let Ok(event) = rx.try_recv() {
                        // Fix #1 (Receiver): Catch the disconnect control string from ble.rs
                        match event {
                            crate::ble::BleEvent::Disconnected => {
                                state.last_error = Some("❌ BLE Connection Lost.".to_string());
                                break;
                            }
                            crate::ble::BleEvent::Payload(text) => {
                                state.receive_buf.push_str(&text);
                                messages_processed += 1;

                                while let Some(pos) = state.receive_buf.find('\n') {
                                    let line = state.receive_buf.drain(..=pos).collect::<String>();

                                    if let Some(ref mut writer) = log_writer {
                                        let _ = writeln!(
                                            writer,
                                            "RX [{}]: {}",
                                            get_timestamp(),
                                            line.trim_end()
                                        );
                                        let _ = writer.flush();
                                    }

                                    state.ingest_line(&line, config.plot_points, &mut log_writer);
                                }
                            }
                        }
                    } else {
                        break; // Channel is empty, exit the drain loop
                    }
                }
            }
        }

        if let Some(p) = port.as_mut() {
            // DRAIN LOOP: Pull all available data from the OS buffer before rendering
            let mut drain_iters = 0;
            const MAX_DRAIN_SIZE: usize = 10; // 10 iterations * 1024 byte = 10kB max per frame

            loop {
                if drain_iters >= MAX_DRAIN_SIZE {
                    break;
                }

                drain_iters += 1;
                match p.bytes_to_read() {
                    Ok(avail) if avail > 0 => match p.read(&mut serial_buf) {
                        Ok(n) if n > 0 => {
                            let chunk = String::from_utf8_lossy(&serial_buf[..n]);
                            state.receive_buf.push_str(&chunk);

                            while let Some(pos) = state.receive_buf.find('\n') {
                                let line = state.receive_buf.drain(..=pos).collect::<String>();

                                if let Some(ref mut writer) = log_writer {
                                    let _ = writeln!(
                                        writer,
                                        "RX [{}]: {}",
                                        get_timestamp(),
                                        line.trim_end()
                                    );
                                    let _ = writer.flush();
                                }

                                state.ingest_line(&line, config.plot_points, &mut log_writer);
                            }
                        }
                        Ok(_) => break,
                        Err(ref e) if e.kind() == io::ErrorKind::TimedOut => break,
                        Err(e) => {
                            state.last_error = Some(format!("Read error: {}", e));
                            break;
                        }
                    },
                    Ok(_) => break, // Break the drain loop if the OS buffer is empty
                    Err(e) => {
                        state.last_error = Some(format!("Read error: {}", e));
                        break;
                    }
                }
            }
        }

        if state.total_samples != samples_before {
            needs_draw = true;
        }

        if !needs_draw && last_draw.elapsed() < MIN_DRAW_INTERVAL {
            continue;
        }

        needs_draw = false;
        last_draw = Instant::now();

        state.swap_frozen();

        // ---Smooth Interpolation (Lerp) ----------
        let now = Instant::now();
        let dt = now.duration_since(state.last_frame_time).as_secs_f64();
        state.last_frame_time = now;

        let target_pitch = state.sensors.get("Pitch").map_or(0.0, |s| s.current_value);
        let target_yaw = state.sensors.get("Yaw").map_or(0.0, |s| s.current_value);
        let target_roll = state.sensors.get("Roll").map_or(0.0, |s| s.current_value);

        // Speed multiplier. Higher = faster snapping, Lower = smoother but floaty
        let lerp_speed = 15.0;
        let amount = if state.paused {
            0.0
        } else {
            (lerp_speed * dt).clamp(0.0, 1.0)
        };

        // Calculate shortest path for Euler angles to prevent backwards spinning on 360 wrap-around
        let pitch_diff = (target_pitch - state.display_pitch + 180.0).rem_euclid(360.0) - 180.0;
        let yaw_diff = (target_yaw - state.display_yaw + 180.0).rem_euclid(360.0) - 180.0;
        let roll_diff = (target_roll - state.display_roll + 180.0).rem_euclid(360.0) - 180.0;

        state.display_pitch = (state.display_pitch + pitch_diff * amount).rem_euclid(360.0);
        state.display_yaw = (state.display_yaw + yaw_diff * amount).rem_euclid(360.0);
        state.display_roll = (state.display_roll + roll_diff * amount).rem_euclid(360.0);

        // ── Render ────────────────────────────────────────────────────────────
        // let x_bounds = state.x_bounds();
        // let y_bounds = state.y_bounds();
        //
        // // Pre-compute labels before the closure borrows state
        // let x_labels = [
        //     format!("{:.0}", x_bounds[0]),
        //     format!("{:.0}", (x_bounds[0] + x_bounds[1]) / 2.0),
        //     format!("{:.0}", x_bounds[1]),
        // ];
        // let y_labels = [
        //     format!("{:.2}", y_bounds[0]),
        //     format!("{:.2}", (y_bounds[0] + y_bounds[1]) / 2.0),
        //     format!("{:.2}", y_bounds[1]),
        // ];

        let pause_indicator = if state.paused { " ⏸ PAUSED" } else { "" };
        let uptime = state.uptime_str();
        let sample_rate = state.sample_rate;
        let total_samples = state.total_samples;
        let sensor_count = state.sensors.len();
        let last_error = state.last_error.clone();
        let baud = config.baud;
        let port_name_disp = port_name.clone();

        // Build sidebar rows before the draw closure
        let sidebar_rows: Vec<(String, Color, f64, f64, f64, bool)> = state
            .sensor_order
            .iter()
            .filter_map(|name| {
                state.sensors.get(name).map(|s| {
                    (
                        s.name.clone(),
                        s.color,
                        s.current_value,
                        s.min_value,
                        s.max_value,
                        state.is_visible(name),
                    )
                })
            })
            .collect();

        // Build datasets
        // let datasets: Vec<Dataset> = state
        //     .sensor_order
        //     .iter()
        //     .filter_map(|name| state.sensors.get(name))
        //     .filter(|s| s.has_data())
        //     .map(|sensor| {
        //         Dataset::default()
        //             .marker(symbols::Marker::Braille)
        //             .graph_type(GraphType::Line)
        //             .style(Style::default().fg(sensor.color))
        //             .data(&sensor.data)
        //     })
        //     .collect();
        let hist_owned: Vec<HistSeries> = if matches!(config.chart, ChartType::Hist) {
            state.histogram_datasets()
        } else {
            Vec::new()
        };

        let graph_type = match config.chart {
            ChartType::Line => GraphType::Line,
            ChartType::Bar | ChartType::Hist => GraphType::Bar,
            ChartType::Scatter => GraphType::Scatter,
        };

        let marker = match config.chart {
            ChartType::Line => symbols::Marker::Braille,
            ChartType::Bar | ChartType::Hist => symbols::Marker::Block,
            ChartType::Scatter => symbols::Marker::Dot,
        };

        let datasets: Vec<Dataset> = if matches!(config.chart, ChartType::Hist) {
            hist_owned
                .iter()
                .map(|(_, color, points)| {
                    Dataset::default()
                        .marker(marker)
                        .graph_type(graph_type)
                        .style(Style::default().fg(*color))
                        .data(points)
                })
                .collect()
        } else {
            state
                .sensor_order
                .iter()
                .filter(|name| state.solo.as_ref().is_none_or(|solo| solo == *name))
                .filter_map(|name| state.sensors.get(name))
                .filter(|s| s.has_data())
                .map(|sensor| {
                    Dataset::default()
                        .marker(marker)
                        .graph_type(graph_type)
                        .style(Style::default().fg(sensor.color))
                        .data(&sensor.data)
                })
                .collect()
        };

        let (x_bounds, y_bounds, x_title, y_title) = if matches!(config.chart, ChartType::Hist) {
            let mut max_count = 1.0_f64;
            for (_, _, pts) in &hist_owned {
                for &(_, c) in pts {
                    if c > max_count {
                        max_count = c;
                    }
                }
            }

            let [y_min, y_max] = state.y_bounds();
            ([y_min, y_max], [0.0, max_count * 1.1], "Value", "Count")
        } else {
            (state.x_bounds(), state.y_bounds(), "Sample", "Value")
        };

        // Each mark is a labelled vertical line on the live chart
        let visible_marks: Vec<(f64, String)> = state
            .marks
            .iter()
            .filter(|_| !matches!(config.chart, ChartType::Hist))
            .filter(|m| m.x >= x_bounds[0] && m.x <= x_bounds[1])
            .map(|m| (m.x, m.label.clone()))
            .collect();
        let mark_lines: Vec<[(f64, f64); 2]> = visible_marks
            .iter()
            .map(|&(x, _)| [(x, y_bounds[0]), (x, y_bounds[1])])
            .collect();
        let mut datasets = datasets;
        datasets.extend(mark_lines.iter().map(|line| {
            Dataset::default()
                .marker(symbols::Marker::Braille)
                .graph_type(GraphType::Line)
                .style(Style::default().fg(MARK_COLOR))
                .data(line)
        }));

        let x_labels = [
            format!("{:.2}", x_bounds[0]),
            format!("{:.2}", (x_bounds[0] + x_bounds[1]) / 2.0),
            format!("{:.2}", x_bounds[1]),
        ];

        let y_labels = [
            format!("{:.2}", y_bounds[0]),
            format!("{:.2}", (y_bounds[0] + y_bounds[1]) / 2.0),
            format!("{:.2}", y_bounds[1]),
        ];

        let solo_label = state
            .solo
            .as_ref()
            .map(|name| format!("  [only {name}]"))
            .unwrap_or_default();

        terminal.draw(|f| {
            let outer = Layout::default()
                .direction(Direction::Vertical)
                .constraints([Constraint::Min(3), Constraint::Length(3)])
                .split(f.area());

            let main_row = Layout::default()
                .direction(Direction::Horizontal)
                .constraints([Constraint::Min(10), Constraint::Length(28)])
                .split(outer[0]);

            match state.active_tab {
                ActiveTab::Chart2D => {
                    let chart_title = format!(
                        " 󰕾 ComChan Plotter  [{}]  {}  {}  {} sensors{}{}",
                        config.chart,
                        port_name_disp,
                        baud,
                        sensor_count,
                        solo_label,
                        pause_indicator
                    );

                    let chart = Chart::new(datasets)
                        .block(
                            Block::default()
                                .title(Span::styled(
                                    chart_title,
                                    Style::default()
                                        .fg(Color::White)
                                        .add_modifier(Modifier::BOLD),
                                ))
                                .borders(Borders::ALL)
                                .border_style(Style::default().fg(Color::DarkGray)),
                        )
                        .x_axis(
                            Axis::default()
                                .title(Span::styled(x_title, Style::default().fg(Color::Gray)))
                                .style(Style::default().fg(Color::DarkGray))
                                .bounds(x_bounds)
                                .labels(vec![
                                    x_labels[0].as_str(),
                                    x_labels[1].as_str(),
                                    x_labels[2].as_str(),
                                ]),
                        )
                        .y_axis(
                            Axis::default()
                                .title(Span::styled(y_title, Style::default().fg(Color::Gray)))
                                .style(Style::default().fg(Color::DarkGray))
                                .bounds(y_bounds)
                                .labels(vec![
                                    y_labels[0].as_str(),
                                    y_labels[1].as_str(),
                                    y_labels[2].as_str(),
                                ]),
                        );

                    f.render_widget(chart, main_row[0]);

                    let graph = graph_area(main_row[0], &x_labels[0], &y_labels);
                    draw_mark_labels(f.buffer_mut(), graph, x_bounds, &visible_marks);

                    // ── The Fix: Clear the GPU graphic ──
                    #[cfg(feature = "ratty")]
                    if let Some(graphic) = &mut state.ratty_engines {
                        // By rendering the hardware graphic into an empty 0x0 Area when not in 3D mode,
                        // we force the terminal engine to erase it so it doesn't bleed into the chart.
                        graphic.settings_mut().scale = 0.0;
                        f.render_widget(
                            &*graphic,
                            ratatui::layout::Rect {
                                x: main_row[0].x,
                                y: main_row[0].y,
                                width: 1,
                                height: 1,
                            },
                        );
                    }
                }

                ActiveTab::Wireframe3D => {
                    let pitch_deg = state.display_pitch;
                    let yaw_deg = state.display_yaw;
                    let roll_deg = state.display_roll;

                    let mut _rendered_3d = false;

                    #[cfg(feature = "ratty")]
                    if let Some(main_cube) = &mut state.ratty_engines {
                        let rot = [pitch_deg as f32, yaw_deg as f32, roll_deg as f32];
                        main_cube.settings_mut().scale = 0.25;
                        main_cube.settings_mut().rotation = rot;
                        f.render_widget(&*main_cube, main_row[0]);

                        // Static canvas gnomon — identical to WireframeWidget's axes, no rotation
                        let gnomon_area = {
                            let area = main_row[0];
                            let g_width = 18u16;
                            let g_height = 9u16;
                            ratatui::layout::Rect {
                                x: area.x + area.width.saturating_sub(g_width + 2),
                                y: area.y + area.height.saturating_sub(g_height + 1),
                                width: g_width.min(area.width),
                                height: g_height.min(area.height),
                            }
                        };

                        f.render_widget(ratatui::widgets::Clear, gnomon_area);

                        let gnomon_canvas = ratatui::widgets::canvas::Canvas::default()
                            .block(
                                Block::default()
                                    .borders(Borders::ALL)
                                    .border_style(Style::default().fg(Color::DarkGray)),
                            )
                            .marker(ratatui::symbols::Marker::Braille)
                            .x_bounds([-5.0, 5.0])
                            .y_bounds([-5.0, 5.0])
                            .paint(|ctx| {
                                let p_origin = (0.0, 0.0);
                                let p_x = (4.0, 0.0);
                                let p_y = (0.0, 3.5);
                                let p_z = (-2.8, -2.8);

                                ctx.draw(&ratatui::widgets::canvas::Line {
                                    x1: p_origin.0,
                                    y1: p_origin.1,
                                    x2: p_x.0,
                                    y2: p_x.1,
                                    color: Color::Red,
                                });
                                ctx.draw(&ratatui::widgets::canvas::Line {
                                    x1: p_origin.0,
                                    y1: p_origin.1,
                                    x2: p_y.0,
                                    y2: p_y.1,
                                    color: Color::Yellow,
                                });
                                ctx.draw(&ratatui::widgets::canvas::Line {
                                    x1: p_origin.0,
                                    y1: p_origin.1,
                                    x2: p_z.0,
                                    y2: p_z.1,
                                    color: Color::LightBlue,
                                });

                                ctx.print(
                                    p_x.0 + 0.2,
                                    p_x.1,
                                    ratatui::text::Span::styled(
                                        "X",
                                        Style::default().fg(Color::Red),
                                    ),
                                );
                                ctx.print(
                                    p_y.0,
                                    p_y.1 + 0.2,
                                    ratatui::text::Span::styled(
                                        "Y",
                                        Style::default().fg(Color::Yellow),
                                    ),
                                );
                                ctx.print(
                                    p_z.0 - 0.5,
                                    p_z.1 - 0.5,
                                    ratatui::text::Span::styled(
                                        "Z",
                                        Style::default().fg(Color::LightBlue),
                                    ),
                                );
                            });

                        f.render_widget(gnomon_canvas, gnomon_area);
                        _rendered_3d = true;
                    }

                    if !_rendered_3d {
                        let pitch = pitch_deg.to_radians();
                        let yaw = yaw_deg.to_radians();
                        let roll = roll_deg.to_radians();

                        let (selected_model, displayed_title) = match &config.braille {
                            crate::config::BrailleModel::Cube => (
                                ratatui_wireframe::model::Model::cube(),
                                "Rolling 3D Cube".to_string(),
                            ),
                            crate::config::BrailleModel::Tetrahedron => (
                                ratatui_wireframe::model::Model::tetrahedron(),
                                "Rolling 3D Tetrahedron".to_string(),
                            ),
                            crate::config::BrailleModel::Octahedron => (
                                ratatui_wireframe::model::Model::octahedron(),
                                "Rolling 3D Octahedron".to_string(),
                            ),
                            crate::config::BrailleModel::Custom(path) => {
                                if let Some(ref m) = state.custom_model {
                                    (m, format!("Rolling Custom 3D [{}]", path))
                                } else {
                                    (
                                        ratatui_wireframe::model::Model::cube(),
                                        format!("Error loading [{}], using Cube", path),
                                    )
                                }
                            }
                        };

                        let wireframe = WireframeWidget::new(pitch, yaw, roll)
                            .title(displayed_title)
                            .color(Color::Green)
                            .model(selected_model);

                        f.render_widget(wireframe, main_row[0]);
                    }
                }
            }

            // ── Sidebar (sensor stats) ────────────────────────────────────────
            let sidebar_block = Block::default()
                .title(Span::styled(
                    " Sensors ",
                    Style::default()
                        .fg(Color::Cyan)
                        .add_modifier(Modifier::BOLD),
                ))
                .borders(Borders::ALL)
                .border_style(Style::default().fg(Color::DarkGray));

            let inner = sidebar_block.inner(main_row[1]);
            f.render_widget(sidebar_block, main_row[1]);

            if sidebar_rows.is_empty() {
                let waiting = Paragraph::new("Waiting for\ndata…")
                    .style(Style::default().fg(Color::DarkGray))
                    .alignment(Alignment::Center);
                f.render_widget(waiting, inner);
            } else {
                // Each sensor gets 4 lines: name + cur/min/max + separator
                let mut lines: Vec<Line> = Vec::new();
                for (i, (name, color, cur, min, max, visible)) in sidebar_rows.iter().enumerate() {
                    // The number is the Alt+<n> key, hidden sensors are greyed out
                    let (marker, color) = if *visible {
                        ("●", *color)
                    } else {
                        ("○", Color::DarkGray)
                    };
                    lines.push(Line::from(vec![Span::styled(
                        format!("{} {} {}", marker, i + 1, name),
                        Style::default().fg(color).add_modifier(Modifier::BOLD),
                    )]));
                    lines.push(Line::from(vec![Span::styled(
                        format!("  now: {:.3}", cur),
                        Style::default().fg(Color::White),
                    )]));
                    lines.push(Line::from(vec![Span::styled(
                        format!("  min: {:.3}", min),
                        Style::default().fg(Color::Blue),
                    )]));
                    lines.push(Line::from(vec![Span::styled(
                        format!("  max: {:.3}", max),
                        Style::default().fg(Color::Red),
                    )]));
                    lines.push(Line::from(vec![Span::styled(
                        "  ─────────────",
                        Style::default().fg(Color::DarkGray),
                    )]));
                }

                // Scrollbar state
                let max_scroll = lines.len().saturating_sub(inner.height as usize);
                state.sensor_scroll = state.sensor_scroll.min(max_scroll);

                let mut scrollbar_state = ScrollbarState::default()
                    .content_length(max_scroll)
                    .position(state.sensor_scroll);

                let para = Paragraph::new(lines).scroll((state.sensor_scroll as u16, 0));
                f.render_widget(para, inner);

                f.render_stateful_widget(
                    Scrollbar::default().orientation(ScrollbarOrientation::VerticalRight),
                    inner,
                    &mut scrollbar_state,
                );
            }

            // ── Status bar ────────────────────────────────────────────────────
            let status_bg = if state.paused {
                Color::DarkGray
            } else {
                Color::Reset
            };

            let error_span = if let Some(ref err) = last_error {
                Span::styled(format!(" ⚠ {} ", err), Style::default().fg(Color::Red))
            } else {
                Span::raw("")
            };

            let status_line = Line::from(vec![
                Span::styled(format!(" ⏱ {}", uptime), Style::default().fg(Color::Green)),
                Span::raw("  "),
                Span::styled(
                    format!("󰩙 {} sps", sample_rate),
                    Style::default().fg(Color::Cyan),
                ),
                Span::raw("  "),
                Span::styled(
                    format!("󰆼 {} total", total_samples),
                    Style::default().fg(Color::Yellow),
                ),
                Span::raw("  "),
                error_span,
                Span::styled(
                    format!(" 🖥 {} ", state.terminal_type),
                    Style::default()
                        .fg(Color::Magenta)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled("  Press '?' for help ", Style::default().fg(Color::Cyan)),
            ]);

            let status_bar = Paragraph::new(status_line)
                .block(
                    Block::default()
                        .borders(Borders::ALL)
                        .border_style(Style::default().fg(Color::DarkGray)),
                )
                .style(Style::default().bg(status_bg));

            f.render_widget(status_bar, outer[1]);

            // ── Render Help Modal (Draw last so it stays on top) ──
            if state.show_help {
                let help_text = vec![
                    Line::from(""),
                    Line::from(" [?]          : Show / Hide this menu"),
                    Line::from(" [1] / [2]    : Switch between 2D Chart / 3D Wireframe"),
                    Line::from(" [Tab]        : Toggle views"),
                    Line::from(" [Space]      : Pause / Resume data flow"),
                    Line::from(" [c]          : Clear all plotter data"),
                    Line::from(" [m]          : Mark this moment"),
                    Line::from(" [Alt+1..9]   : Show only that sensor (again for all)"),
                    Line::from(" [Alt+0]      : Show all sensors"),
                    Line::from(" [s]          : Cycle through sensors"),
                    Line::from(" [Ctrl+S]     : Export 2D Chart to image"),
                    Line::from(" [Ctrl+P]     : Switch back to standard CLI Monitor"),
                    Line::from(" [q] or [Esc] : Quit Plotter"),
                    Line::from(" [Ctrl+C]     : Force Quit"),
                    Line::from(""),
                    Line::from(format!(
                        " Chart type    : {}  (set with --chart line|bar|scatter|hist)",
                        config.chart
                    )),
                    Line::from(" Press any key to close... ")
                        .style(Style::default().fg(Color::DarkGray)),
                ];

                let area = popup_area(64, help_text.len(), f.area());

                // Clear background
                f.render_widget(Clear, area);

                let help_block = Paragraph::new(help_text)
                    .block(
                        Block::default()
                            .title(" Plotter Shortcuts ")
                            .borders(Borders::ALL)
                            .border_style(Style::default().fg(Color::Cyan)),
                    )
                    .wrap(ratatui::widgets::Wrap { trim: false });

                f.render_widget(help_block, area);
            }

            if state.show_export_prompt {
                let current = state.solo.as_deref().unwrap_or("all streams shown");
                let prompt_text = vec![
                    Line::from(""),
                    Line::from(" [1] / [a] : All streams in one image"),
                    Line::from(format!(" [2] / [c] : Current view ({current})")),
                    Line::from(" [3] / [s] : Each stream as a separate image"),
                    Line::from(""),
                    Line::from(" [Esc] to cancel").style(Style::default().fg(Color::DarkGray)),
                ];
                let area = popup_area(52, prompt_text.len(), f.area());

                f.render_widget(Clear, area);
                f.render_widget(
                    Paragraph::new(prompt_text).block(
                        Block::default()
                            .title(" Export ")
                            .borders(Borders::ALL)
                            .border_style(Style::default().fg(Color::Cyan)),
                    ),
                    area,
                );
            }
        })?;

        state.swap_frozen();
    }

    // ── Cleanup ───────────────────────────────────────────────────────────────
    disable_raw_mode()?;
    execute!(terminal.backend_mut(), LeaveAlternateScreen)?;

    if !state.sensors.is_empty() {
        println!("\n{color_green}󰄨 Plotting Summary:{color_reset}");
        for name in &state.sensor_order {
            if let Some(s) = state.sensors.get(name) {
                println!(
                    "   {}: {} pts  min={:.3}  max={:.3}  last={:.3}",
                    s.name,
                    s.data.len(),
                    s.min_value,
                    s.max_value,
                    s.current_value,
                );
            }
        }
        println!(
            "   Total samples: {}  Uptime: {}",
            state.total_samples,
            state.uptime_str()
        );
    }

    Ok(crate::AppExitState::Quit)
}
