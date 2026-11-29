//! Shared config/env constants referenced across the collect, hooks, and TUI
//! modules. Parity with the `CM_*` constants in `scripts/lib.sh`.

/// Env var overriding the per-pane state directory.
pub const ENV_STATE_DIR: &str = "CM_STATE_DIR";

/// Env var overriding how long an attention flag is trusted, in seconds.
pub const ENV_ATTENTION_TTL: &str = "CM_ATTENTION_TTL";

/// Env var overriding the default agent command list.
pub const ENV_AGENTS_DEFAULT: &str = "CM_AGENTS_DEFAULT";

/// Env var pointing Claude Code at a non-default config dir (used by spec 03).
pub const ENV_CLAUDE_CONFIG_DIR: &str = "CLAUDE_CONFIG_DIR";

/// Default seconds an attention flag stays fresh (6h). Matches `CM_ATTENTION_TTL`.
pub const ATTENTION_TTL_DEFAULT: i64 = 21600;

/// Default coding-agent CLI command names matched against `pane_current_command`.
/// Matches `CM_AGENTS_DEFAULT` in `scripts/lib.sh`.
pub const AGENTS_DEFAULT: &str =
    "claude codex copilot gemini aider cursor-agent opencode amp goose qwen crush";

/// Default coalescing window for "done" desktop notifications, in seconds. The
/// default for the tmux option `@agent_monitor_notify_window`, read via
/// `tmux::show_option` and parsed like `@agent_monitor_refresh`.
pub const NOTIFY_WINDOW_DEFAULT_SECS: f64 = 15.0;

/// Attention TTL in seconds, honoring the `CM_ATTENTION_TTL` override.
pub fn attention_ttl() -> i64 {
    std::env::var(ENV_ATTENTION_TTL)
        .ok()
        .and_then(|v| v.trim().parse::<i64>().ok())
        .unwrap_or(ATTENTION_TTL_DEFAULT)
}

/// Default agent command list, honoring the `CM_AGENTS_DEFAULT` override.
pub fn agents_default() -> String {
    std::env::var(ENV_AGENTS_DEFAULT)
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| AGENTS_DEFAULT.to_string())
}
