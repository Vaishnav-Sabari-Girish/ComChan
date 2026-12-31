use super::{ScriptAction, ScriptEngine, ScriptOutput};
use rhai::{AST, CallFnOptions, Dynamic, Engine, ImmutableString, Map, Module, Scope};
use std::sync::{Arc, Mutex};

type Queue = Arc<Mutex<Vec<ScriptAction>>>;

/// Most actions one callback may queue. Anything beyond this is dropped, so a
/// runaway loop can't exhaust memory before the host drains the queue.
const MAX_ACTIONS_PER_CALL: usize = 1_000;

pub struct RhaiScriptEngine {
    engine: Engine,
    ast: AST,
    scope: Scope<'static>,
    /// Persistent state shared by all callbacks; scripts reach it as `this`.
    state: Dynamic,
    queue: Queue,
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

impl RhaiScriptEngine {
    pub fn from_file(path: &str) -> Result<Self, String> {
        let queue: Queue = Arc::new(Mutex::new(Vec::new()));
        let mut engine = Engine::new();

        // A runaway script must not freeze the monitor.
        engine.set_max_operations(1_000_000);
        engine.set_max_call_levels(32);
        engine.set_max_expr_depths(64, 32);
        engine.set_max_string_size(16 * 1024);
        engine.set_max_array_size(10_000);
        engine.set_max_map_size(1_000);

        // `comchan::log`, `comchan::write`, `comchan::plot`, `comchan::mark`
        let mut api = Module::new();
        {
            let q = queue.clone();
            api.set_native_fn("log", move |msg: ImmutableString| {
                push(&q, ScriptAction::Log(msg.to_string()));
                Ok(())
            });
            let q = queue.clone();
            api.set_native_fn("mark", move |label: ImmutableString| {
                push(&q, ScriptAction::Mark(crate::export::clean_label(&label)));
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

        // Validate the hooks' signatures now instead of failing on every line.
        let arities = |name: &str| -> Vec<usize> {
            ast.iter_functions()
                .filter(|f| f.name == name)
                .map(|f| f.params.len())
                .collect()
        };
        if !arities("on_serial").contains(&1) {
            return Err(format!(
                "'{path}' must define `fn on_serial(line) {{ ... }}` (exactly one parameter)"
            ));
        }
        let start_arities = arities("on_start");
        if !start_arities.is_empty() && !start_arities.contains(&0) {
            return Err(format!(
                "'{path}': `on_start` must take no parameters: `fn on_start() {{ ... }}`"
            ));
        }
        let has_on_start = !start_arities.is_empty();

        Ok(Self {
            engine,
            ast,
            scope,
            state: Dynamic::from_map(Map::new()),
            queue,
            has_on_start,
        })
    }

    fn drain(&self) -> Vec<ScriptAction> {
        self.queue
            .lock()
            .map(|mut q| std::mem::take(&mut *q))
            .unwrap_or_default()
    }

    /// Call a hook with `this` bound to the persistent state map.
    /// The hook's return value is ignored, so any trailing expression is fine.
    /// Actions queued before an error are still returned.
    fn call(&mut self, name: &str, args: impl rhai::FuncArgs) -> ScriptOutput {
        // Keep anything queued outside a callback (e.g. by top-level `print()`).
        let mut actions = self.drain();

        let options = CallFnOptions::new()
            .eval_ast(false)
            .bind_this_ptr(&mut self.state);
        let res = self.engine.call_fn_with_options::<Dynamic>(
            options,
            &mut self.scope,
            &self.ast,
            name,
            args,
        );

        actions.extend(self.drain());
        ScriptOutput {
            actions,
            error: res.err().map(|e| e.to_string()),
        }
    }
}

impl ScriptEngine for RhaiScriptEngine {
    fn on_start(&mut self) -> ScriptOutput {
        // `drain` inside `call` also picks up load-time `print()` output.
        if self.has_on_start {
            self.call("on_start", ())
        } else {
            ScriptOutput {
                actions: self.drain(),
                error: None,
            }
        }
    }

    fn on_serial(&mut self, line: &str) -> ScriptOutput {
        self.call("on_serial", (line.to_string(),))
    }
}
