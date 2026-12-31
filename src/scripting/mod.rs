//! Engine-agnostic scripting layer for ComChan.
//!
//! The rest of the app only talks to [`ScriptHost`]. Concrete engines
//! (Rhai now, Lua later) implement [`ScriptEngine`] and never touch the
//! monitor/plotter directly — they just return [`ScriptAction`]s.

use std::path::Path;

#[cfg(feature = "lua")]
mod lua_engine;

#[cfg(feature = "rhai")]
mod rhai_engine;

/// Something a script asked ComChan to do.
#[cfg_attr(not(any(feature = "rhai", feature = "lua")), allow(dead_code))]
#[derive(Debug, Clone, PartialEq)]
pub enum ScriptAction {
    /// Print a message to the user.
    Log(String),
    /// Send raw text over the serial port.
    Write(String),
    /// Push a value to a named plot series.
    Plot { name: String, value: f64 },
    /// Label the current point in the log and the plot.
    Mark(String),
}

/// Result of one script callback: everything the script queued before it
/// finished (or failed), plus the error if it failed. Actions queued before
/// an error are still delivered, so a `write` is never silently dropped.
#[derive(Debug, Default)]
pub struct ScriptOutput {
    pub actions: Vec<ScriptAction>,
    pub error: Option<String>,
}

/// Implemented by every scripting backend.
pub trait ScriptEngine {
    /// Called once, right after the script is loaded.
    fn on_start(&mut self) -> ScriptOutput;
    /// Called for every complete, ANSI-stripped line received.
    fn on_serial(&mut self, line: &str) -> ScriptOutput;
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
        "lua" => {
            #[cfg(feature = "lua")]
            {
                let engine = lua_engine::LuaScriptEngine::from_file(path)?;
                Ok(Box::new(engine))
            }
            #[cfg(not(feature = "lua"))]
            {
                Err(
                    "this build of ComChan has no lua support; rebuild with `--features lua`"
                        .to_string(),
                )
            }
        }
        _ => Err(format!(
            "unsupported script type '{}' (expected .rhai or .lua)",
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
        let out = host.engine.on_start();
        match out.error {
            Some(e) => Err(format!("on_start failed: {e}")),
            None => Ok((host, out.actions)),
        }
    }

    /// Feed one received line to the script.
    /// A runtime error is appended as a `Log` action after whatever the script
    /// queued before failing. Identical consecutive errors are suppressed so a
    /// broken script can't flood the screen.
    pub fn on_serial(&mut self, line: &str) -> Vec<ScriptAction> {
        let ScriptOutput { mut actions, error } = self.engine.on_serial(line);
        match error {
            None => self.last_error = None,
            Some(e) => {
                if self.last_error.as_deref() != Some(e.as_str()) {
                    actions.push(ScriptAction::Log(format!("script error: {e}")));
                    self.last_error = Some(e);
                }
            }
        }
        actions
    }
}
