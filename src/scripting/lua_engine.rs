use super::{ScriptAction, ScriptEngine, ScriptOutput};
use mlua::{HookTriggers, Lua, LuaOptions, MultiValue, StdLib, Value, VmState};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

type Queue = Arc<Mutex<Vec<ScriptAction>>>;

/// Most actions one callback may queue. Anything beyond this is dropped, so a
/// runaway loop can't exhaust memory before the host drains the queue.
const MAX_ACTIONS_PER_CALL: usize = 1_000;

/// The VM hook fires every `HOOK_STEP` instructions; a callback may run for at
/// most `MAX_HOOK_TICKS` of them (~1,000,000 instructions) before it is aborted.
const HOOK_STEP: u32 = 1_000;
const MAX_HOOK_TICKS: u32 = 1_000;

/// Hard cap on memory the script's Lua state may allocate.
const MAX_MEMORY_BYTES: usize = 16 * 1024 * 1024;

pub struct LuaScriptEngine {
    lua: Lua,
    queue: Queue,
    ticks: Arc<AtomicU32>,
    has_on_start: bool,
}

fn push(queue: &Queue, action: ScriptAction) {
    if let Ok(mut q) = queue.lock() {
        if q.len() < MAX_ACTIONS_PER_CALL {
            q.push(action);
        } else if q.len() == MAX_ACTIONS_PER_CALL {
            // One notice, then silently drop the rest of this call's actions.
            q.push(ScriptAction::Log(format!(
                "script queued more than {MAX_ACTIONS_PER_CALL} actions in one call; the rest were dropped"
            )));
        }
    }
}

impl LuaScriptEngine {
    pub fn from_file(path: &str) -> Result<Self, String> {
        let src =
            std::fs::read_to_string(path).map_err(|e| format!("failed to load '{path}': {e}"))?;
        Self::from_source(path, &src)
    }

    fn from_source(path: &str, src: &str) -> Result<Self, String> {
        let queue: Queue = Arc::new(Mutex::new(Vec::new()));
        let ticks = Arc::new(AtomicU32::new(0));

        // No io / os / package / debug: a script can parse and react, not touch
        // the machine.
        let lua = Lua::new_with(
            StdLib::TABLE | StdLib::STRING | StdLib::MATH | StdLib::UTF8,
            LuaOptions::default(),
        )
        .map_err(|e| format!("failed to start Lua: {e}"))?;

        lua.set_memory_limit(MAX_MEMORY_BYTES)
            .map_err(|e| format!("failed to set Lua memory limit: {e}"))?;

        // A runaway script must not freeze the monitor.
        {
            let t = ticks.clone();
            lua.set_hook(
                HookTriggers::new().every_nth_instruction(HOOK_STEP),
                move |_lua, _debug| {
                    if t.fetch_add(1, Ordering::Relaxed) >= MAX_HOOK_TICKS {
                        Err(mlua::Error::runtime(
                            "script exceeded the instruction limit (possible infinite loop)",
                        ))
                    } else {
                        Ok(VmState::Continue)
                    }
                },
            )
            .map_err(|e| format!("failed to install Lua instruction limit: {e}"))?;
        }

        Self::install_api(&lua, &queue).map_err(|e| format!("failed to set up Lua API: {e}"))?;

        // Run top-level statements once (this is where `function on_serial` and
        // any state variables get defined).
        ticks.store(0, Ordering::Relaxed);
        lua.load(src)
            .set_name(format!("@{path}"))
            .exec()
            .map_err(|e| format!("error in '{path}': {e}"))?;

        // Validate the hooks now instead of failing on every line.
        let globals = lua.globals();
        if !matches!(globals.get::<Value>("on_serial"), Ok(Value::Function(_))) {
            return Err(format!(
                "'{path}' must define `function on_serial(line) ... end`"
            ));
        }
        let has_on_start = match globals.get::<Value>("on_start") {
            Ok(Value::Nil) => false,
            Ok(Value::Function(_)) => true,
            _ => {
                return Err(format!(
                    "'{path}': `on_start` must be a function: `function on_start() ... end`"
                ));
            }
        };
        drop(globals);

        Ok(Self {
            lua,
            queue,
            ticks,
            has_on_start,
        })
    }

    fn install_api(lua: &Lua, queue: &Queue) -> mlua::Result<()> {
        let globals = lua.globals();

        // Base-library escape hatches: no reading other files, no loading code
        // from strings.
        for name in ["dofile", "loadfile", "load", "require"] {
            globals.set(name, Value::Nil)?;
        }

        // `comchan.log`, `comchan.write`, `comchan.plot`
        let api = lua.create_table()?;

        let q = queue.clone();
        api.set(
            "log",
            lua.create_function(move |_, msg: String| {
                push(&q, ScriptAction::Log(msg));
                Ok(())
            })?,
        )?;

        let q = queue.clone();
        api.set(
            "write",
            lua.create_function(move |_, data: String| {
                push(&q, ScriptAction::Write(data));
                Ok(())
            })?,
        )?;

        let q = queue.clone();
        api.set(
            "plot",
            lua.create_function(move |_, (name, value): (String, f64)| {
                push(&q, ScriptAction::Plot { name, value });
                Ok(())
            })?,
        )?;

        globals.set("comchan", api)?;

        // Lua's `print()` goes to the same place as `comchan.log`.
        let q = queue.clone();
        globals.set(
            "print",
            lua.create_function(move |_, args: MultiValue| {
                let line = args
                    .iter()
                    .map(|v| match v {
                        Value::String(s) => s.to_string_lossy().to_string(),
                        other => other.to_string().unwrap_or_default(),
                    })
                    .collect::<Vec<_>>()
                    .join("\t");
                push(&q, ScriptAction::Log(line));
                Ok(())
            })?,
        )?;

        Ok(())
    }

    fn drain(&self) -> Vec<ScriptAction> {
        self.queue
            .lock()
            .map(|mut q| std::mem::take(&mut *q))
            .unwrap_or_default()
    }

    /// Call a global hook. The hook's return value is ignored.
    /// Actions queued before an error are still returned.
    fn call(&mut self, name: &str, arg: Option<&str>) -> ScriptOutput {
        // Keep anything queued outside a callback (e.g. by top-level `print()`).
        let mut actions = self.drain();
        self.ticks.store(0, Ordering::Relaxed);

        let res: mlua::Result<()> = (|| {
            let f: mlua::Function = self.lua.globals().get(name)?;
            match arg {
                Some(line) => f.call::<()>(line),
                None => f.call::<()>(()),
            }
        })();

        actions.extend(self.drain());
        ScriptOutput {
            actions,
            error: res.err().map(|e| e.to_string()),
        }
    }
}

impl ScriptEngine for LuaScriptEngine {
    fn on_start(&mut self) -> ScriptOutput {
        // `drain` inside `call` also picks up load-time `print()` output.
        if self.has_on_start {
            self.call("on_start", None)
        } else {
            ScriptOutput {
                actions: self.drain(),
                error: None,
            }
        }
    }

    fn on_serial(&mut self, line: &str) -> ScriptOutput {
        self.call("on_serial", Some(line))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn engine(src: &str) -> Result<LuaScriptEngine, String> {
        LuaScriptEngine::from_source("test.lua", src)
    }

    #[test]
    fn parses_plots_and_writes() {
        let mut e = engine(
            r#"
            fan_on = false
            function on_serial(line)
                local temp = tonumber(line:match("Temperature:%s*([%d%.]+)"))
                if not temp then return end
                comchan.plot("temp_c", temp)
                if temp > 40 and not fan_on then
                    fan_on = true
                    comchan.log("too hot: " .. temp)
                    comchan.write("FAN:ON\n")
                end
            end
            "#,
        )
        .unwrap();
        assert!(e.on_serial("garbage").actions.is_empty());
        let out = e.on_serial("Temperature: 42.5, Humidity: 1");
        assert!(out.error.is_none());
        assert_eq!(
            out.actions,
            vec![
                ScriptAction::Plot {
                    name: "temp_c".into(),
                    value: 42.5
                },
                ScriptAction::Log("too hot: 42.5".into()),
                ScriptAction::Write("FAN:ON\n".into()),
            ]
        );
        // state persists: no second FAN:ON
        let out = e.on_serial("Temperature: 43");
        assert_eq!(out.actions.len(), 1);
    }

    #[test]
    fn on_start_and_print() {
        let mut e = engine("print('hi', 1)\nfunction on_start() comchan.log('start') end\nfunction on_serial(l) end").unwrap();
        let out = e.on_start();
        assert_eq!(
            out.actions,
            vec![
                ScriptAction::Log("hi\t1".into()),
                ScriptAction::Log("start".into())
            ]
        );
    }

    #[test]
    fn missing_on_serial_is_rejected() {
        assert!(engine("x = 1").is_err());
        assert!(engine("function on_serial(l) end\non_start = 5").is_err());
    }

    #[test]
    fn infinite_loop_is_aborted_and_recovers() {
        let mut e = engine(
            "function on_serial(l) if l == 'spin' then while true do end end comchan.log('ok') end",
        )
        .unwrap();
        let out = e.on_serial("spin");
        assert!(out.error.unwrap().contains("instruction limit"));
        let out = e.on_serial("fine");
        assert!(out.error.is_none());
        assert_eq!(out.actions, vec![ScriptAction::Log("ok".into())]);
    }

    #[test]
    fn actions_before_error_are_kept_and_cap_applies() {
        let mut e = engine("function on_serial(l) comchan.write('x') error('boom') end").unwrap();
        let out = e.on_serial("a");
        assert_eq!(out.actions, vec![ScriptAction::Write("x".into())]);
        assert!(out.error.unwrap().contains("boom"));

        let mut e =
            engine("function on_serial(l) for i=1,5000 do comchan.log('x') end end").unwrap();
        assert_eq!(e.on_serial("a").actions.len(), MAX_ACTIONS_PER_CALL + 1);
    }

    #[test]
    fn sandbox_blocks_io_os_and_load() {
        let mut e = engine("function on_serial(l) comchan.log(tostring(io) .. tostring(os) .. tostring(dofile) .. tostring(load) .. tostring(require)) end").unwrap();
        assert_eq!(
            e.on_serial("a").actions,
            vec![ScriptAction::Log("nilnilnilnilnil".into())]
        );
    }

    #[test]
    fn memory_bomb_is_an_error_not_an_abort() {
        let mut e =
            engine("function on_serial(l) local s = 'x' while true do s = s .. s end end").unwrap();
        assert!(e.on_serial("a").error.is_some());
    }
}
