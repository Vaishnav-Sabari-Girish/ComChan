use chrono::NaiveTime;
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::time::{Duration, Instant};

pub const MIN_SPEED: f64 = 0.1;
pub const MAX_SPEED: f64 = 100.0;

/// Speeds the `+` and `-` keys step through
const SPEED_STEPS: [f64; 10] = [
    MIN_SPEED, 0.25, 0.5, 1.0, 2.0, 5.0, 10.0, 20.0, 50.0, MAX_SPEED,
];

/// Upper bound on lines handled per UI loop iteration, so input stays responsive
pub const MAX_BATCH: usize = 256;

/// How far the schedule may lag behind the clock before it is reset
const MAX_LAG: Duration = Duration::from_millis(100);

pub fn validate_speed(speed: f64) -> Result<f64, String> {
    if (MIN_SPEED..=MAX_SPEED).contains(&speed) {
        Ok(speed)
    } else {
        Err(format!(
            "replay speed must be between {MIN_SPEED} and {MAX_SPEED}, got {speed}"
        ))
    }
}

pub enum ReplayEvent {
    Payload(String),
    Waiting,
    Eof,
}

pub struct SessionReplayer {
    reader: BufReader<File>,
    last_time: Option<NaiveTime>,
    is_csv: bool,
    queued_event: Option<(String, Instant)>,
    speed: f64,
    /// When the latest line was scheduled. Delays are added to this rather than
    /// to "now", so time spent in the UI loop does not slow playback down
    schedule: Instant,
    finished: bool,
}

impl SessionReplayer {
    pub fn new(filepath: &str, speed: f64) -> std::io::Result<Self> {
        let file = File::open(filepath)?;
        let is_csv: bool = filepath.to_lowercase().ends_with(".csv");
        let mut reader = BufReader::new(file);

        if is_csv {
            let mut header = String::new();
            let _ = reader.read_line(&mut header);
        }

        Ok(Self {
            reader,
            last_time: None,
            is_csv,
            queued_event: None,
            speed,
            schedule: Instant::now(),
            finished: false,
        })
    }

    pub fn speed(&self) -> f64 {
        self.speed
    }

    pub fn is_finished(&self) -> bool {
        self.finished
    }

    pub fn faster(&mut self) {
        if let Some(&next) = SPEED_STEPS.iter().find(|&&s| s > self.speed) {
            self.set_speed(next);
        }
    }

    pub fn slower(&mut self) {
        if let Some(&next) = SPEED_STEPS.iter().rev().find(|&&s| s < self.speed) {
            self.set_speed(next);
        }
    }

    fn set_speed(&mut self, speed: f64) {
        // Rescale the pending delay so the change takes effect immediately
        if let Some((_, emit_at)) = &mut self.queued_event {
            let now = Instant::now();
            let remaining = emit_at.saturating_duration_since(now);
            *emit_at = now + remaining.mul_f64(self.speed / speed);
            self.schedule = *emit_at;
        }
        self.speed = speed;
    }

    pub fn next_payload(&mut self) -> ReplayEvent {
        // Check if line is waiting to be printed
        if let Some((payload, emit_at)) = &self.queued_event {
            if Instant::now() >= *emit_at {
                let p = payload.clone();
                self.queued_event = None;
                return ReplayEvent::Payload(p);
            } else {
                return ReplayEvent::Waiting;
            }
        }

        let mut line = String::new();

        while self.reader.read_line(&mut line).unwrap_or(0) > 0 {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                line.clear();
                continue;
            }

            let (time_str, payload) = if self.is_csv {
                let parts: Vec<&str> = trimmed.splitn(2, ',').collect();
                if parts.len() < 2 {
                    line.clear();
                    continue;
                }
                (parts[0].trim(), parts[1].trim())
            } else {
                if !trimmed.starts_with("RX [") {
                    line.clear();
                    continue;
                }

                let end_bracket = match trimmed.find("]: ") {
                    Some(idx) => idx,
                    None => {
                        line.clear();
                        continue;
                    }
                };
                (&trimmed[4..end_bracket], &trimmed[end_bracket + 3..])
            };

            let mut delay_ms = 0;
            if let Ok(current_time) = NaiveTime::parse_from_str(time_str, "%H:%M:%S%.3f") {
                if let Some(last) = self.last_time {
                    let mut ms = current_time.signed_duration_since(last).num_milliseconds();
                    if ms < 0 {
                        ms += 24 * 60 * 60 * 1000;
                    }
                    if ms > 0 {
                        delay_ms = ms.min(5000) as u64;
                    }
                }
                self.last_time = Some(current_time);
            }

            if delay_ms > 0 {
                let now = Instant::now();
                let base = self.schedule.max(now.checked_sub(MAX_LAG).unwrap_or(now));
                let emit_time = base + Duration::from_millis(delay_ms).div_f64(self.speed);
                self.schedule = emit_time;

                if emit_time <= now {
                    return ReplayEvent::Payload(payload.to_string());
                }
                self.queued_event = Some((payload.to_string(), emit_time));
                return ReplayEvent::Waiting;
            } else {
                return ReplayEvent::Payload(payload.to_string());
            }
        }

        self.finished = true;
        ReplayEvent::Eof
    }
}
