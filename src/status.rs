//! Pure status classification and presentation. No I/O.
//!
//! Parity with the title-glyph and status-icon helpers in `scripts/lib.sh`
//! (`cm_title_status`, `cm_title_text`, `cm_effective_status`, `cm_icon`,
//! `cm_badge`).

/// Classification of a pane title's leading glyph (as emitted by Claude Code).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TitleStatus {
    /// Braille spinner U+2800..U+28FF — the agent is actively working.
    Working,
    /// Sparkle U+2733 (✳) — the agent is idle / waiting.
    Idle,
    /// No recognized leading glyph.
    Unknown,
}

/// Glyph set for rendering status icons.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IconMode {
    Unicode,
    Ascii,
}

/// Classify a pane title by its leading glyph, at the byte level (no UTF-8
/// decoding needed). Mirrors `cm_title_status`:
///   braille spinner U+2800..U+28FF (UTF-8 `e2 a0..a3 xx`) → Working
///   sparkle U+2733 ✳               (UTF-8 `e2 9c b3`)     → Idle
///   anything else / empty                                 → Unknown
pub fn title_status(title: &str) -> TitleStatus {
    let b = title.as_bytes();
    if b.is_empty() {
        return TitleStatus::Unknown;
    }
    if b[0] != 0xe2 {
        return TitleStatus::Unknown;
    }
    match b.get(1) {
        Some(0xa0 | 0xa1 | 0xa2 | 0xa3) => TitleStatus::Working,
        Some(0x9c) if b.get(2) == Some(&0xb3) => TitleStatus::Idle,
        _ => TitleStatus::Unknown,
    }
}

/// Strip a recognized leading glyph plus the following space for clean display.
/// Mirrors `cm_title_text`: if the title is classified, drop everything up to
/// and including the first space (`${1#* }`); otherwise return it unchanged.
pub fn title_text(title: &str) -> &str {
    if title_status(title) == TitleStatus::Unknown {
        title
    } else {
        match title.find(' ') {
            Some(i) => &title[i + 1..],
            None => title,
        }
    }
}

/// Fold "idle + unseen" into "done". Mirrors `cm_effective_status`.
pub fn effective_status(status: &str, unseen: u8) -> &str {
    if status == "idle" && unseen == 1 {
        "done"
    } else {
        status
    }
}

/// Single source of truth for the glyph/label/color mapping, shared by `icon`,
/// `badge`, and (spec 02) the TUI renderer. Returns
/// `(unicode_glyph, ascii_glyph, label, ansi_color)`. The default arm (`idle`
/// and any unrecognized status) matches the `*` case in bash.
pub fn status_style(eff: &str) -> (&'static str, &'static str, &'static str, &'static str) {
    match eff {
        "working" => ("▶", ">", "working", "\x1b[36m"),
        "attention" => ("⚠", "!", "needs attention", "\x1b[1;31m"),
        "done" => ("✓", "v", "done", "\x1b[32m"),
        "running" => ("●", "o", "running", "\x1b[34m"),
        _ => ("·", ".", "idle", "\x1b[2m"),
    }
}

// The ANSI `icon`/`badge` renderers are the parity reference for `cm_icon`/
// `cm_badge` and are covered by unit tests. The shipped binary colors rows via
// `status_style` + ratatui `Style` instead, so these aren't called at runtime —
// kept (and allowed) as the canonical ANSI mapping for any ANSI context.
#[allow(dead_code)]
const RESET: &str = "\x1b[0m";

#[allow(dead_code)]
fn glyph(eff: &str, mode: IconMode) -> (&'static str, &'static str) {
    let (uni, ascii, _, color) = status_style(eff);
    match mode {
        IconMode::Unicode => (uni, color),
        IconMode::Ascii => (ascii, color),
    }
}

/// Colored status icon only. Mirrors `cm_icon`.
#[allow(dead_code)]
pub fn icon(eff: &str, mode: IconMode) -> String {
    let (g, color) = glyph(eff, mode);
    format!("{color}{g}{RESET}")
}

/// Colored "ICON LABEL". Mirrors `cm_badge`.
#[allow(dead_code)]
pub fn badge(eff: &str, mode: IconMode) -> String {
    let (uni, ascii, label, color) = status_style(eff);
    let g = match mode {
        IconMode::Unicode => uni,
        IconMode::Ascii => ascii,
    };
    format!("{color}{g} {label}{RESET}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn title_status_braille_is_working() {
        // U+2807 braille + space + text
        assert_eq!(title_status("\u{2807} building"), TitleStatus::Working);
        // boundary glyphs of the braille block
        assert_eq!(title_status("\u{2800}x"), TitleStatus::Working);
        assert_eq!(title_status("\u{28FF}x"), TitleStatus::Working);
    }

    #[test]
    fn title_status_sparkle_is_idle() {
        assert_eq!(title_status("\u{2733} waiting"), TitleStatus::Idle);
    }

    #[test]
    fn title_status_plain_text_is_unknown() {
        assert_eq!(title_status("hello world"), TitleStatus::Unknown);
    }

    #[test]
    fn title_status_empty_is_unknown() {
        assert_eq!(title_status(""), TitleStatus::Unknown);
    }

    #[test]
    fn title_status_non_e2_leading_byte_is_unknown() {
        // A multibyte char that does not start with 0xe2 (é = c3 a9).
        assert_eq!(title_status("\u{e9}x"), TitleStatus::Unknown);
        // 0xe2 lead but wrong second byte (e2 80 a6 = horizontal ellipsis …).
        assert_eq!(title_status("\u{2026}"), TitleStatus::Unknown);
    }

    #[test]
    fn title_text_strips_recognized_glyph_and_space() {
        assert_eq!(title_text("\u{2807} building app"), "building app");
        assert_eq!(title_text("\u{2733} waiting"), "waiting");
    }

    #[test]
    fn title_text_leaves_unrecognized_intact() {
        assert_eq!(title_text("plain title"), "plain title");
        assert_eq!(title_text(""), "");
    }

    #[test]
    fn effective_status_idle_unseen_becomes_done() {
        assert_eq!(effective_status("idle", 1), "done");
    }

    #[test]
    fn effective_status_idle_seen_stays_idle() {
        assert_eq!(effective_status("idle", 0), "idle");
    }

    #[test]
    fn effective_status_other_statuses_unchanged() {
        assert_eq!(effective_status("working", 1), "working");
        assert_eq!(effective_status("attention", 1), "attention");
        assert_eq!(effective_status("running", 0), "running");
        assert_eq!(effective_status("done", 1), "done");
    }

    #[test]
    fn icon_glyphs_per_mode() {
        assert_eq!(icon("working", IconMode::Unicode), "\x1b[36m▶\x1b[0m");
        assert_eq!(icon("working", IconMode::Ascii), "\x1b[36m>\x1b[0m");
        assert_eq!(icon("attention", IconMode::Unicode), "\x1b[1;31m⚠\x1b[0m");
        assert_eq!(icon("attention", IconMode::Ascii), "\x1b[1;31m!\x1b[0m");
        assert_eq!(icon("done", IconMode::Unicode), "\x1b[32m✓\x1b[0m");
        assert_eq!(icon("done", IconMode::Ascii), "\x1b[32mv\x1b[0m");
        assert_eq!(icon("running", IconMode::Unicode), "\x1b[34m●\x1b[0m");
        assert_eq!(icon("running", IconMode::Ascii), "\x1b[34mo\x1b[0m");
        assert_eq!(icon("idle", IconMode::Unicode), "\x1b[2m·\x1b[0m");
        assert_eq!(icon("idle", IconMode::Ascii), "\x1b[2m.\x1b[0m");
    }

    #[test]
    fn badge_glyph_and_label_per_mode() {
        assert_eq!(badge("working", IconMode::Unicode), "\x1b[36m▶ working\x1b[0m");
        assert_eq!(
            badge("attention", IconMode::Ascii),
            "\x1b[1;31m! needs attention\x1b[0m"
        );
        assert_eq!(badge("done", IconMode::Unicode), "\x1b[32m✓ done\x1b[0m");
        assert_eq!(badge("running", IconMode::Ascii), "\x1b[34mo running\x1b[0m");
        assert_eq!(badge("idle", IconMode::Unicode), "\x1b[2m· idle\x1b[0m");
    }
}
