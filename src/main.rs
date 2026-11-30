//! agent-monitor — the single Rust binary. Subcommand dispatch lives here; the
//! module logic lives in the other files.
//!
//! Usage:
//!   agent-monitor                         launch the always-on sidebar (TUI)
//!   agent-monitor collect                 print one TSV row per agent pane
//!   agent-monitor hook working            UserPromptSubmit hook (reads $TMUX_PANE)
//!   agent-monitor hook seen <pane_id>     tmux pane-focus-in hook
//!   agent-monitor hook subagent           PreToolUse/Task hook (records a subagent)
//!   agent-monitor hook subagent-done      PostToolUse/Task hook (completes a subagent)
//!   agent-monitor notify attention|done   stamp pane state on a Claude notification
//!   agent-monitor install-hooks [--prune-noisy]
//!   agent-monitor uninstall-hooks [--restore <backup>]

mod collect;
mod config;
mod hooks;
mod notify;
mod procs;
mod state;
mod status;
mod tmux;
mod tui;

use std::path::Path;
use std::process::ExitCode;

use anyhow::{bail, Result};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let argv: Vec<&str> = args.iter().map(String::as_str).collect();

    match dispatch(&argv) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("agent-monitor: {e}");
            ExitCode::FAILURE
        }
    }
}

/// Route a subcommand. The `hook`/`notify` paths are deliberately non-fatal
/// (always `Ok(SUCCESS)`) so a Claude Code hook can never block the agent.
/// Everything else may fail and exit non-zero.
fn dispatch(argv: &[&str]) -> Result<ExitCode> {
    match argv {
        // No args → launch the sidebar.
        [] => {
            tui::run()?;
            Ok(ExitCode::SUCCESS)
        }

        // Read-only data source.
        ["collect"] => {
            collect::print_tsv();
            Ok(ExitCode::SUCCESS)
        }

        // --- Claude/tmux hook paths: never block the agent (always exit 0) ---
        ["hook", "working"] => {
            hooks::run_working();
            Ok(ExitCode::SUCCESS)
        }
        ["hook", "seen", pane_id] => {
            hooks::seen(pane_id);
            Ok(ExitCode::SUCCESS)
        }
        ["hook", "subagent"] => {
            hooks::run_subagent();
            Ok(ExitCode::SUCCESS)
        }
        ["hook", "subagent-done"] => {
            hooks::run_subagent_done();
            Ok(ExitCode::SUCCESS)
        }
        ["notify", event @ ("attention" | "done")] => {
            hooks::notify(event);
            Ok(ExitCode::SUCCESS)
        }

        // --- settings.json installers: may fail, exit non-zero on error ---
        ["install-hooks"] => {
            hooks::install_hooks(false)?;
            Ok(ExitCode::SUCCESS)
        }
        ["install-hooks", "--prune-noisy"] => {
            hooks::install_hooks(true)?;
            Ok(ExitCode::SUCCESS)
        }
        ["uninstall-hooks"] => {
            hooks::uninstall_hooks()?;
            Ok(ExitCode::SUCCESS)
        }
        ["uninstall-hooks", "--restore", backup] => {
            hooks::restore(Path::new(backup))?;
            Ok(ExitCode::SUCCESS)
        }

        // Anything else: short usage to stderr, non-zero exit.
        _ => {
            bail!("{}", usage());
        }
    }
}

fn usage() -> &'static str {
    "unknown command\n\
     usage:\n  \
       agent-monitor                         launch the sidebar\n  \
       agent-monitor collect                 print agent panes as TSV\n  \
       agent-monitor hook working\n  \
       agent-monitor hook seen <pane_id>\n  \
       agent-monitor hook subagent\n  \
       agent-monitor hook subagent-done\n  \
       agent-monitor notify attention|done\n  \
       agent-monitor install-hooks [--prune-noisy]\n  \
       agent-monitor uninstall-hooks [--restore <backup>]"
}
