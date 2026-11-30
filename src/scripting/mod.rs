//! Engine-agnostic scripting layer for ComChan.
//!
//! The rest of the app only talks to [`ScriptHost`]. Concrete engines
//! (Rhai now, Lua later) implement [`ScriptEngine`] and never touch the
//! monitor/plotter directly — they just return [`ScriptAction`]s.

use std::path::Path;

#[cfg(feature = "rhai")]
mod rhai_engine;

/// Something a script asked ComChan to do.
#[cfg_attr(not(feature = "rhai"), allow(dead_code))]
#[derive(Debug, Clone, PartialEq)]
pub enum ScriptAction {
    /// Print a message to the user.
    Log(String),
    /// Send raw text over the serial port.
    Write(String),
    /// Push a value to a named plot series.
    Plot { name: String, value: f64 },
}

/// Implemented by every scripting backend.
pub trait ScriptEngine {
    /// Called once, right after the script is loaded.
    fn on_start(&mut self) -> Result<Vec<ScriptAction>, String>;
    /// Called for every complete, ANSI-stripped line received.
    fn on_serial(&mut self, line: &str) -> Result<Vec<ScriptAction>, String>;
}

fn load_engine(path: &str) -> Result<Box<dyn ScriptEngine>, String> {
    let ext = Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_default();

    match ext.as_str() {
        "rhai" => {
            #[cfg(feature = "rhai")]
            {
                let engine = rhai_engine::RhaiScriptEngine::from_file(path)?;
                Ok(Box::new(engine))
            }
            #[cfg(not(feature = "rhai"))]
            {
                Err(
                    "this build of ComChan has no Rhai support; rebuild with `--features rhai`"
                        .to_string(),
                )
            }
        }
        "lua" => Err("Lua scripting is not supported yet".to_string()),
        _ => Err(format!(
            "unsupported script type '{}' (expected .rhai)",
            path
        )),
    }
}

/// What the monitor/plotter hold on to.
pub struct ScriptHost {
    engine: Box<dyn ScriptEngine>,
    last_error: Option<String>,
}

impl ScriptHost {
    /// Load a script and run its `on_start` hook.
    /// Returns the host plus any actions `on_start` produced.
    pub fn load(path: &str) -> Result<(Self, Vec<ScriptAction>), String> {
        let engine = load_engine(path)?;
        let mut host = ScriptHost {
            engine,
            last_error: None,
        };
        let actions = host.engine.on_start()?;
        Ok((host, actions))
    }

    /// Feed one received line to the script.
    /// Runtime errors become a `Log` action; identical repeats are suppressed
    /// so a broken script can't flood the screen.
    pub fn on_serial(&mut self, line: &str) -> Vec<ScriptAction> {
        match self.engine.on_serial(line) {
            Ok(actions) => {
                self.last_error = None;
                actions
            }
            Err(e) => {
                if self.last_error.as_deref() == Some(e.as_str()) {
                    Vec::new()
                } else {
                    self.last_error = Some(e.clone());
                    vec![ScriptAction::Log(format!("script error: {e}"))]
                }
            }
        }
    }
}
