//! Built-in JavaScript runtime (QuickJS via rquickjs) for yt-dlp's YouTube challenge solver, used
//! when no bun, node or deno is installed. Python sees it as `ytdlpd_jsc.solve(script)`; the
//! provider is `plugins/yt_dlp_plugins/extractor/ytdlpd_jsc.py`.
use std::time::{Duration, Instant};

use pyo3::{exceptions::PyRuntimeError, prelude::*};

/// QuickJS recurses deeply over the 2-4 MB player script: its own limit and the thread's stack.
const JS_STACK: usize = 32 * 1024 * 1024;
const OS_STACK: usize = 64 * 1024 * 1024;
const MEMORY: usize = 1024 * 1024 * 1024;
/// Preprocessing a new player takes about 4 s on a desktop CPU; far beyond that is a hang.
const LIMIT: Duration = Duration::from_secs(120);

/// What deno and node have and QuickJS lacks: `console.log` (captured as the output) and
/// `structuredClone`, which yt-dlp-ejs calls while solving real n challenges (JSON copy is
/// enough for its plain data).
const PRELUDE: &str = r#"
globalThis.__out = [];
globalThis.console = { log: (...a) => { __out.push(a.join(' ')); } };
if (typeof globalThis.structuredClone === 'undefined') {
  globalThis.structuredClone = (v) => (v === undefined ? undefined : JSON.parse(JSON.stringify(v)));
}
"#;

/// Runs `script` (yt-dlp-ejs's stdin script) in a fresh QuickJS runtime and returns what it
/// passed to `console.log`, as `deno run -` would print it.
// shortcut: a fresh runtime per call (lib + core load in ~10 ms); keep the solver installed per
// player if playlists in one worker ever need the 2 ms path.
pub fn solve(script: String) -> Result<String, String> {
    std::thread::Builder::new()
        .name("ytdlpd-jsc".into())
        .stack_size(OS_STACK)
        .spawn(move || run(&script))
        .map_err(|e| format!("cannot start the js thread: {e}"))?
        .join()
        .map_err(|_| "the js thread panicked".to_string())?
}

fn run(script: &str) -> Result<String, String> {
    let runtime = rquickjs::Runtime::new().map_err(|e| format!("cannot start quickjs: {e}"))?;
    runtime.set_max_stack_size(JS_STACK);
    runtime.set_memory_limit(MEMORY);
    let deadline = Instant::now() + LIMIT;
    runtime.set_interrupt_handler(Some(Box::new(move || Instant::now() > deadline)));
    let context =
        rquickjs::Context::full(&runtime).map_err(|e| format!("cannot start quickjs: {e}"))?;
    context.with(|ctx| {
        let fail = |e: rquickjs::Error| match e {
            rquickjs::Error::Exception => {
                let caught = ctx.catch();
                caught
                    .as_exception()
                    .and_then(|x| x.message())
                    .or_else(|| caught.as_string().and_then(|s| s.to_string().ok()))
                    .unwrap_or_else(|| "the script threw".into())
            }
            e => e.to_string(),
        };
        ctx.eval::<(), _>(PRELUDE).map_err(fail)?;
        ctx.eval::<(), _>(script).map_err(fail)?;
        ctx.eval::<String, _>("__out.join('\\n')").map_err(fail)
    })
}

#[pyfunction(name = "solve")]
fn py_solve(py: Python<'_>, script: String) -> PyResult<String> {
    py.detach(|| solve(script)).map_err(PyRuntimeError::new_err)
}

/// Preprocesses the YouTube players served now into yt-dlp's cache at `cache_dir`, through
/// yt-dlp's own solver with `js` (`(key, path)`; `None`: this QuickJS); `plugins/ytdlpd_warm.py`.
/// Needs [`crate::runtime::init`]. Returns the player ids now cached.
pub fn warm(
    cache_dir: &str,
    js: Option<(String, String)>,
    proxy: Option<&str>,
) -> Result<Vec<String>, String> {
    // a probe started with the app imports yt-dlp's solver modules on another thread at the same
    // time; Python then refuses one of the two imports as a deadlock, so wait and try again
    for _ in 0..5 {
        match crate::runtime::with_python(|py| py.import("ytdlpd_warm").map(drop)) {
            Ok(()) => break,
            Err(e) => {
                log::debug!("engine: warm-up import, trying again: {e}");
                std::thread::sleep(Duration::from_secs(1));
            }
        }
    }
    crate::runtime::with_python(|py| {
        let runtimes = pyo3::types::PyDict::new(py);
        if let Some((key, path)) = &js {
            let config = pyo3::types::PyDict::new(py);
            config.set_item("path", path)?;
            runtimes.set_item(key, config)?;
        }
        py.import("ytdlpd_warm")?
            .call_method1("warm", (cache_dir, runtimes, proxy))?
            .extract::<Vec<String>>()
    })
    .map_err(|e| e.to_string())
}

/// Puts the `ytdlpd_jsc` module into `sys.modules`.
pub(crate) fn register(py: Python<'_>) -> PyResult<()> {
    let m = PyModule::new(py, "ytdlpd_jsc")?;
    m.add_function(wrap_pyfunction!(py_solve, &m)?)?;
    py.import("sys")?
        .getattr("modules")?
        .set_item("ytdlpd_jsc", m)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prints_what_the_script_logs() {
        let out = solve("console.log(JSON.stringify({ a: [1, 2] }));".into()).unwrap();
        assert_eq!(out, r#"{"a":[1,2]}"#);
    }

    #[test]
    fn has_structured_clone() {
        // yt-dlp-ejs's meriyah (2026.12) clones AST nodes with it
        let out = solve(
            "const a = { n: [1, { s: 'x' }] }; const b = structuredClone(a); b.n[1].s = 'y';\
             console.log(a.n[1].s + b.n[1].s);"
                .into(),
        )
        .unwrap();
        assert_eq!(out, "xy");
    }

    #[test]
    fn reports_a_throw() {
        let err = solve("throw new Error('no player');".into()).unwrap_err();
        assert!(err.contains("no player"), "{err}");
    }
}
