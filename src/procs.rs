//! Resolve each pane's foreground program via `ps`.
//!
//! tmux's `pane_current_command` reports the executable's file name. Installs
//! that store the binary under a version-named file (Claude Code's
//! `~/.local/bin/claude -> ~/.local/share/claude/versions/2.1.332`) then show up
//! as `2.1.332`, so we read argv[0] of the tty's foreground job leader instead.

use std::collections::HashMap;
use std::path::Path;
use std::process::Command;

/// `/dev/ttys001` → `ttys001`, `/dev/pts/3` → `pts/3`: the form `ps` prints.
pub fn tty_key(pane_tty: &str) -> &str {
    pane_tty.strip_prefix("/dev/").unwrap_or(pane_tty)
}

/// tty (as `ps` names it) → argv[0] basename of that tty's foreground job leader.
/// Empty when `ps` is unavailable or fails, so callers fall back to tmux's name.
pub fn foreground_commands(ttys: &[&str]) -> HashMap<String, String> {
    if ttys.is_empty() {
        return HashMap::new();
    }
    let output = Command::new("ps")
        .args(["-o", "tty=,pid=,tpgid=,args=", "-t", &ttys.join(",")])
        .output();
    match output {
        Ok(o) if o.status.success() => parse_foreground(&String::from_utf8_lossy(&o.stdout)),
        _ => HashMap::new(),
    }
}

/// Keep only job leaders (`pid == tpgid`): helpers the agent spawns into its own
/// process group (e.g. Claude Code's `caffeinate`) share the tty but aren't it.
fn parse_foreground(ps_output: &str) -> HashMap<String, String> {
    let mut leaders = HashMap::new();
    for line in ps_output.lines() {
        let mut fields = line.split_whitespace();
        let (Some(tty), Some(pid), Some(tpgid), Some(argv0)) =
            (fields.next(), fields.next(), fields.next(), fields.next())
        else {
            continue;
        };
        if pid != tpgid {
            continue;
        }
        let name = Path::new(argv0)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(argv0)
            .trim_start_matches('-');
        leaders.insert(tty.to_string(), name.to_string());
    }
    leaders
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_job_leader_not_its_helpers() {
        let ps = "\
ttys021  91000 92006 -zsh
ttys021  92006 92006 claude
ttys021  93741 92006 caffeinate -i -t 300
";
        assert_eq!(parse_foreground(ps).get("ttys021").map(String::as_str), Some("claude"));
    }

    #[test]
    fn uses_basename_of_a_full_argv0_path() {
        let ps = "pts/3  500 500 /home/me/.local/bin/codex --full-auto\n";
        assert_eq!(parse_foreground(ps).get("pts/3").map(String::as_str), Some("codex"));
    }

    #[test]
    fn strips_login_shell_dash() {
        let ps = "ttys002  56470 56470 -zsh\n";
        assert_eq!(parse_foreground(ps).get("ttys002").map(String::as_str), Some("zsh"));
    }

    #[test]
    fn tty_key_drops_dev_prefix() {
        assert_eq!(tty_key("/dev/ttys001"), "ttys001");
        assert_eq!(tty_key("/dev/pts/3"), "pts/3");
    }
}
