use crate::config::MergedConfig;
use crate::rtt_reader::RttDefmtReader;
use crate::serial::{
    get_timestamp, parse_data_bits, parse_flow_control, parse_parity, parse_stop_bits,
};
use inline_colorization::*;
use std::fs::OpenOptions;
use std::io::{self, BufWriter, Read, Write};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use crossterm::{
    cursor,
    event::{self, Event, KeyCode, KeyEvent, KeyModifiers},
    execute, terminal,
};

use pretty_hex::*;

use crate::scripting::{ScriptAction, ScriptHost};

enum MonitorCommand {
    Repaint(u8),
    SwitchMode,
    Detach,
    Quit,
}

pub(crate) fn strip_ansi(s: &str) -> String {
    let mut out = String::with_capacity(s.len());

    let mut chars = s.chars().peekable();

    while let Some(c) = chars.next() {
        if c == '\x1b' {
            match chars.peek() {
                Some('[') => {
                    chars.next();

                    for ch in chars.by_ref() {
                        if ch.is_ascii_alphabetic() {
                            break;
                        }
                    }
                }
                _ => {
                    chars.next();
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// Like `write_all`, but also reports how many bytes were written before an
/// error, so a failed command can be re-queued without repeating its prefix.
fn write_tracked(port: &mut dyn Write, data: &[u8]) -> (usize, io::Result<()>) {
    let mut written = 0;
    while written < data.len() {
        match port.write(&data[written..]) {
            Ok(0) => return (written, Err(io::ErrorKind::WriteZero.into())),
            Ok(n) => written += n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return (written, Err(e)),
        }
    }
    (written, Ok(()))
}

/// Script writes waiting for a connection. Anything still queued when the
/// monitor exits (quit, detach, mode switch) is reported instead of vanishing.
#[derive(Default)]
struct PendingScriptWrites(Vec<String>);

impl Drop for PendingScriptWrites {
    fn drop(&mut self) {
        if !self.0.is_empty() {
            eprint!(
                "\r\n{color_yellow}[script] {} queued write(s) were never sent: {:?}{color_reset}\r\n",
                self.0.len(),
                self.0
            );
        }
    }
}

/// Apply what a script asked for. `Plot` values are appended to `plots`
/// (monitor mode only uses them for CSV export).
///
/// If a serial write fails, that write and every later write are returned
/// unsent (log and plot actions are still applied), so the caller can mark the
/// connection lost and re-queue them for the next connection. For the write
/// that failed, only the bytes the device has not received yet are returned
/// (a partial write is not repeated); later writes are returned whole.
fn apply_script_actions(
    actions: Vec<ScriptAction>,
    mut port: Option<&mut Box<dyn serialport::SerialPort>>,
    log_writer: &mut Option<BufWriter<std::fs::File>>,
    plots: &mut Vec<(String, f64)>,
) -> Vec<String> {
    let mut unsent: Vec<String> = Vec::new();
    let mut write_failed = false;
    for action in actions {
        match action {
            ScriptAction::Log(msg) => {
                print!("\r{color_cyan}[script] {msg}{color_reset}\r\n");
                io::stdout().flush().ok();
                if let Some(w) = log_writer.as_mut() {
                    writeln!(w, "SCRIPT [{}]: {}", get_timestamp(), msg).ok();
                    let _ = w.flush();
                }
            }
            ScriptAction::Write(data) => {
                if write_failed {
                    unsent.push(data);
                } else if let Some(p) = port.as_mut() {
                    let (written, result) = write_tracked(p.as_mut(), data.as_bytes());
                    if let Err(e) = result {
                        print!("\r{color_red}[script] write failed: {e}{color_reset}\r\n");
                        if let Some(w) = log_writer.as_mut() {
                            writeln!(w, "ERROR [{}]: Script write error: {}", get_timestamp(), e)
                                .ok();
                            let _ = w.flush();
                        }
                        write_failed = true;
                        // Re-queue only what the device has not received yet.
                        unsent.push(data.get(written..).map(str::to_owned).unwrap_or_else(|| {
                            String::from_utf8_lossy(&data.as_bytes()[written..]).into_owned()
                        }));
                    } else {
                        p.flush().ok();
                        if let Some(w) = log_writer.as_mut() {
                            writeln!(w, "TX [{}]: {}", get_timestamp(), data.trim_end()).ok();
                            let _ = w.flush();
                        }
                    }
                } else {
                    print!(
                        "\r{color_yellow}[script] write ignored (no serial port){color_reset}\r\n"
                    );
                }
            }
            ScriptAction::Plot { name, value } => plots.push((name, value)),
            ScriptAction::Mark(label) => {
                let label = crate::export::clean_label(&label);
                print!("\r{color_magenta}[mark] {label}{color_reset}\r\n");
                io::stdout().flush().ok();
                if let Some(w) = log_writer.as_mut() {
                    writeln!(w, "MARK [{}]: {}", get_timestamp(), label).ok();
                    let _ = w.flush();
                }
            }
        }
    }
    unsent
}

#[cfg(feature = "ble")]
macro_rules! poll_ctrl_rx_while_waiting {
    ($ctrl_rx:expr, $running:expr, $ble_rx:expr, $port_name:expr) => {
        let range = core::range::Range { start: 0, end: 20 };
        for _ in range {
            if let Ok(cmd) = $ctrl_rx.try_recv() {
                match cmd {
                    MonitorCommand::SwitchMode => {
                        terminal::disable_raw_mode().ok();
                        return Ok(crate::AppExitState::SwitchToPlotter {
                            port: None,
                            rtt_reader: None,
                            ble_rx: $ble_rx.take(),
                        });
                    }
                    MonitorCommand::Detach => {
                        terminal::disable_raw_mode().ok();
                        return Ok(crate::AppExitState::Detach {
                            port: None,
                            rtt_reader: None,
                            #[cfg(feature = "ble")]
                            ble_rx: $ble_rx.take(),
                            resume_plotter: false,
                            port_name: $port_name.clone(),
                        });
                    }
                    MonitorCommand::Quit => {
                        println!("\r\n{color_yellow}󰏃 Shutting down ComChan…{color_reset}");
                        $running.store(false, std::sync::atomic::Ordering::SeqCst);
                        return Ok(crate::AppExitState::Quit);
                    }
                    _ => {}
                }
            }
            thread::sleep(Duration::from_millis(50));
        }
    };
}

#[cfg(not(feature = "ble"))]
macro_rules! poll_ctrl_rx_while_waiting {
    ($ctrl_rx:expr, $running:expr ,$port_name:expr) => {
        let range = core::range::Range { start: 0, end: 20 };
        for _ in range {
            if let Ok(cmd) = $ctrl_rx.try_recv() {
                match cmd {
                    MonitorCommand::SwitchMode => {
                        terminal::disable_raw_mode().ok();
                        return Ok(crate::AppExitState::SwitchToPlotter {
                            port: None,
                            rtt_reader: None,
                        });
                    }
                    MonitorCommand::Detach => {
                        terminal::disable_raw_mode().ok();
                        return Ok(crate::AppExitState::Detach {
                            port: None,
                            rtt_reader: None,
                            resume_plotter: false,
                            port_name: $port_name.clone(),
                        });
                    }
                    MonitorCommand::Quit => {
                        println!("\r\n{color_yellow}󰏃 Shutting down ComChan…{color_reset}");
                        $running.store(false, std::sync::atomic::Ordering::SeqCst);
                        return Ok(crate::AppExitState::Quit);
                    }
                    _ => {}
                }
            }
            thread::sleep(Duration::from_millis(50));
        }
    };
}

pub fn run_normal_mode(
    config: MergedConfig,
    port_name: String,
    passed_port: Option<Box<dyn serialport::SerialPort>>,
    passed_rtt: Option<crate::rtt_reader::RttDefmtReader>,
    #[cfg(feature = "ble")] mut active_ble_rx: Option<
        std::sync::mpsc::Receiver<crate::ble::BleEvent>,
    >,
) -> Result<crate::AppExitState, Box<dyn std::error::Error>> {
    let skip_serial =
        config.simulate || config.replay_file.is_some() || config.rtt || port_name == "BLE_STREAM";

    let serial_config = if skip_serial {
        None
    } else {
        Some((
            parse_data_bits(config.data_bits).map_err(|e| format!("Configuration error: {}", e))?,
            parse_stop_bits(config.stop_bits).map_err(|e| format!("Configuration error: {}", e))?,
            parse_parity(&config.parity).map_err(|e| format!("Configuration error: {}", e))?,
            parse_flow_control(&config.flow_control)
                .map_err(|e| format!("Configuration error: {}", e))?,
        ))
    };

    // 1. Setup logging ONCE
    let mut log_writer = if let Some(log_path) = &config.log_file {
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(log_path)
            .map_err(|e| format!("Failed to open log file {}: {}", log_path, e))?;
        Some(BufWriter::new(file))
    } else {
        None
    };

    let mut csv_streamer = if let Some(csv_path) = &config.csv_file {
        crate::export::CsvStreamer::new(csv_path)
            .map_err(|e| format!("Failed to open CSV file {}: {}", csv_path, e))
            .ok()
    } else {
        None
    };

    let mut session_replayer = if let Some(ref path) = config.replay_file {
        Some(
            crate::replay::SessionReplayer::new(path, config.replay_speed)
                .map_err(|e| format!("Failed to open replay file '{}': {}", path, e))?,
        )
    } else {
        None
    };

    // Writes waiting for a connection: from `on_start`, or unsent after a failure.
    let mut pending_script_writes = PendingScriptWrites::default();
    let mut script_host: Option<ScriptHost> = match &config.script {
        Some(path) => {
            if config.rtt || config.ble || config.replay_file.is_some() {
                eprintln!(
                    "{color_yellow}Scripting is not supported in this input mode yet (use --plot, serial or --simulate){color_reset}"
                );
            }
            let (host, actions) =
                ScriptHost::load(path).map_err(|e| format!("Script error: {e}"))?;
            // No port is open yet: keep `on_start` writes for the first connection.
            let mut rest = Vec::new();
            for action in actions {
                match action {
                    ScriptAction::Write(data) => pending_script_writes.0.push(data),
                    other => rest.push(other),
                }
            }
            // Normal mode has no plot view, and a CSV row written here would fix
            // the CSV header to these names only, so `on_start` plots are ignored.
            let mut start_plots = Vec::new();
            apply_script_actions(rest, None, &mut log_writer, &mut start_plots);
            if !start_plots.is_empty() {
                eprintln!(
                    "{color_yellow}[script] plot() in on_start is ignored in the normal monitor (use --plot){color_reset}"
                );
            }
            Some(host)
        }
        None => None,
    };

    println!(
        "{color_green} Listening… (Ctrl+C to exit . Ctrl+L to clear screen . CTRL+G to detach){color_reset}\n"
    );

    // 2. Setup channels and input thread ONCE
    let (input_tx, input_rx) = mpsc::channel::<String>();
    let (ctrl_tx, ctrl_rx) = mpsc::channel::<MonitorCommand>();

    thread::spawn(move || {
        terminal::enable_raw_mode().ok();

        // ── Line editing state ──
        let mut line_buf = String::new();
        let mut cursor_pos: usize = 0;
        let mut history: Vec<String> = Vec::new();
        let mut history_idx: usize = 0;

        loop {
            if event::poll(Duration::from_millis(10)).unwrap_or(false) {
                match event::read() {
                    Ok(Event::Key(KeyEvent {
                        code, modifiers, ..
                    })) => {
                        let mut needs_redraw = false;

                        let old_cursor_pos = cursor_pos;
                        let old_len = line_buf.len();

                        match (code, modifiers) {
                            (KeyCode::Char('l'), KeyModifiers::CONTROL) => {
                                print!("\x1bc\x1b[5 q");
                                io::stdout().flush().ok();
                                ctrl_tx.send(MonitorCommand::Repaint(b'\r')).ok();
                            }
                            (KeyCode::Char('p'), KeyModifiers::CONTROL) => {
                                ctrl_tx.send(MonitorCommand::SwitchMode).ok();
                                break;
                            }
                            (KeyCode::Char('c'), KeyModifiers::CONTROL) => {
                                ctrl_tx.send(MonitorCommand::Quit).ok();
                                break;
                            }
                            (KeyCode::Char('g'), KeyModifiers::CONTROL) => {
                                ctrl_tx.send(MonitorCommand::Detach).ok();
                                break;
                            }
                            (KeyCode::Enter, _) => {
                                let _ = input_tx.send(line_buf.clone());

                                if !line_buf.trim().is_empty() {
                                    history.push(line_buf.clone());
                                }
                                history_idx = history.len();

                                line_buf.clear();
                                cursor_pos = 0;
                                print!("\r\n");
                                io::stdout().flush().ok();
                            }
                            (KeyCode::Backspace, _) => {
                                if cursor_pos > 0 {
                                    let byte_offset = line_buf
                                        .char_indices()
                                        .nth(cursor_pos - 1)
                                        .map(|(i, _)| i)
                                        .unwrap();
                                    line_buf.remove(byte_offset);
                                    cursor_pos -= 1;
                                    needs_redraw = true;
                                }
                            }
                            (KeyCode::Delete, _) => {
                                if cursor_pos < line_buf.len() {
                                    line_buf.remove(cursor_pos);
                                    needs_redraw = true;
                                }
                            }
                            (KeyCode::Left, _) => {
                                if cursor_pos > 0 {
                                    cursor_pos -= 1;
                                    needs_redraw = true;
                                }
                            }
                            (KeyCode::Right, _) => {
                                if cursor_pos < line_buf.len() {
                                    cursor_pos += 1;
                                    needs_redraw = true;
                                }
                            }
                            (KeyCode::Up, _) => {
                                if history_idx > 0 {
                                    history_idx -= 1;
                                    line_buf = history[history_idx].clone();
                                    cursor_pos = line_buf.len();
                                    needs_redraw = true;
                                }
                            }
                            (KeyCode::Down, _) => {
                                if history_idx < history.len() {
                                    history_idx += 1;
                                    if history_idx == history.len() {
                                        line_buf.clear();
                                    } else {
                                        line_buf = history[history_idx].clone();
                                    }
                                    cursor_pos = line_buf.len();
                                    needs_redraw = true;
                                }
                            }
                            (KeyCode::Char(c), _) => {
                                let byte_offset = line_buf
                                    .char_indices()
                                    .nth(cursor_pos)
                                    .map(|(i, _)| i)
                                    .unwrap_or(line_buf.len());
                                line_buf.insert(byte_offset, c);
                                cursor_pos += 1;
                                needs_redraw = true;
                            }
                            _ => {}
                        }

                        // ── Dynamic Line Redrawing (Preserves Remote Prompts) ──
                        if needs_redraw {
                            // 1. Move cursor back to the start of our local typed input
                            if old_cursor_pos > 0 {
                                execute!(io::stdout(), cursor::MoveLeft(old_cursor_pos as u16))
                                    .ok();
                            }

                            // 2. Overwrite ONLY the old typed text with spaces
                            if old_len > 0 {
                                print!("{:width$}", "", width = old_len);
                                // Move back to the start of the local input again
                                execute!(io::stdout(), cursor::MoveLeft(old_len as u16)).ok();
                            }

                            // 3. Print the newly updated buffer
                            print!("{}", line_buf);

                            // 4. Move the cursor back to the correct visual insertion point
                            let offset = line_buf.len() - cursor_pos;
                            if offset > 0 {
                                execute!(io::stdout(), cursor::MoveLeft(offset as u16)).ok();
                            }

                            io::stdout().flush().ok();
                        }
                    }
                    Err(_) => break,
                    _ => {}
                }
            }
        }

        terminal::disable_raw_mode().ok();
    });

    let running = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));

    let mut buffer = [0u8; 1024];
    let mut last_sent: Option<String> = None;
    let mut line_acc = String::new();
    let mut rx_buf = String::new();
    let mut lines_discarded = 0;
    const DISCARD_COUNT: usize = 5;

    let mut active_port = passed_port;
    let mut active_rtt = passed_rtt;

    // Connection & Reconnection
    while running.load(std::sync::atomic::Ordering::SeqCst) {
        // Initialize RTT reader
        let mut rtt_reader = if let Some(r) = active_rtt.take() {
            Some(r)
        } else if config.rtt {
            let elf = config.elf.as_deref().unwrap_or("");

            match RttDefmtReader::new(elf, config.chip.clone()) {
                Ok(reader) => Some(reader),
                Err(e) => {
                    let err_msg = e.to_string();

                    if err_msg.contains("No such file")
                        || err_msg.contains("No defmt table")
                        || err_msg.contains("ChipNotFound")
                        || err_msg.contains("requires an ELF file")
                    {
                        return Err(e);
                    }
                    // Otherwise, treat as a transient hardware/connection error and wait
                    print!("\r{color_yellow}⏳ Waiting for RTT target...{color_reset}\x1b[K");
                    io::stdout().flush().ok();

                    #[cfg(feature = "ble")]
                    poll_ctrl_rx_while_waiting!(ctrl_rx, running, active_ble_rx, port_name);
                    #[cfg(not(feature = "ble"))]
                    poll_ctrl_rx_while_waiting!(ctrl_rx, running, port_name);

                    continue;
                }
            }
        } else {
            None
        };

        // Serial Port
        let mut port = if let Some(p) = active_port.take() {
            Some(p)
        } else if skip_serial {
            None
        } else {
            // Match handles the error instead of returning it
            let (data_bits, stop_bits, parity, flow_control) = serial_config.unwrap();
            match serialport::new(&port_name, config.baud)
                .timeout(Duration::from_millis(config.timeout_ms))
                .data_bits(data_bits)
                .stop_bits(stop_bits)
                .parity(parity)
                .flow_control(flow_control)
                .open()
            {
                Ok(mut p) => {
                    let _ = p.write_data_terminal_ready(false);
                    thread::sleep(Duration::from_millis(config.reset_delay_ms));
                    let _ = p.write_all(b"\r");
                    let _ = p.flush();

                    if config.zephyr {
                        let mut suppress = false;
                        if let Some(ref sent) = last_sent {
                            let clean_acc = strip_ansi(&line_acc).trim().to_string();
                            if clean_acc == *sent {
                                suppress = true;
                                last_sent = None;
                                line_acc.clear();
                            }
                        }
                        if suppress {
                            continue;
                        }
                    }

                    print!(
                        "\r\n{color_green}🔌 Connected to {} at {} baud{color_reset}\r\n",
                        port_name, config.baud
                    );
                    if config.verbose {
                        print!(
                            "{color_blue}⚙️  Config: {} data bits, {} stop bits, {} parity, {} flow control{color_reset}\r\n",
                            config.data_bits, config.stop_bits, config.parity, config.flow_control
                        );
                        if let Some(log_path) = &config.log_file {
                            print!("{color_blue} Logging to: {}{color_reset}\r\n", log_path);
                        }
                    }

                    io::stdout().flush().ok();
                    Some(p)
                }
                Err(_) => {
                    // Retry connection every 1 second
                    print!(
                        "\r{color_yellow}⏳ Waiting for device on {}...{color_reset}\x1b[K",
                        port_name
                    );
                    io::stdout().flush().ok();

                    #[cfg(feature = "ble")]
                    poll_ctrl_rx_while_waiting!(ctrl_rx, running, active_ble_rx, port_name);
                    #[cfg(not(feature = "ble"))]
                    poll_ctrl_rx_while_waiting!(ctrl_rx, running, port_name);

                    continue;
                }
            }
        };

        let mut is_connected = true;
        let mut hex_buf: Vec<u8> = Vec::new();

        // Deliver writes queued by `on_start` once there is a port (or tell the
        // user they can't be delivered, e.g. in --simulate).
        if !pending_script_writes.0.is_empty() && (port.is_some() || skip_serial) {
            let writes = std::mem::take(&mut pending_script_writes.0)
                .into_iter()
                .map(ScriptAction::Write)
                .collect();
            let mut ignored = Vec::new();
            let unsent = apply_script_actions(writes, port.as_mut(), &mut log_writer, &mut ignored);
            if !unsent.is_empty() {
                pending_script_writes.0 = unsent;
                is_connected = false;
            }
        }

        // Read / Write Data
        'monitor: while running.load(std::sync::atomic::Ordering::SeqCst) && is_connected {
            if config.simulate {
                let t = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_secs_f64();
                let sim_text = format!(
                    "Temperature: {:2}, Humidity: {:.2}, Pressure: {:.2}\r\n",
                    (t * 1.0).sin() * 50.0,
                    (t * 0.8).cos() * 50.0,
                    (t * 0.5).sin() * 50.0
                );

                if config.hex_mode || config.hex_pretty {
                    let hex_out = format!("{:?}", sim_text.as_bytes().hex_dump());
                    let raw_mode_safe_hex = hex_out.replace('\n', "\r\n");
                    print!("\r\n{}\r\n", raw_mode_safe_hex);
                    io::stdout().flush().ok();
                } else {
                    io::stdout().write_all(sim_text.as_bytes()).ok();
                    io::stdout().flush().ok();
                }
                crate::serial::log_rx(&mut log_writer, &sim_text);

                let mut plots: Vec<(String, f64)> = Vec::new();
                if let Some(host) = script_host.as_mut() {
                    let clean = strip_ansi(sim_text.trim());
                    let actions = host.on_serial(&clean);
                    // No serial port in simulate mode, so nothing can fail here.
                    apply_script_actions(actions, None, &mut log_writer, &mut plots);
                }

                if let Some(ref mut streamer) = csv_streamer {
                    let clean = strip_ansi(sim_text.trim());
                    let mut readings = crate::parser::parse_sensor_data(&clean);
                    readings.extend(plots);
                    let _ = streamer.write_row(&readings);
                }

                thread::sleep(Duration::from_millis(500));
            }

            if let Some(ref mut replayer) = session_replayer {
                for _ in 0..crate::replay::MAX_BATCH {
                    match replayer.next_payload() {
                        crate::replay::ReplayEvent::Payload(payload) => {
                            let text = format!("{}\r\n", payload);

                            io::stdout().write_all(text.as_bytes()).ok();
                            io::stdout().flush().ok();
                            crate::serial::buffer_rx(&mut log_writer, &payload);
                        }
                        crate::replay::ReplayEvent::Waiting => break,
                        crate::replay::ReplayEvent::Eof => {
                            crate::serial::flush_log(&mut log_writer);
                            println!("\n{color_yellow}Replay Finished.{color_reset}");
                            running.store(false, std::sync::atomic::Ordering::SeqCst);
                            break 'monitor;
                        }
                    }
                }
                crate::serial::flush_log(&mut log_writer);
            }

            if let Some(reader) = rtt_reader.as_mut() {
                match reader.poll_logs() {
                    Ok(logs) => {
                        if logs.is_empty() {
                            thread::sleep(Duration::from_millis(10));
                        } else {
                            for line in logs {
                                let trimmed = line.trim_end();

                                if trimmed.is_empty() {
                                    continue;
                                }

                                if config.verbose {
                                    print!("\r[{}] {}\r\n", get_timestamp(), trimmed);
                                } else {
                                    print!("\r{}\r\n", trimmed);
                                }
                                io::stdout().flush().ok();

                                if let Some(ref mut writer) = log_writer {
                                    writeln!(writer, "RX [{}]: {}", get_timestamp(), trimmed).ok();
                                    let _ = writer.flush();
                                }

                                if let Some(ref mut streamer) = csv_streamer {
                                    let readings = crate::parser::parse_sensor_data(trimmed);
                                    let _ = streamer.write_row(&readings);
                                }
                            }
                        }
                    }

                    Err(e) => {
                        eprintln!(
                            "\r\n{color_yellow}⚠️ RTT connection lost ({color_red}{}{color_yellow}). Attempting to reconnect...{color_reset}",
                            e
                        );

                        if let Some(ref mut writer) = log_writer {
                            writeln!(
                                writer,
                                "ERROR [{}]: RTT connection lost: {}",
                                get_timestamp(),
                                e
                            )
                            .ok();
                            let _ = writer.flush();
                        }
                        is_connected = false;
                    }
                }
            }

            #[cfg(feature = "ble")]
            {
                if let Some(rx) = active_ble_rx.as_ref() {
                    while let Ok(event) = rx.try_recv() {
                        match event {
                            crate::ble::BleEvent::Disconnected => {
                                eprintln!(
                                    "\r\n{color_red}❌ BLE Connection Lost.{color_reset}\r\n"
                                );
                                is_connected = false;
                                break;
                            }
                            crate::ble::BleEvent::Payload(text) => {
                                rx_buf.push_str(&text);

                                while let Some(pos) = rx_buf.find('\n') {
                                    let full_line = rx_buf.drain(..=pos).collect::<String>();
                                    let clean = strip_ansi(&full_line);
                                    let trimmed = clean.trim_end();

                                    if trimmed.is_empty() {
                                        continue;
                                    }

                                    if lines_discarded < DISCARD_COUNT {
                                        lines_discarded += 1;
                                        continue;
                                    }

                                    if config.verbose {
                                        print!("\r[{}] {}\r\n", get_timestamp(), trimmed);
                                    } else {
                                        print!("\r{}\r\n", trimmed);
                                    }
                                    io::stdout().flush().ok();

                                    if let Some(ref mut writer) = log_writer {
                                        writeln!(writer, "RX [{}]: {}", get_timestamp(), trimmed)
                                            .ok();
                                        let _ = writer.flush();
                                    }

                                    if let Some(ref mut streamer) = csv_streamer {
                                        let readings = crate::parser::parse_sensor_data(trimmed);
                                        let _ = streamer.write_row(&readings);
                                    }
                                }
                            }
                        }
                    }
                }
            }

            if let Some(p) = port.as_mut() {
                match p.read(&mut buffer) {
                    Ok(n) if n > 0 => {
                        let raw = &buffer[..n];

                        if config.hex_mode || config.hex_pretty {
                            let (should_print, data_to_print) = if config.hex_pretty {
                                hex_buf.extend_from_slice(raw);

                                if hex_buf.contains(&b'\n') || hex_buf.len() >= 64 {
                                    let data = hex_buf.clone();
                                    hex_buf.clear();
                                    (true, data)
                                } else {
                                    (false, Vec::new())
                                }
                            } else {
                                (true, raw.to_vec())
                            };

                            if should_print {
                                let hex_out = format!("{:?}", data_to_print.hex_dump());
                                let raw_mode_safe_hex = hex_out.replace('\n', "\r\n");

                                print!("\r\n{}\r\n", raw_mode_safe_hex);
                                io::stdout().flush().ok();

                                if let Some(ref mut writer) = log_writer {
                                    writeln!(writer, "RX HEX [{}]:\n{}", get_timestamp(), hex_out)
                                        .ok();
                                    let _ = writer.flush();
                                }
                            }
                            continue;
                        }

                        let text = String::from_utf8_lossy(raw);

                        line_acc.push_str(&text);

                        // ── Verbose timestamp prefix ─────────────────────────────────
                        if config.verbose {
                            let mut remaining = text.as_ref();
                            while let Some(pos) = remaining.find('\n') {
                                let chunk = &remaining[..=pos];
                                let clean = strip_ansi(chunk);
                                if !clean.trim().is_empty() {
                                    print!("[{}] {}", get_timestamp(), chunk);
                                } else {
                                    print!("{}", chunk);
                                }
                                remaining = &remaining[pos + 1..];
                            }
                            if !remaining.is_empty() {
                                print!("{}", remaining);
                            }
                        } else {
                            io::stdout().write_all(raw).ok();
                        }
                        io::stdout().flush().ok();

                        // ── Logging & CSV streaming ───────────────────────────────────────────────────
                        rx_buf.push_str(&text);

                        while let Some(pos) = rx_buf.find('\n') {
                            let full_line = rx_buf.drain(..=pos).collect::<String>();
                            let clean = strip_ansi(&full_line);
                            let trimmed = clean.trim_end();

                            if trimmed.is_empty() {
                                continue;
                            }

                            if lines_discarded < DISCARD_COUNT {
                                lines_discarded += 1;
                                continue;
                            }

                            if let Some(ref mut writer) = log_writer {
                                writeln!(writer, "RX [{}]: {}", get_timestamp(), trimmed).ok();
                                let _ = writer.flush();
                            }

                            let mut script_plots: Vec<(String, f64)> = Vec::new();
                            if let Some(host) = script_host.as_mut() {
                                let actions = host.on_serial(trimmed);
                                let unsent = apply_script_actions(
                                    actions,
                                    Some(&mut *p),
                                    &mut log_writer,
                                    &mut script_plots,
                                );
                                if !unsent.is_empty() {
                                    pending_script_writes.0.extend(unsent);
                                    is_connected = false;
                                }
                            }

                            if let Some(ref mut streamer) = csv_streamer {
                                let mut readings = crate::parser::parse_sensor_data(trimmed);
                                readings.extend(script_plots);
                                let _ = streamer.write_row(&readings);
                            }

                            // The port just failed: stop feeding the script from the
                            // buffered lines; the rest are handled after reconnecting.
                            if !is_connected {
                                break;
                            }
                        }

                        if line_acc.contains('\n') {
                            line_acc.clear();
                        }
                    }
                    Ok(_) => {}
                    Err(ref e) if e.kind() == io::ErrorKind::TimedOut => {}
                    Err(e) => {
                        // Read Error -> Trigger Reconnection
                        eprintln!(
                            "\r\n{color_yellow}⚠️ Device connection lost ({color_red}{}{color_yellow}). Attempting to reconnect...{color_reset}",
                            e
                        );

                        if let Some(ref mut writer) = log_writer {
                            writeln!(
                                writer,
                                "ERROR [{}]: Connection lost: {}",
                                get_timestamp(),
                                e
                            )
                            .ok();
                            let _ = writer.flush();
                        }

                        is_connected = false;
                    }
                }
            }

            // A script write (or read) just failed: reconnect before touching the
            // port again. Pending user input stays queued until then.
            if !is_connected {
                continue;
            }

            // Write user input
            if let Ok(input) = input_rx.try_recv() {
                let clean = input.trim_end();
                if !clean.is_empty() {
                    let message = format!("{}\r", clean);

                    if let Some(p) = port.as_mut() {
                        if let Err(e) = p.write_all(message.as_bytes()) {
                            // Write Error -> Trigger Reconnection
                            eprintln!("\r\n{color_red}❌ Write error: {e}{color_reset}");
                            if let Some(ref mut writer) = log_writer {
                                writeln!(writer, "ERROR [{}]: Write error: {}", get_timestamp(), e)
                                    .ok();
                                let _ = writer.flush();
                            }
                            is_connected = false;
                            continue;
                        }
                        p.flush().ok();
                    } else if config.rtt {
                        eprintln!(
                            "\r\n{color_yellow}Sending Input over RTT is not supported{color_reset}"
                        );
                        continue;
                    }

                    last_sent = Some(clean.to_string());
                    line_acc.clear();

                    if config.verbose {
                        print!("\r\n[{}] Sent: {}\r\n", get_timestamp(), clean);
                        io::stdout().flush().ok();
                    }
                    if let Some(ref mut writer) = log_writer {
                        writeln!(writer, "TX [{}]: {}", get_timestamp(), clean).ok();
                        let _ = writer.flush();
                    }

                    thread::sleep(Duration::from_millis(100));
                }
            }

            // ── Control bytes (e.g. Ctrl+L repaint) ─────────────────────────────
            if let Ok(cmd) = ctrl_rx.try_recv() {
                match cmd {
                    MonitorCommand::Repaint(byte) => {
                        if let Some(p) = port.as_mut() {
                            let _ = p.write_all(&[byte]);
                            let _ = p.flush();
                        }
                    }
                    MonitorCommand::SwitchMode => {
                        terminal::disable_raw_mode().ok();
                        return Ok(crate::AppExitState::SwitchToPlotter {
                            port,
                            rtt_reader,
                            #[cfg(feature = "ble")]
                            ble_rx: active_ble_rx,
                        });
                    }
                    MonitorCommand::Detach => {
                        terminal::disable_raw_mode().ok();
                        return Ok(crate::AppExitState::Detach {
                            port: None,
                            rtt_reader: None,
                            #[cfg(feature = "ble")]
                            ble_rx: active_ble_rx,

                            resume_plotter: false,
                            port_name: port_name.clone(),
                        });
                    }
                    MonitorCommand::Quit => {
                        println!("\r\n{color_yellow}󰏃 Shutting down ComChan…{color_reset}");
                        running.store(false, std::sync::atomic::Ordering::SeqCst);
                    }
                }
            }

            thread::sleep(Duration::from_millis(10));
        }
    }

    println!("\r\n{color_green} ComChan disconnected cleanly{color_reset}");
    terminal::disable_raw_mode().ok();
    Ok(crate::AppExitState::Quit)
}
