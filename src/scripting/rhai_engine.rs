use super::{ScriptAction, ScriptEngine};
use rhai::{AST, Engine, ImmutableString, Module, Scope};
use std::sync::{Arc, Mutex};

type Queue = Arc<Mutex<Vec<ScriptAction>>>;

pub struct RhaiScriptEngine {
    engine: Engine,
    ast: AST,
    scope: Scope<'static>,
    queue: Queue,
    has_on_start: bool,
    has_on_serial: bool,
}

fn push(queue: &Queue, action: ScriptAction) {
    if let Ok(mut q) = queue.lock() {
        q.push(action);
    }
}

impl RhaiScriptEngine {
    pub fn from_file(path: &str) -> Result<Self, String> {
        let queue: Queue = Arc::new(Mutex::new(Vec::new()));
        let mut engine = Engine::new();

        // A runaway script must not freeze the monitor.
        engine.set_max_operations(1_000_000);
        engine.set_max_call_levels(32);
        engine.set_max_expr_depths(64, 32);
        engine.set_max_string_size(64 * 1024);
        engine.set_max_array_size(10_000);
        engine.set_max_map_size(1_000);

        // `comchan::log`, `comchan::write`, `comchan::plot`
        let mut api = Module::new();
        {
            let q = queue.clone();
            api.set_native_fn("log", move |msg: ImmutableString| {
                push(&q, ScriptAction::Log(msg.to_string()));
                Ok(())
            });
            let q = queue.clone();
            api.set_native_fn("write", move |data: ImmutableString| {
                push(&q, ScriptAction::Write(data.to_string()));
                Ok(())
            });
            let q = queue.clone();
            api.set_native_fn("plot", move |name: ImmutableString, value: f64| {
                push(
                    &q,
                    ScriptAction::Plot {
                        name: name.to_string(),
                        value,
                    },
                );
                Ok(())
            });
            let q = queue.clone();
            api.set_native_fn("plot", move |name: ImmutableString, value: i64| {
                push(
                    &q,
                    ScriptAction::Plot {
                        name: name.to_string(),
                        value: value as f64,
                    },
                );
                Ok(())
            });
        }
        engine.register_static_module("comchan", api.into());

        // Rhai's `print()` / `debug()` go to the same place as comchan::log.
        let q = queue.clone();
        engine.on_print(move |s| push(&q, ScriptAction::Log(s.to_string())));
        let q = queue.clone();
        engine.on_debug(move |s, _, _| push(&q, ScriptAction::Log(format!("[debug] {s}"))));

        let ast = engine
            .compile_file(path.into())
            .map_err(|e| format!("failed to load '{path}': {e}"))?;

        // Run top-level statements once, then keep only the functions.
        let mut scope = Scope::new();
        engine
            .run_ast_with_scope(&mut scope, &ast)
            .map_err(|e| format!("error in '{path}': {e}"))?;
        let ast = ast.clone_functions_only();

        let has = |name: &str| ast.iter_functions().any(|f| f.name == name);
        let has_on_start = has("on_start");
        let has_on_serial = has("on_serial");

        if !has_on_serial {
            return Err(format!(
                "'{path}' must define `fn on_serial(line) {{ ... }}`"
            ));
        }

        Ok(Self {
            engine,
            ast,
            scope,
            queue,
            has_on_start,
            has_on_serial,
        })
    }

    fn drain(&self) -> Vec<ScriptAction> {
        self.queue
            .lock()
            .map(|mut q| std::mem::take(&mut *q))
            .unwrap_or_default()
    }
}

impl ScriptEngine for RhaiScriptEngine {
    fn on_start(&mut self) -> Result<Vec<ScriptAction>, String> {
        // Top-level `print()` calls from load time end up here too.
        if self.has_on_start {
            self.engine
                .call_fn::<()>(&mut self.scope, &self.ast, "on_start", ())
                .map_err(|e| e.to_string())?;
        }
        Ok(self.drain())
    }

    fn on_serial(&mut self, line: &str) -> Result<Vec<ScriptAction>, String> {
        if !self.has_on_serial {
            return Ok(Vec::new());
        }
        let res =
            self.engine
                .call_fn::<()>(&mut self.scope, &self.ast, "on_serial", (line.to_string(),));
        // Always drain so a failed call can't leak stale actions into the next one.
        let actions = self.drain();
        res.map_err(|e| e.to_string())?;
        Ok(actions)
    }
}
