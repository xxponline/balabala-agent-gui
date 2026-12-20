use std::path::PathBuf;
use std::process::ExitCode;

use probe_host::{default_plugin_path, run_all, run_real_window};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mode = args.first().map(String::as_str).unwrap_or("run");
    let plugin_path = args
        .get(1)
        .map(PathBuf::from)
        .or_else(|| default_plugin_path().ok());

    let Some(plugin_path) = plugin_path else {
        eprintln!("probe-host: plugin path not found (set PROBE_PLUGIN_PATH)");
        return ExitCode::FAILURE;
    };

    match mode {
        "run" => match run_all(&plugin_path) {
            Ok(summary) => {
                println!("== probe-host run: {} ==", plugin_path.display());
                println!("{}", summary.render());
                ExitCode::SUCCESS
            }
            Err(err) => {
                eprintln!("probe-host run FAILED: {err}");
                ExitCode::FAILURE
            }
        },
        "ui" => match run_real_window(&plugin_path) {
            Ok(evidence) => {
                println!("== probe-host ui: {} ==", plugin_path.display());
                println!(
                    "REAL WINDOW OK: plugin={} panel_title={:?} panel_renders={} focus_ok={} events={} ui_notifies={} settings_hits={}",
                    evidence.plugin_name,
                    evidence.panel_title,
                    evidence.panel_renders,
                    evidence.focus_ok,
                    evidence.events,
                    evidence.ui_notifies,
                    evidence.settings_hits
                );
                ExitCode::SUCCESS
            }
            Err(err) => {
                eprintln!("probe-host ui FAILED: {err}");
                ExitCode::FAILURE
            }
        },
        other => {
            eprintln!("usage: probe-host [run|ui] [plugin.dylib] (got {other})");
            ExitCode::FAILURE
        }
    }
}
