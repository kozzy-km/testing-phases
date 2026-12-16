//! Script editor tabs: Luau syntax highlighting, line numbers, live compile
//! check, fullscreen maximize, Portrait/Landscape orientation toggle,
//! touch-friendly Luau autocomplete, and smart bracket/quote/block auto-closing.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use egui::text::{LayoutJob, TextFormat};
use egui::{Color32, FontId, RichText, Stroke, Vec2};
use rbx_dom_weak::types::{Ref, Variant};

use crate::app::Editor;
use rustudio_engine::runtime;

mod chrome;
mod fullscreen;
mod minimap;
mod run;

use chrome::{apply_history, ChromeAction, HistoryAction, ScriptChrome};
use fullscreen::FullscreenState;
use minimap::MinimapCache;
pub(crate) use run::RunPhase;
use run::ScriptRunState;

const KEYWORDS: &[&str] = &[
    "and", "break", "const", "continue", "do", "else", "elseif", "end", "false", "for",
    "function", "if", "in", "local", "nil", "not", "or", "repeat", "return", "then", "true",
    "type", "until", "while",
];

const GLOBALS: &[&str] = &[
    "game",
    "workspace",
    "Workspace",
    "script",
    "Instance",
    "Vector3",
    "Vector2",
    "CFrame",
    "Color3",
    "BrickColor",
    "UDim",
    "UDim2",
    "TweenInfo",
    "RaycastParams",
    "Enum",
    "task",
    "print",
    "warn",
    "error",
    "require",
    "typeof",
    "type",
    "math",
    "string",
    "table",
    "pcall",
    "xpcall",
    "pairs",
    "ipairs",
    "next",
    "select",
    "tostring",
    "tonumber",
    "setmetatable",
    "getmetatable",
    "assert",
    "wait",
    "spawn",
    "delay",
    "tick",
    "time",
    "coroutine",
    "buffer",
    "bit32",
    "utf8",
    "os",
    "debug",
    "self",
    "shared",
    "_G",
    "rawget",
    "rawset",
    "rawequal",
    "unpack",
];

// ------------------------------------------------------------------ autocomplete catalog

use crate::luau_intellisense::{AcContext, AcItem};
#[cfg(test)]
use crate::luau_intellisense::AcKind;

/// Which kind of declaration an outline row stands for.
#[derive(Clone, Copy, PartialEq, Eq)]
enum SymKind {
    LocalFn,
    Fn,
    VarFn,
    Local,
    Var,
}

impl SymKind {
    fn tag(self) -> &'static str {
        match self {
            SymKind::LocalFn => "local fn",
            SymKind::Fn => "fn",
            SymKind::VarFn => "fn",
            SymKind::Local => "local",
            SymKind::Var => "var",
        }
    }
}

/// One declaration in the open script (Outline rows, minimap tinted rows).
struct ScriptSymbol {
    depth: usize,
    kind: SymKind,
    name: String,
    /// 1-based line.
    line: usize,
}

fn decl_name_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Takes `name` / `name.sub` / `name:method` from the front of `s`.
fn capture_decl_name(s: &str) -> Option<String> {
    let mut end = 0;
    for (idx, c) in s.char_indices() {
        if decl_name_char(c) || c == '.' || c == ':' {
            end = idx + c.len_utf8();
        } else {
            break;
        }
    }
    if end == 0 {
        return None;
    }
    let name = s[..end].trim_end_matches(['.', ':']);
    (!name.is_empty()).then(|| name.to_string())
}

/// Scans the script for declarations, for the Outline panel and the
/// minimap's declaration-tinted rows. Single pass, no regex.
fn scan_symbols(text: &str) -> Vec<ScriptSymbol> {
    let mut out = Vec::new();
    for (i, raw) in text.lines().enumerate() {
        if out.len() >= 400 {
            break;
        }
        let trimmed = raw.trim_start();
        if trimmed.is_empty() || trimmed.starts_with("--") {
            continue;
        }
        let depth = (raw.len() - trimmed.len()) / 4;
        let decl = (|| -> Option<(SymKind, String)> {
            let (is_local, rest) = match trimmed.strip_prefix("local ") {
                Some(r) => (true, r.trim_start()),
                None => (false, trimmed),
            };
            // `function a.b()` / `local function a.b()`
            if let Some(after) = rest.strip_prefix("function ") {
                let n = capture_decl_name(after)?;
                return Some((if is_local { SymKind::LocalFn } else { SymKind::Fn }, n));
            }
            // `x = function …` / `x.y = function …` / `a:b = function …`
            if let Some(eq) = rest.find('=') {
                if rest[eq + 1..].trim_start().starts_with("function") {
                    let lhs = rest[..eq].trim();
                    if !lhs.is_empty()
                        && lhs
                            .chars()
                            .all(|c| decl_name_char(c) || c == '.' || c == ':')
                        && lhs.chars().next().is_some_and(|c| c.is_alphabetic() || c == '_')
                    {
                        return Some((SymKind::VarFn, lhs.to_string()));
                    }
                    return None;
                }
                // `local x, y = 1, 2` / plain `name = value`; `==` is not a declaration.
                if rest[eq + 1..].starts_with('=') {
                    return None;
                }
            }
            // First identifier of the statement.
            let end = rest
                .char_indices()
                .take_while(|(_, c)| decl_name_char(*c) || *c == '.' || *c == ':')
                .map(|(idx, c)| idx + c.len_utf8())
                .last()?;
            let n = &rest[..end];
            if n.is_empty() || !n.chars().next().is_some_and(|c| c.is_alphabetic() || c == '_') {
                return None;
            }
            Some((if is_local { SymKind::Local } else { SymKind::Var }, n.to_string()))
        })();
        let Some((kind, name)) = decl else { continue };
        out.push(ScriptSymbol { depth, kind, name, line: i + 1 });
    }
    out
}

/// The Outline panel: the script's declarations, click to jump.
/// `jump` receives the 1-based line to reveal, if any row was clicked.
fn outline_panel(ui: &mut egui::Ui, symbols: &[ScriptSymbol], pal: &crate::studio_ui::theme::ThemePalette, jump: &mut Option<usize>) {
    if symbols.is_empty() {
        ui.add_space(4.0);
        ui.label(RichText::new("No symbols yet").small().color(pal.text_dim));
        return;
    }
    egui::ScrollArea::vertical()
        .id_salt("script_outline")
        .auto_shrink([false, true])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            for s in symbols {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    ui.add_space((s.depth.min(12) as f32) * 10.0);
                    let tag_col = match s.kind {
                        SymKind::LocalFn | SymKind::Fn | SymKind::VarFn => pal.accent,
                        SymKind::Local | SymKind::Var => pal.text_muted,
                    };
                    ui.label(RichText::new(s.kind.tag()).monospace().size(9.0).color(tag_col));
                    let resp = ui.add(egui::Label::new(RichText::new(&s.name).monospace().size(11.0).color(pal.text)).truncate());
                    if resp.clicked() {
                        *jump = Some(s.line);
                    }
                    resp.on_hover_text(format!("{}  —  line {}", s.kind.tag(), s.line));
                });
            }
        });
}

/// Legacy four-space fixtures for the pure editing tests.
#[cfg(test)]
fn indent_lines(text: &str, start: usize, end: usize, dedent: bool) -> (String, usize, usize) {
    indent_lines_with(text, start, end, dedent, "    ")
}

/// Indent (`dedent = false`) / outdent the lines `start..end` spans (char
/// indices) by `unit`. Returns (new text, new start, new end) in char indices.
/// Blank lines are not padded when indenting.
fn indent_lines_with(text: &str, start: usize, end: usize, dedent: bool, unit: &str) -> (String, usize, usize) {
    let unit_width = unit.chars().count().max(1);
    let total_chars = text.chars().count();
    let lo = start.min(end).min(total_chars);
    let hi = start.max(end).min(total_chars);

    let lines: Vec<&str> = text.split('\n').collect();
    let mut starts: Vec<usize> = Vec::with_capacity(lines.len());
    let mut acc = 0usize;
    for l in &lines {
        starts.push(acc);
        acc += l.chars().count() + 1;
    }
    let line_of = |ci: usize| match starts.binary_search(&ci) {
        Ok(i) => i,
        Err(i) => i.saturating_sub(1),
    };
    let start_line = line_of(lo);
    let mut end_line = line_of(hi);
    if hi > lo && end_line > start_line && hi == starts[end_line] {
        end_line -= 1;
    }

    let mut removed = vec![0usize; lines.len()];
    let mut added = vec![0usize; lines.len()];
    let mut out: Vec<String> = Vec::with_capacity(lines.len());
    for (i, &line) in lines.iter().enumerate() {
        if i < start_line || i > end_line {
            out.push(line.to_string());
            continue;
        }
        if dedent {
            let removed_chars: usize = if line.starts_with('\t') {
                1
            } else {
                line.chars().take(unit_width).take_while(|&c| c == ' ').count()
            };
            if removed_chars > 0 {
                let byte_cut = line.char_indices().nth(removed_chars).map_or(line.len(), |(i, _)| i);
                out.push(line[byte_cut..].to_string());
                removed[i] = removed_chars;
            } else {
                out.push(line.to_string());
            }
        } else if line.trim().is_empty() {
            // Leave visually-blank lines untouched.
            out.push(line.to_string());
        } else {
            out.push(format!("{unit}{line}"));
            added[i] = unit_width;
        }
    }
    let new_text = out.join("\n");

    let (new_lo, new_hi) = if dedent {
        let shift = |pos: usize| -> usize {
            let ln = line_of(pos);
            let mut total = 0usize;
            for i in start_line..ln {
                total += removed[i];
            }
            total + (pos - starts[ln]).min(removed[ln])
        };
        (lo - shift(lo), hi - shift(hi))
    } else {
        let shift = |pos: usize| -> usize {
            let ln = line_of(pos);
            added[start_line..=ln].iter().sum()
        };
        (lo + shift(lo), hi + shift(hi))
    };
    (new_text, new_lo, new_hi)
}

fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn is_ident_start(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '_'
}

/// Scrapes declared local variables, function names, and loop/parameter
/// identifiers from Luau source text.
fn scrape_dynamic_identifiers(src: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut push = |name: &str| {
        if name.len() >= 2
            && !KEYWORDS.contains(&name)
            && !GLOBALS.contains(&name)
            && seen.insert(name.to_string())
        {
            found.push(name.to_string());
        }
    };

    for raw_line in src.lines() {
        let line = strip_line_comment(raw_line).trim();
        if line.is_empty() {
            continue;
        }
        // `export function foo(a, b)`, `local function foo(a, b)`, `function foo(a, b)`, `function Mod:Bar(a)`
        if let Some(rest) = line
            .strip_prefix("export function ")
            .or_else(|| line.strip_prefix("local function "))
            .or_else(|| line.strip_prefix("function "))
        {
            let rest = rest.trim_start();
            let name_end = rest
                .find(|c: char| !is_ident_char(c) && c != '.' && c != ':')
                .unwrap_or(rest.len());
            let full = &rest[..name_end];
            // Record the final identifier segment (and the base if plain).
            for seg in full.split(|c| c == '.' || c == ':') {
                if seg.chars().next().is_some_and(is_ident_start) {
                    push(seg);
                }
            }
            if let Some(open) = rest.find('(') {
                if let Some(close) = rest[open + 1..].find(')') {
                    let params = &rest[open + 1..open + 1 + close];
                    for p in params.split(',') {
                        let p = p.split(':').next().unwrap_or("").trim();
                        if p.chars().next().is_some_and(is_ident_start)
                            && p.chars().all(is_ident_char)
                        {
                            push(p);
                        }
                    }
                }
            }
            continue;
        }
        // `if local x = ... then`, `elseif local x = ... then`, `if const x = ... then`,
        // `elseif const x = ... then`, `while local x = ... do`, `while const x = ... do`
        if let Some(rest) = line
            .strip_prefix("if local ")
            .or_else(|| line.strip_prefix("if const "))
            .or_else(|| line.strip_prefix("elseif local "))
            .or_else(|| line.strip_prefix("elseif const "))
            .or_else(|| line.strip_prefix("while local "))
            .or_else(|| line.strip_prefix("while const "))
        {
            let lhs = rest.split('=').next().unwrap_or(rest);
            for var in lhs.split(',') {
                let name = var.split(':').next().unwrap_or("").trim();
                if name.chars().next().is_some_and(is_ident_start)
                    && name.chars().all(is_ident_char)
                {
                    push(name);
                }
            }
            continue;
        }
        // `export local a = ...`, `export const A = ...`, `local a, b = ...`, `const a, b = ...`
        if let Some(rest) = line
            .strip_prefix("export local ")
            .or_else(|| line.strip_prefix("export const "))
            .or_else(|| line.strip_prefix("local "))
            .or_else(|| line.strip_prefix("const "))
        {
            let lhs = rest.split('=').next().unwrap_or(rest);
            for var in lhs.split(',') {
                let name = var.split(':').next().unwrap_or("").trim();
                if name.chars().next().is_some_and(is_ident_start)
                    && name.chars().all(is_ident_char)
                {
                    push(name);
                }
            }
            // Also scrape inline `if local x = ... then` / `if const x = ... then` expressions on RHS.
            if let Some((_, rhs)) = rest.split_once('=') {
                let rhs = rhs.trim();
                if let Some(cond_rest) = rhs
                    .strip_prefix("if local ")
                    .or_else(|| rhs.strip_prefix("if const "))
                {
                    let inner_lhs = cond_rest.split('=').next().unwrap_or(cond_rest);
                    for var in inner_lhs.split(',') {
                        let name = var.split(':').next().unwrap_or("").trim();
                        if name.chars().next().is_some_and(is_ident_start)
                            && name.chars().all(is_ident_char)
                        {
                            push(name);
                        }
                    }
                }
            }
            continue;
        }
        // `for i, v in ...` or `for i = 1, 10 do`
        if let Some(rest) = line.strip_prefix("for ") {
            let lhs = rest
                .split(" in ")
                .next()
                .and_then(|s| s.split('=').next())
                .unwrap_or("");
            for var in lhs.split(',') {
                let name = var.split(':').next().unwrap_or("").trim();
                if name.chars().next().is_some_and(is_ident_start)
                    && name.chars().all(is_ident_char)
                {
                    push(name);
                }
            }
        }
    }
    found
}

/// Builds ranked 1:1 Roblox Studio Luau IntelliSense completions for `src` at `cursor`.
fn build_completions_with_doc(
    src: &str,
    cursor: usize,
    doc: Option<&rustudio_core::doc::Document>,
    script_ref: Option<Ref>,
    plugin_items: &[(String, String)],
) -> Option<(AcContext, Vec<AcItem>)> {
    let dynamic = scrape_dynamic_identifiers(src);
    crate::luau_intellisense::build_completions(
        src,
        cursor,
        doc,
        script_ref,
        plugin_items,
        &dynamic,
    )
}

#[cfg(test)]
fn build_completions(
    src: &str,
    cursor: usize,
    plugin_items: &[(String, String)],
) -> Option<(AcContext, Vec<AcItem>)> {
    build_completions_with_doc(src, cursor, None, None, plugin_items)
}

// ------------------------------------------------------------------ auto-closing & smart blocks

/// Strips a trailing single-line `-- ...` comment outside of string literals.
fn strip_line_comment(line: &str) -> &str {
    let bytes = line.as_bytes();
    let mut i = 0;
    let mut quote: Option<u8> = None;
    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = quote {
            if b == b'\\' {
                i += 2;
                continue;
            }
            if b == q {
                quote = None;
            }
            i += 1;
            continue;
        }
        if b == b'"' || b == b'\'' || b == b'`' {
            quote = Some(b);
            i += 1;
            continue;
        }
        if b == b'-' && bytes.get(i + 1) == Some(&b'-') {
            return &line[..i];
        }
        i += 1;
    }
    line
}

fn ends_with_keyword(s: &str, kw: &str) -> bool {
    if !s.ends_with(kw) {
        return false;
    }
    let prefix_len = s.len() - kw.len();
    if prefix_len == 0 {
        return true;
    }
    s[..prefix_len]
        .chars()
        .next_back()
        .is_none_or(|c| !is_ident_char(c))
}

/// Checks if `line` (a single line before Enter) opens a Luau block and returns
/// the corresponding closing keyword (`"end"` or `"until "`).
fn line_block_closer(raw_line: &str) -> Option<&'static str> {
    let trimmed = strip_line_comment(raw_line).trim();
    if trimmed.is_empty() {
        return None;
    }
    // `elseif ... then` continues an existing `if` block; do not insert another `end`.
    if trimmed.starts_with("elseif")
        && trimmed
            .as_bytes()
            .get(6)
            .is_none_or(|b| !b.is_ascii_alphanumeric() && *b != b'_')
    {
        return None;
    }
    if ends_with_keyword(trimmed, "repeat") {
        return Some("until ");
    }
    if ends_with_keyword(trimmed, "then") || ends_with_keyword(trimmed, "do") {
        return Some("end");
    }
    // Function header ending with `)` (or return type annotation like `): number`) without `end` on the same line.
    if !ends_with_keyword(trimmed, "end") {
        let tokens = tokenize(trimmed);
        let has_fn = tokens
            .iter()
            .any(|(r, t)| *t == Tok::Keyword && &trimmed[r.clone()] == "function");
        let has_end = tokens
            .iter()
            .any(|(r, t)| *t == Tok::Keyword && &trimmed[r.clone()] == "end");
        if has_fn && !has_end && trimmed.contains('(') && trimmed.contains(')') {
            return Some("end");
        }
    }
    None
}

/// Computes `(end_balance, repeat_balance)` across the whole Luau script.
/// Positive means there are more unclosed openers than closers.
fn block_balance(src: &str) -> (isize, isize) {
    let mut end_bal: isize = 0;
    let mut repeat_bal: isize = 0;
    let mut prev_sig: Option<(Tok, &str)> = None;
    for (range, tok) in tokenize(src) {
        let text = &src[range];
        if tok == Tok::Comment || (tok == Tok::Plain && text.trim().is_empty()) {
            continue;
        }
        if tok == Tok::Keyword {
            match text {
                // In Luau: `if ... then`, `for ... do`, `while ... do`, bare `do`,
                // and `function ...` each close with `end`. Counting `do` covers
                // `for`, `while`, and bare `do` without double-counting.
                // Skip `if` expressions (preceded by `=`, `(`, `,`, `{`, `return`, `and`, `or`, `not`, etc.).
                "if" => {
                    let is_if_expr = matches!(
                        prev_sig,
                        Some((Tok::Op, "=" | "(" | "," | "{" | "[" | "+" | "-" | "*" | "/" | ".."))
                            | Some((Tok::Keyword, "return" | "and" | "or" | "not"))
                    );
                    if !is_if_expr {
                        end_bal += 1;
                    }
                }
                "do" | "function" => end_bal += 1,
                "end" => end_bal -= 1,
                "repeat" => repeat_bal += 1,
                "until" => repeat_bal -= 1,
                _ => {}
            }
        }
        prev_sig = Some((tok, text));
    }
    (end_bal, repeat_bal)
}

fn matching_closer(open: char) -> Option<char> {
    match open {
        '(' => Some(')'),
        '[' => Some(']'),
        '{' => Some('}'),
        '"' => Some('"'),
        '\'' => Some('\''),
        _ => None,
    }
}

fn is_closing_pair_char(c: char) -> bool {
    matches!(c, ')' | ']' | '}' | '"' | '\'')
}

/// Applies auto-closing brackets/quotes, smart skip-over, smart backspace on
/// empty pairs, and smart Luau block auto-close on Enter by diffing the text
/// before and after a single `TextEdit` frame.
///
/// Returns `Some((updated_text, new_cursor_char_index))` if a transform applied.
fn apply_auto_edit(
    prev_text: &str,
    prev_cursor: usize,
    new_text: &str,
    new_cursor: usize,
) -> Option<(String, usize)> {
    apply_auto_edit_with_unit(prev_text, prev_cursor, new_text, new_cursor, &editor_indent_unit())
}

fn apply_auto_edit_with_unit(
    prev_text: &str,
    prev_cursor: usize,
    new_text: &str,
    new_cursor: usize,
    indent_unit: &str,
) -> Option<(String, usize)> {
    let prev_chars: Vec<char> = prev_text.chars().collect();
    let mut new_chars: Vec<char> = new_text.chars().collect();

    // Case 1: Single character inserted at `prev_cursor` (`new_cursor == prev_cursor + 1`).
    if new_chars.len() == prev_chars.len() + 1 && new_cursor == prev_cursor + 1 && new_cursor >= 1 {
        let ch = new_chars[new_cursor - 1];
        let next_ch = new_chars.get(new_cursor).copied();
        let prev_ch = if new_cursor >= 2 {
            Some(new_chars[new_cursor - 2])
        } else {
            None
        };

        // 1a. Smart skip-over: typing a closing char right before an identical closing char.
        if is_closing_pair_char(ch) && next_ch == Some(ch) {
            // For quotes, avoid skipping if escaped (`\"`).
            if !(matches!(ch, '"' | '\'') && prev_ch == Some('\\')) {
                new_chars.remove(new_cursor - 1);
                return Some((new_chars.into_iter().collect(), new_cursor));
            }
        }

        // 1b. Auto-closing opening bracket or quote.
        if let Some(close) = matching_closer(ch) {
            let is_quote = matches!(ch, '"' | '\'');
            let skip_quote = is_quote
                && (prev_ch.is_some_and(|c| c == '\\' || is_ident_char(c))
                    || next_ch.is_some_and(is_ident_char));
            let skip_bracket = !is_quote && next_ch.is_some_and(is_ident_char);
            if !skip_quote && !skip_bracket {
                new_chars.insert(new_cursor, close);
                return Some((new_chars.into_iter().collect(), new_cursor));
            }
        }

        // 1c. Smart Luau block auto-close on Enter (`\n`).
        if ch == '\n' {
            let line_end = new_cursor - 1;
            let mut line_start = line_end;
            while line_start > 0 && new_chars[line_start - 1] != '\n' {
                line_start -= 1;
            }
            let prev_line: String = new_chars[line_start..line_end].iter().collect();
            let parent_indent: String = prev_line
                .chars()
                .take_while(|c| *c == ' ' || *c == '\t')
                .collect();
            if let Some(closer) = line_block_closer(&prev_line) {
                let (end_bal, repeat_bal) = block_balance(new_text);
                let unbalanced = match closer {
                    "until " => repeat_bal > 0,
                    _ => end_bal > 0,
                };
                if unbalanced {
                    let middle_indent = format!("{parent_indent}{indent_unit}");
                    let insert_str = format!("{middle_indent}\n{parent_indent}{closer}");
                    let cursor_offset = middle_indent.chars().count();
                    let insert_chars: Vec<char> = insert_str.chars().collect();
                    new_chars.splice(new_cursor..new_cursor, insert_chars);
                    return Some((new_chars.into_iter().collect(), new_cursor + cursor_offset));
                }
            }

            // Preserve parent indentation on normal Enter if indented.
            if !parent_indent.is_empty() {
                let indent_chars: Vec<char> = parent_indent.chars().collect();
                let len = indent_chars.len();
                new_chars.splice(new_cursor..new_cursor, indent_chars);
                return Some((new_chars.into_iter().collect(), new_cursor + len));
            }
        }
    }

    // Case 2: Smart backspace deleting an empty pair `()`, `[]`, `{}`, `""`, `''`.
    if new_chars.len() + 1 == prev_chars.len()
        && prev_cursor == new_cursor + 1
        && new_cursor < prev_chars.len()
    {
        let deleted = prev_chars[new_cursor];
        if let Some(expected_close) = matching_closer(deleted) {
            if new_chars.get(new_cursor).copied() == Some(expected_close) {
                new_chars.remove(new_cursor);
                return Some((new_chars.into_iter().collect(), new_cursor));
            }
        }
    }

    None
}

// ------------------------------------------------------------------ syntax highlighting

#[derive(Debug, Clone, Copy, PartialEq)]
enum Tok {
    Plain,
    Keyword,
    Global,
    Str,
    Num,
    Comment,
    Op,
}

/// Splits Luau source into coloured spans (byte ranges).
fn tokenize(src: &str) -> Vec<(std::ops::Range<usize>, Tok)> {
    let b = src.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    // `[[ ... ]]` / `[==[ ... ]==]` long brackets; returns the end index.
    let long_bracket = |at: usize| -> Option<usize> {
        if b.get(at) != Some(&b'[') {
            return None;
        }
        let mut j = at + 1;
        let mut level = 0;
        while b.get(j) == Some(&b'=') {
            level += 1;
            j += 1;
        }
        if b.get(j) != Some(&b'[') {
            return None;
        }
        let close: String = format!("]{}]", "=".repeat(level));
        Some(
            src[j + 1..]
                .find(&close)
                .map(|p| j + 1 + p + close.len())
                .unwrap_or(src.len()),
        )
    };
    while i < b.len() {
        let c = b[i];
        let start = i;
        if c == b'-' && b.get(i + 1) == Some(&b'-') {
            i = long_bracket(i + 2)
                .unwrap_or_else(|| src[i..].find('\n').map(|p| i + p).unwrap_or(src.len()));
            out.push((start..i, Tok::Comment));
        } else if c == b'"' || c == b'\'' || c == b'`' {
            i += 1;
            while i < b.len() && b[i] != c && b[i] != b'\n' {
                i += if b[i] == b'\\' { 2 } else { 1 };
            }
            i = (i + 1).min(b.len());
            out.push((start..i, Tok::Str));
        } else if let Some(end) = (c == b'[').then(|| long_bracket(i)).flatten() {
            i = end;
            out.push((start..i, Tok::Str));
        } else if c.is_ascii_digit()
            || (c == b'.' && b.get(i + 1).is_some_and(|d| d.is_ascii_digit()))
        {
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'.' || b[i] == b'_') {
                i += 1;
            }
            out.push((start..i, Tok::Num));
        } else if c.is_ascii_alphabetic() || c == b'_' {
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                i += 1;
            }
            let word = &src[start..i];
            let after_dot = start > 0 && (b[start - 1] == b'.' || b[start - 1] == b':');
            let is_export_kw = word == "export" && !after_dot && {
                let rest = src[i..].trim_start_matches([' ', '\t']);
                let next_end = rest
                    .find(|c: char| !is_ident_char(c))
                    .unwrap_or(rest.len());
                matches!(&rest[..next_end], "local" | "const" | "function" | "type")
            };
            let t = if KEYWORDS.contains(&word) || is_export_kw {
                Tok::Keyword
            } else if GLOBALS.contains(&word) && !after_dot {
                Tok::Global
            } else {
                Tok::Plain
            };
            out.push((start..i, t));
        } else if c.is_ascii_punctuation() {
            i += 1;
            out.push((start..i, Tok::Op));
        } else {
            // Whitespace and anything else (including multi-byte UTF-8).
            i += 1;
            while i < b.len() && !src.is_char_boundary(i) {
                i += 1;
            }
            out.push((start..i, Tok::Plain));
        }
    }
    out
}

/// Byte range of a 1-based line.
fn line_range(src: &str, line: usize) -> Option<std::ops::Range<usize>> {
    let mut start = 0;
    for (n, l) in src.split('\n').enumerate() {
        if n + 1 == line {
            return Some(start..start + l.len());
        }
        start += l.len() + 1;
    }
    None
}

/// Finds all non-overlapping occurrences of `query` in `text`, returning
/// `(byte_range, char_range)` pairs. Safe for arbitrary UTF-8.
pub(crate) fn find_matches_in_text(
    text: &str,
    query: &str,
    match_case: bool,
) -> Vec<(std::ops::Range<usize>, std::ops::Range<usize>)> {
    if query.is_empty() {
        return Vec::new();
    }
    if match_case {
        let mut out = Vec::new();
        let mut cur_byte = 0usize;
        let mut cur_char = 0usize;
        let q_chars = query.chars().count();
        for (b_start, m) in text.match_indices(query) {
            cur_char += text[cur_byte..b_start].chars().count();
            cur_byte = b_start;
            let b_end = b_start + m.len();
            out.push((b_start..b_end, cur_char..cur_char + q_chars));
        }
        return out;
    }
    if query.is_ascii() {
        let mut out = Vec::new();
        let tb = text.as_bytes();
        let qb = query.as_bytes();
        let qlen = qb.len();
        if qlen > tb.len() {
            return out;
        }
        let mut i = 0usize;
        let mut cur_byte = 0usize;
        let mut cur_char = 0usize;
        while i + qlen <= tb.len() {
            if tb[i..i + qlen].eq_ignore_ascii_case(qb) {
                cur_char += text[cur_byte..i].chars().count();
                cur_byte = i;
                out.push((i..i + qlen, cur_char..cur_char + qlen));
                i += qlen;
            } else {
                i += 1;
            }
        }
        return out;
    }
    let q_lower: Vec<char> = query.to_lowercase().chars().collect();
    if q_lower.is_empty() {
        return Vec::new();
    }
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let text_len = text.len();
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < chars.len() {
        let mut qi = 0usize;
        let mut j = i;
        while j < chars.len() && qi < q_lower.len() {
            let mut ok = true;
            for lc in chars[j].1.to_lowercase() {
                if qi < q_lower.len() && lc == q_lower[qi] {
                    qi += 1;
                } else {
                    ok = false;
                    break;
                }
            }
            if !ok {
                break;
            }
            j += 1;
        }
        if qi == q_lower.len() && j > i {
            let b_start = chars[i].0;
            let b_end = if j < chars.len() { chars[j].0 } else { text_len };
            out.push((b_start..b_end, i..j));
            i = j;
        } else {
            i += 1;
        }
    }
    out
}

/// Replaces all non-overlapping occurrences of `query` with `replacement` in `text`.
/// Returns `(updated_text, replacement_count)`.
pub(crate) fn replace_all_in_text(
    text: &str,
    query: &str,
    replacement: &str,
    match_case: bool,
) -> (String, usize) {
    let matches = find_matches_in_text(text, query, match_case);
    if matches.is_empty() {
        return (text.to_string(), 0);
    }
    let count = matches.len();
    let mut out = String::with_capacity(text.len());
    let mut last = 0usize;
    for (b_range, _) in matches {
        out.push_str(&text[last..b_range.start]);
        out.push_str(replacement);
        last = b_range.end;
    }
    out.push_str(&text[last..]);
    (out, count)
}

/// Toggles `-- ` Luau line comments on the current line or all lines spanned by
/// `sel_start..=sel_end` (character indices). Returns `(new_text, new_lo, new_hi)`.
fn toggle_comment_lines(text: &str, sel_start: usize, sel_end: usize) -> (String, usize, usize) {
    let total_chars = text.chars().count();
    let lo = sel_start.min(sel_end).min(total_chars);
    let hi = sel_start.max(sel_end).min(total_chars);

    let lines: Vec<&str> = text.split('\n').collect();
    let mut line_starts: Vec<usize> = Vec::with_capacity(lines.len());
    let mut acc = 0usize;
    for l in &lines {
        line_starts.push(acc);
        acc += l.chars().count() + 1;
    }

    let find_line = |ci: usize| -> usize {
        match line_starts.binary_search(&ci) {
            Ok(idx) => idx,
            Err(idx) => idx.saturating_sub(1),
        }
    };

    let start_line = find_line(lo);
    let mut end_line = find_line(hi);
    if hi > lo && end_line > start_line && hi == line_starts[end_line] {
        end_line -= 1;
    }

    let single_line = start_line == end_line;
    let has_non_empty = (start_line..=end_line).any(|i| !lines[i].trim().is_empty());

    let all_commented = (start_line..=end_line)
        .filter(|&i| !has_non_empty || !lines[i].trim().is_empty())
        .all(|i| lines[i].trim_start().starts_with("--"));

    let min_indent: usize = if !all_commented && has_non_empty {
        (start_line..=end_line)
            .filter(|&i| !lines[i].trim().is_empty())
            .map(|i| lines[i].bytes().take_while(|&b| b == b' ' || b == b'\t').count())
            .min()
            .unwrap_or(0)
    } else {
        0
    };

    let mut new_lines: Vec<String> = Vec::with_capacity(lines.len());
    let mut edits: Vec<(usize, isize)> = Vec::with_capacity(lines.len());

    for (i, &line) in lines.iter().enumerate() {
        if i < start_line || i > end_line {
            new_lines.push(line.to_string());
            edits.push((0, 0));
            continue;
        }
        if all_commented {
            let indent = line.bytes().take_while(|&b| b == b' ' || b == b'\t').count();
            let rest = &line[indent..];
            if let Some(after) = rest.strip_prefix("-- ") {
                new_lines.push(format!("{}{}", &line[..indent], after));
                edits.push((indent, -3));
            } else if let Some(after) = rest.strip_prefix("--") {
                new_lines.push(format!("{}{}", &line[..indent], after));
                edits.push((indent, -2));
            } else {
                new_lines.push(line.to_string());
                edits.push((0, 0));
            }
        } else if single_line || !line.trim().is_empty() {
            let col = min_indent.min(line.len());
            let mut s = String::with_capacity(line.len() + 3);
            s.push_str(&line[..col]);
            s.push_str("-- ");
            s.push_str(&line[col..]);
            new_lines.push(s);
            edits.push((col, 3));
        } else {
            new_lines.push(line.to_string());
            edits.push((0, 0));
        }
    }

    let new_text = new_lines.join("\n");
    let new_total = new_text.chars().count();

    let map_pos = |pos: usize| -> usize {
        let ln = find_line(pos);
        let delta_before: isize = edits[..ln].iter().map(|&(_, d)| d).sum();
        let (edit_col, line_delta) = edits[ln];
        let col = pos.saturating_sub(line_starts[ln]);
        let line_adj = if line_delta > 0 {
            if col >= edit_col { line_delta } else { 0 }
        } else if line_delta < 0 {
            let removed = (-line_delta) as usize;
            if col >= edit_col + removed {
                line_delta
            } else if col > edit_col {
                -((col - edit_col) as isize)
            } else {
                0
            }
        } else {
            0
        };
        let mapped = (pos as isize + delta_before + line_adj).max(0) as usize;
        mapped.min(new_total)
    };

    let new_lo = map_pos(lo);
    let new_hi = map_pos(hi);
    (new_text, new_lo, new_hi)
}

/// 1-based line number of `byte_idx` in `text`.
fn line_of_byte(text: &str, byte_idx: usize) -> usize {
    let end = byte_idx.min(text.len());
    text[..end].bytes().filter(|&b| b == b'\n').count() + 1
}

/// A highlighted layout job; the error line gets a red wavy-looking underline.
pub fn highlight(src: &str, error_line: Option<usize>, font: FontId) -> LayoutJob {
    highlight_with_matches(src, error_line, font, &[], None)
}

fn highlight_with_matches(
    src: &str,
    error_line: Option<usize>,
    font: FontId,
    matches: &[std::ops::Range<usize>],
    active_match: Option<usize>,
) -> LayoutJob {
    let mut job = LayoutJob::default();
    let err = error_line.and_then(|l| line_range(src, l));
    // Studio Settings > Script Editor > Theme (with automatic light-theme legibility when at schema defaults).
    let pal = crate::studio_ui::theme::current();
    let sc = crate::studio_settings::script_colors();
    let default_dark_bg = Color32::from_rgb(32, 34, 39);
    let default_dark_text = Color32::from_rgb(188, 190, 200);
    let use_light_syntax = pal.is_light && sc.background == default_dark_bg && sc.text == default_dark_text;
    let mut m_cursor = 0usize;
    for (range, tok) in tokenize(src) {
        let color = if use_light_syntax {
            match tok {
                Tok::Plain => pal.text,
                Tok::Keyword => Color32::from_rgb(180, 45, 110),
                Tok::Global => pal.accent,
                Tok::Str => Color32::from_rgb(24, 128, 72),
                Tok::Num => Color32::from_rgb(176, 98, 16),
                Tok::Comment => pal.text_dim,
                Tok::Op => pal.text_muted,
            }
        } else {
            match tok {
                Tok::Plain => sc.text,
                Tok::Keyword => sc.keyword,
                Tok::Global => sc.builtin,
                Tok::Str => sc.string,
                Tok::Num => sc.number,
                Tok::Comment => sc.comment,
                Tok::Op => sc.operator,
            }
        };
        while m_cursor < matches.len() && matches[m_cursor].end <= range.start {
            m_cursor += 1;
        }
        // Split the token where it crosses into / out of the error line or find matches.
        let mut cuts = vec![range.start, range.end];
        if let Some(e) = &err {
            for p in [e.start, e.end] {
                if p > range.start && p < range.end {
                    cuts.push(p);
                }
            }
        }
        let mut mi = m_cursor;
        while mi < matches.len() && matches[mi].start < range.end {
            let m = &matches[mi];
            for p in [m.start, m.end] {
                if p > range.start && p < range.end {
                    cuts.push(p);
                }
            }
            mi += 1;
        }
        cuts.sort_unstable();
        cuts.dedup();
        for w in cuts.windows(2) {
            let (a, z) = (w[0], w[1]);
            if a == z {
                continue;
            }
            let on_err = err
                .as_ref()
                .is_some_and(|e| a >= e.start && z <= e.end && e.start != e.end);
            let mut match_bg: Option<Color32> = None;
            let mut mj = m_cursor;
            while mj < matches.len() && matches[mj].start < z {
                let m = &matches[mj];
                if a >= m.start && z <= m.end && m.start != m.end {
                    match_bg = Some(if active_match == Some(mj) {
                        Color32::from_rgba_unmultiplied(
                            pal.warning.r(),
                            pal.warning.g(),
                            pal.warning.b(),
                            if pal.is_light { 135 } else { 115 },
                        )
                    } else {
                        Color32::from_rgba_unmultiplied(
                            pal.warning.r(),
                            pal.warning.g(),
                            pal.warning.b(),
                            if pal.is_light { 70 } else { 55 },
                        )
                    });
                    break;
                }
                mj += 1;
            }
            let background = match_bg.unwrap_or_else(|| {
                if on_err {
                    pal.danger.linear_multiply(0.14)
                } else {
                    Color32::TRANSPARENT
                }
            });
            let fmt = TextFormat {
                font_id: font.clone(),
                color,
                italics: tok == Tok::Comment,
                underline: if on_err {
                    Stroke::new(1.5, pal.danger)
                } else {
                    Stroke::NONE
                },
                background,
                ..Default::default()
            };
            job.append(&src[a..z], 0.0, fmt);
        }
    }
    job
}

// ------------------------------------------------------------------ state structs

#[derive(Default)]
struct AutocompleteState {
    open: bool,
    items: Vec<AcItem>,
    selected: usize,
    replace_start: usize,
    /// Cursor index at which the popup was opened/updated.
    cursor: usize,
    /// Screen position for the popup anchor (bottom-left and top-left of caret).
    caret_bottom: Option<egui::Pos2>,
    caret_top: Option<egui::Pos2>,
}

#[derive(Default, Clone)]
struct FindReplaceState {
    open: bool,
    show_replace: bool,
    query: String,
    replace: String,
    match_case: bool,
    active_match: usize,
    focus_find: bool,
    focus_replace: bool,
}

fn find_disclosure(ui: &mut egui::Ui, find: &mut FindReplaceState) {
    let arrow = if find.show_replace { "▾" } else { "▸" };
    if ui
        .add(egui::Button::new(arrow).corner_radius(egui::CornerRadius::same(8)).min_size(egui::vec2(28.0, 30.0)))
        .on_hover_text("Toggle Replace (Ctrl+H)")
        .clicked()
    {
        find.show_replace = !find.show_replace;
        if find.show_replace {
            find.focus_replace = true;
        }
    }
}

/// Conservative height budget of the Find/Replace card at `width`, mirroring
/// the row split in `contents` below and including frame padding + row gaps.
fn find_card_budget(ui: &egui::Ui, find: &FindReplaceState, width: f32) -> f32 {
    let compact = width < 600.0;
    let inline_nav = !compact || width >= 360.0;
    let mut rows = 1 + usize::from(compact && !inline_nav);
    if find.show_replace {
        rows += 1 + usize::from(width < 340.0);
    }
    let row_h = ui.spacing().interact_size.y.max(32.0);
    rows as f32 * row_h + rows.saturating_sub(1) as f32 * 4.0 + 10.0
}

/// In short landscape the central leaf can be shorter than toolbar + Find/
/// Replace + one code row. When the Studio dock already reserves a lower lane
/// (usually Output), park the card there as a foreground sheet anchored by its
/// bottom edge so egui grows it upwards from its measured size and no code row
/// is covered. `run.rs` uses the same predicate to yield that lane to Find.
pub(crate) fn find_short_sheet_anchor(
    ui: &egui::Ui,
    find: &FindReplaceState,
    short_docked: bool,
) -> Option<egui::Pos2> {
    if !short_docked || !find.open {
        return None;
    }
    let dock = ui.available_rect_before_wrap();
    let budget = find_card_budget(ui, find, dock.width());
    // Inline mode must still leave 28 pt of code plus inter-card spacing.
    if ui.available_height() >= budget + 36.0 {
        return None;
    }
    let screen = ui.ctx().content_rect();
    let lane = screen.bottom() - dock.bottom() - 8.0;
    if lane < 56.0 || budget > lane {
        return None;
    }
    Some(egui::pos2(dock.left(), screen.bottom() - 4.0))
}

/// `(query changed, Enter navigation, Escape)`.
fn find_query_edit(ui: &mut egui::Ui, find: &mut FindReplaceState, id: egui::Id, width: f32) -> (egui::Rect, bool, Option<isize>, bool) {
    let mut changed = false;
    let mut jump = None;
    let mut escape = false;
    let response = ui.add(
        egui::TextEdit::singleline(&mut find.query)
            .id(id)
            .hint_text("Find…")
            .desired_width(width.max(96.0)),
    );
    if find.focus_find {
        ui.ctx().memory_mut(|m| m.request_focus(id));
        find.focus_find = false;
    }
    if response.changed() {
        changed = true;
    }
    if response.lost_focus() {
        let (enter, shift, esc) = ui.input(|i| {
            (i.key_pressed(egui::Key::Enter), i.modifiers.shift, i.key_pressed(egui::Key::Escape))
        });
        if esc {
            escape = true;
        } else if enter {
            jump = Some(if shift { -1 } else { 1 });
            ui.ctx().memory_mut(|m| m.request_focus(id));
        }
    }
    (response.rect, changed, jump, escape)
}

/// `(match case changed, previous/next match)`.
fn find_nav_controls(ui: &mut egui::Ui, find: &mut FindReplaceState, match_count: usize) -> (bool, Option<isize>) {
    let pal = crate::studio_ui::theme::current();
    let mut case_changed = false;
    let mut jump = None;
    let mc_btn = if find.match_case {
        egui::Button::new(RichText::new("Aa").small().strong().color(pal.text_on_accent)).fill(pal.accent)
    } else {
        egui::Button::new(RichText::new("Aa").small().color(pal.text)).fill(pal.pill_bg)
    };
    if ui.add(mc_btn.min_size(egui::vec2(32.0, 30.0))).on_hover_text("Match Case").clicked() {
        find.match_case = !find.match_case;
        case_changed = true;
    }
    let count_text = if find.query.is_empty() {
        String::new()
    } else if match_count == 0 {
        "0 of 0".to_string()
    } else {
        format!("{} of {}", find.active_match + 1, match_count)
    };
    if !count_text.is_empty() {
        let color = if match_count == 0 { pal.danger } else { pal.text_dim };
        ui.label(RichText::new(count_text).small().color(color));
    }
    if ui
        .add_enabled(match_count > 0, egui::Button::new("◀").corner_radius(egui::CornerRadius::same(8)).min_size(egui::vec2(30.0, 30.0)))
        .on_hover_text("Previous Match (Shift+Enter)")
        .clicked()
    {
        jump = Some(-1);
    }
    if ui
        .add_enabled(match_count > 0, egui::Button::new("▶").corner_radius(egui::CornerRadius::same(8)).min_size(egui::vec2(30.0, 30.0)))
        .on_hover_text("Next Match (Enter)")
        .clicked()
    {
        jump = Some(1);
    }
    (case_changed, jump)
}

fn find_close_button(ui: &mut egui::Ui) -> bool {
    ui.add(egui::Button::new("✕").corner_radius(egui::CornerRadius::same(8)).min_size(egui::vec2(28.0, 30.0)))
        .on_hover_text("Close (Esc)")
        .clicked()
}

#[derive(Default, Clone)]
struct GotoLineState {
    open: bool,
    input: String,
    focus_input: bool,
}

pub struct ScriptBuf {
    pub text: String,
    last_doc_source: String,
    pub error: Option<(usize, String)>,
    checked: Option<String>,
    edited: Instant,
    /// Plugins' ScriptEditorService analysis results (line, message) and
    /// autocomplete items (label, text) for the text they were made for.
    plugin_diags: Vec<(i64, String)>,
    plugin_checked: Option<String>,
    completions: Vec<(String, String)>,
    /// Built-in + merged Luau autocomplete popup state.
    ac: AutocompleteState,
    /// In-editor Find & Replace bar state.
    find: FindReplaceState,
    /// In-editor Go to Line bar state.
    goto_bar: GotoLineState,
    /// Pending toggle-comment action triggered externally (e.g. from menu bar).
    pending_toggle_comment: bool,
    /// Cached syntax-shaped minimap rows, rebuilt only when text/find changes.
    minimap: MinimapCache,
    /// TextEdit-local history availability cached for this exact source.
    history_text: Option<String>,
    can_undo: bool,
    can_redo: bool,
}

pub struct ScriptTabs {
    pub bufs: HashMap<Ref, ScriptBuf>,
    /// Lines (1-based) to put the cursor on and scroll to once the tab
    /// draws (the profiler's "Open script at line N").
    pub goto: HashMap<Ref, usize>,
    /// Script currently maximized to fill the whole CentralPanel/screen.
    pub maximized: Option<Ref>,
    /// User's chosen orientation while actively editing a script
    /// (`true` = Portrait, `false` = Landscape).
    pub script_portrait: bool,
    /// Last orientation pushed to Android via `sync_orientation`.
    last_applied_portrait: Option<bool>,
    /// Portrait-only helper bar: when true, arrows and center-snap slider hold Shift to select text.
    pub portrait_select_mode: bool,
    /// Portrait-only helper bar: normalized offset in [-1.0, 1.0] for the spring-back cursor slider.
    pub portrait_slider_norm: f32,
    /// Portrait-only helper bar: accumulated fractional cursor steps while sliding.
    pub portrait_slide_accum: f32,
    /// Portrait-only helper bar: screen rect of the slider (registered in direct_drag).
    pub portrait_slider_rect: Option<egui::Rect>,
    /// Portrait-only helper bar: egui events queued for the next frame's raw_input_hook.
    pub portrait_queued_events: Vec<egui::Event>,
    /// True while the user is tapping/holding/dragging anything in the Portrait helper bar
    /// so Android never hides the soft keyboard during a bar button tap.
    pub portrait_bar_keep_kb: bool,
    /// Multi-frame hold counter keeping Gboard & editor focus alive across tap-release frames.
    pub portrait_bar_keep_kb_frames: u8,
    /// The symbol outline panel (right of the editor) is shown.
    pub outline_open: bool,
    /// The minimap strip (right edge of the editor) is shown.
    pub minimap_open: bool,
    /// A vertical scroll offset to force on the editor scroll area next
    /// frame (set by minimap click / drag).
    pub minimap_jump: Option<f32>,
    /// Isolated Run script / selection worker and its inline Console.
    pub(super) run: ScriptRunState,
    /// Docked ↔ fullscreen frame travel (not persisted).
    pub(super) fullscreen: FullscreenState,
}

impl Default for ScriptTabs {
    fn default() -> Self {
        Self {
            bufs: HashMap::new(),
            goto: HashMap::new(),
            maximized: None,
            script_portrait: false,
            last_applied_portrait: None,
            portrait_select_mode: false,
            portrait_slider_norm: 0.0,
            portrait_slide_accum: 0.0,
            portrait_slider_rect: None,
            portrait_queued_events: Vec::new(),
            portrait_bar_keep_kb: false,
            portrait_bar_keep_kb_frames: 0,
            outline_open: false,
            minimap_open: true,
            minimap_jump: None,
            run: ScriptRunState::default(),
            fullscreen: FullscreenState::default(),
        }
    }
}

impl ScriptTabs {
    /// Opens the in-editor Find bar for script `r`.
    pub fn open_find(&mut self, r: Ref) {
        if let Some(buf) = self.bufs.get_mut(&r) {
            buf.find.open = true;
            buf.find.show_replace = false;
            buf.find.focus_find = true;
            buf.goto_bar.open = false;
        }
    }

    /// Opens the in-editor Find & Replace bar for script `r`.
    pub fn open_replace(&mut self, r: Ref) {
        if let Some(buf) = self.bufs.get_mut(&r) {
            buf.find.open = true;
            buf.find.show_replace = true;
            if buf.find.query.is_empty() {
                buf.find.focus_find = true;
            } else {
                buf.find.focus_replace = true;
            }
            buf.goto_bar.open = false;
        }
    }

    /// Opens the in-editor Go to Line bar for script `r`.
    pub fn open_goto_line(&mut self, r: Ref) {
        if let Some(buf) = self.bufs.get_mut(&r) {
            buf.goto_bar.open = true;
            buf.goto_bar.input.clear();
            buf.goto_bar.focus_input = true;
        }
    }

    /// Queues a Toggle Comment action on the current line / selection for script `r`.
    pub fn toggle_comment(&mut self, r: Ref) {
        if let Some(buf) = self.bufs.get_mut(&r) {
            buf.pending_toggle_comment = true;
        }
    }
}

fn apply_android_orientation(portrait: bool) {
    #[cfg(target_os = "android")]
    crate::android::orientation::set_portrait(portrait);
    #[cfg(not(target_os = "android"))]
    let _ = portrait;
}

impl Editor {
    /// Returns `true` when a Script Editor tab is currently maximized to
    /// fullscreen (and not suppressed by an active Playtest).
    pub fn is_script_maximized(&self) -> bool {
        self.maximized_script().is_some()
    }

    /// Returns the maximized script `Ref` if fullscreen Script Editor mode is
    /// active and the script still exists in the current DataModel.
    pub fn maximized_script(&self) -> Option<Ref> {
        if self.game.play.is_some() {
            return None;
        }
        self.scripts
            .maximized
            .filter(|&r| self.game.doc.dom.get_by_ref(r).is_some())
    }

    /// Explicitly sets or clears fullscreen Script Editor mode.
    pub fn set_script_maximized(&mut self, script: Option<Ref>) {
        self.cancel_script_fullscreen_transition();
        self.scripts.maximized = script;
    }

    /// Renders the floating status card inside both docked and fullscreen
    /// layouts. Safe-area space is reserved by the root app on Android.
    pub fn script_status_bar_ui(
        &mut self,
        ui: &mut egui::Ui,
        r: Ref,
        editor_id: egui::Id,
        _class: &str,
        pal: &crate::studio_ui::theme::ThemePalette,
    ) {
        self.status_bar_ui(ui, r, editor_id, pal, self.maximized_script() == Some(r));
    }

    /// Returns whether the user prefers Portrait orientation while scripting.
    pub fn is_script_portrait(&self) -> bool {
        self.scripts.script_portrait
    }

    /// Updates the desired Script Editor orientation preference.
    pub fn set_script_portrait(&mut self, portrait: bool) {
        self.scripts.script_portrait = portrait;
    }

    /// Synchronizes Android screen orientation with Script Editor activity:
    /// automatically locks back to Landscape (`set_portrait(false)`) whenever
    /// the user is NOT actively in the Script Editor (e.g. switches to the 3D
    /// viewport, closes/minimizes the script tab, or starts Playtest), and
    /// restores the user's chosen orientation when actively scripting.
    pub fn sync_orientation(&mut self, script_editor_active: bool) {
        let want_portrait =
            script_editor_active && self.game.play.is_none() && self.scripts.script_portrait;
        if self.scripts.last_applied_portrait != Some(want_portrait) {
            self.scripts.last_applied_portrait = Some(want_portrait);
            apply_android_orientation(want_portrait);
        }
    }

    /// Returns the currently active script tab's `Ref` if one is open and
    /// present in the current DataModel.
    pub fn active_script_tab(&self) -> Option<Ref> {
        self.maximized_script()
            .or_else(crate::plugin_host::script_docs::active)
            .filter(|&r| self.game.doc.dom.get_by_ref(r).is_some())
    }

    fn ensure_script_buf(&mut self, r: Ref) {
        if self.scripts.bufs.contains_key(&r) {
            return;
        }
        let source = match self.game.doc.prop(r, "Source") {
            Some(Variant::String(s)) => s,
            _ => String::new(),
        };
        self.scripts.bufs.insert(
            r,
            ScriptBuf {
                text: source.clone(),
                last_doc_source: source,
                error: None,
                checked: None,
                edited: Instant::now(),
                plugin_diags: Vec::new(),
                plugin_checked: None,
                completions: Vec::new(),
                ac: AutocompleteState::default(),
                find: FindReplaceState::default(),
                goto_bar: GotoLineState::default(),
                pending_toggle_comment: false,
            minimap: MinimapCache::default(),
            history_text: None,
            can_undo: false,
            can_redo: false,
            },
        );
    }

    /// Opens the in-editor Find bar for the active script tab.
    pub fn open_find(&mut self) {
        if let Some(r) = self.active_script_tab() {
            self.ensure_script_buf(r);
            self.scripts.open_find(r);
        }
    }

    /// Opens the in-editor Find & Replace bar for the active script tab.
    pub fn open_replace(&mut self) {
        if let Some(r) = self.active_script_tab() {
            self.ensure_script_buf(r);
            self.scripts.open_replace(r);
        }
    }

    /// Opens the in-editor Go to Line bar for the active script tab.
    pub fn open_goto_line(&mut self) {
        if let Some(r) = self.active_script_tab() {
            self.ensure_script_buf(r);
            self.scripts.open_goto_line(r);
        }
    }

    /// Toggles `-- ` comments on the active script tab's current line or selection.
    pub fn toggle_comment(&mut self, ctx: &egui::Context) {
        if let Some(r) = self.active_script_tab() {
            self.ensure_script_buf(r);
            self.scripts.toggle_comment(r);
            ctx.request_repaint();
        }
    }

    pub fn script_title(&self, r: Ref) -> String {
        match self.game.doc.dom.get_by_ref(r) {
            Some(i) => i.name.clone(),
            None => "Script".to_string(),
        }
    }

    pub fn script_tab_ui(&mut self, ui: &mut egui::Ui, r: Ref) {
        let docked_rect = ui.max_rect();
        self.note_docked_script_rect(r, docked_rect);
        if self.is_script_travelling(r) {
            self.ensure_script_buf(r);
            let pal = crate::studio_ui::theme::current();
            ui.painter().rect_filled(docked_rect, 0.0, pal.canvas);
            ui.allocate_rect(docked_rect, egui::Sense::hover());
            return;
        }
        self.script_tab_ui_with_chrome(ui, r, ScriptChrome::Docked);
    }

    pub(super) fn script_tab_ui_with_chrome(&mut self, ui: &mut egui::Ui, r: Ref, chrome: ScriptChrome) {
        let docked_origin = ui.max_rect();
        self.live_draft_toolbar(ui, r);
        let Some(inst) = self.game.doc.dom.get_by_ref(r) else {
            ui.add_space(12.0);
            let pal = crate::studio_ui::theme::current();
            ui.label(RichText::new("This script is not in the DataModel being shown (it may belong to the edit copy while playing).").color(pal.text_dim));
            return;
        };
        let class = inst.class.to_string();
        let source = match self.game.doc.prop(r, "Source") {
            Some(Variant::String(s)) => s,
            _ => String::new(),
        };
        let full_name = self.full_name(r);
        let editor_id = egui::Id::new(("script_text", r));
        let keep_chrome_focus = chrome_click_keeps_text_focus(ui.ctx(), &self.ui_rects, r, editor_id);
        let follow_live_source = self.live_script_has_draft(r) == Some(false);
        // A tab on screen is an open ScriptEditorService document.
        if !crate::plugin_host::script_docs::is_open(r) {
            crate::plugin_host::script_docs::open(r, None, true);
        }
        let buf = self.scripts.bufs.entry(r).or_insert_with(|| ScriptBuf {
            text: source.clone(),
            last_doc_source: source.clone(),
            error: None,
            checked: None,
            edited: Instant::now(),
            plugin_diags: Vec::new(),
            plugin_checked: None,
            completions: Vec::new(),
            ac: AutocompleteState::default(),
            find: FindReplaceState::default(),
            goto_bar: GotoLineState::default(),
            pending_toggle_comment: false,
            minimap: MinimapCache::default(),
            history_text: None,
            can_undo: false,
            can_redo: false,
        });
        let goto = self.scripts.goto.get(&r).copied();
        let find_id = egui::Id::new(("script_find_input", r));
        let replace_id = egui::Id::new(("script_replace_input", r));
        let goto_id = egui::Id::new(("script_goto_input", r));
        let focused = ui.ctx().memory(|m| m.has_focus(editor_id));
        let any_script_focus = focused
            || ui.ctx().memory(|m| {
                m.has_focus(find_id) || m.has_focus(replace_id) || m.has_focus(goto_id)
            });
        if any_script_focus {
            crate::plugin_host::script_docs::set_active(Some(r));
        }
        // Undo/redo, plugin edit, or Team Create change elsewhere: follow the document,
        // even while focused when the DataModel's Source diverged from our last seen doc source.
        if source != buf.last_doc_source || ((!focused || follow_live_source) && buf.text != source) {
            buf.text = source.clone();
            buf.last_doc_source = source.clone();
            buf.checked = None;
            buf.ac.open = false;
        }
        // Compile check once typing pauses.
        if buf.checked.as_deref() != Some(buf.text.as_str())
            && buf.edited.elapsed() > Duration::from_millis(250)
        {
            buf.error = runtime::check_syntax(&buf.text, &full_name);
            buf.checked = Some(buf.text.clone());
        }
        // Plugins' script analysis callbacks (ScriptEditorService), once
        // typing pauses too.
        let analyze = buf.plugin_checked.as_deref() != Some(buf.text.as_str())
            && buf.edited.elapsed() > Duration::from_millis(250);
        if analyze {
            buf.plugin_checked = Some(buf.text.clone());
            let diags = self
                .plugins
                .with_edit(&mut self.game.doc, |rt| {
                    let lua = &rt.lua;
                    if crate::plugin_host::api::script_editor::has_callbacks(lua).1 {
                        crate::plugin_host::api::script_editor::analyze(lua, r).unwrap_or_default()
                    } else {
                        Vec::new()
                    }
                })
                .unwrap_or_default();
            if let Some(b) = self.scripts.bufs.get_mut(&r) {
                b.plugin_diags = diags;
            }
        }

        let is_maximized = chrome.fullscreen() > 0.5;
        let is_portrait = self.scripts.script_portrait;
        let short_docked = matches!(chrome, ScriptChrome::Docked) && ui.ctx().viewport_rect().height() < 500.0;
        if short_docked {
            ui.spacing_mut().item_spacing.y = 4.0;
        }
        let pal = crate::studio_ui::theme::current();

        // Bottom-up allocation keeps every card inside the available rect,
        // including when Android's IME shrinks the viewport. In short landscape
        // an open Console/Find/Outline owns the auxiliary lane; its header and
        // More > Settings replace the separate status strip so code never
        // collapses to zero rows. Settled fullscreen keeps the full status bar.
        let fold_status = short_docked
            && (self.scripts.run.open
                || self.scripts.outline_open
                || self.scripts.bufs.get(&r).is_some_and(|b| b.find.open));
        if fold_status {
            for key in ["script.status", "script.settings", "script.language"] {
                self.ui_rects.remove(key);
            }
        } else {
            self.status_bar_ui(ui, r, editor_id, &pal, is_maximized);
        }
        self.script_console_ui(ui, r, &pal, is_maximized, short_docked);
        let chrome_action = self.script_editor_chrome(ui, r, editor_id, &class, &full_name, chrome);
        if chrome_action.close_find {
            self.scripts.bufs.get_mut(&r).is_some_and(|b| {
                b.find.open = false;
                true
            });
        }
        match chrome_action.find {
            Some(true) => self.scripts.open_replace(r),
            Some(false) => self.scripts.open_find(r),
            None => {}
        }
        if chrome_action.reload {
            if let Some(b) = self.scripts.bufs.get_mut(&r) {
                b.text = source.clone();
                b.last_doc_source = source.clone();
                b.error = None;
                b.checked = None;
                b.ac.open = false;
                b.history_text = None;
            }
            if let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), editor_id) {
                state.set_undoer(Default::default());
                state.store(ui.ctx(), editor_id);
            }
        }

        let Some(buf) = self.scripts.bufs.get_mut(&r) else { return };
        if chrome_action.find.is_some() {
            if let Some(cr) = egui::TextEdit::load_state(ui.ctx(), editor_id).and_then(|st| st.cursor.char_range()) {
                if !cr.is_empty() {
                    let [lo, hi] = cr.sorted_cursors();
                    let chars: Vec<char> = buf.text.chars().collect();
                    let selected: String = chars[lo.index.0.min(chars.len())..hi.index.0.min(chars.len())].iter().collect();
                    if !selected.is_empty() && !selected.contains('\n') {
                        buf.find.query = selected;
                        buf.find.active_match = 0;
                    }
                }
            }
        }

        // Symbol Outline (right column): declarations in the open script,
        // click a row to jump. It shrinks with narrow docked/portrait layouts.
        let minimap_visible = self.scripts.minimap_open && ui.available_width() >= 500.0;
        let want_symbols = self.scripts.outline_open || minimap_visible;
        let symbols = if want_symbols { scan_symbols(&buf.text) } else { Vec::new() };
        let mut outline_jump: Option<usize> = None;
        let mut close_outline = false;
        if self.scripts.outline_open {
            let narrow_outline = ui.available_width() < 560.0;
            let outline_side_panel = if narrow_outline {
                let h = if short_docked {
                    (ui.available_height() * 0.30).clamp(64.0, 104.0)
                } else {
                    (ui.available_height() * 0.30).clamp(104.0, 168.0)
                };
                egui::Panel::top(egui::Id::new(("script_outline", r))).exact_size(h)
            } else {
                let outline_w = (ui.available_width() * 0.36).clamp(164.0, 230.0);
                egui::Panel::right(egui::Id::new(("script_outline", r))).exact_size(outline_w)
            };
            outline_side_panel
                .frame(
                    egui::Frame::new()
                        .fill(pal.chrome)
                        .stroke(Stroke::new(1.0, pal.border_subtle))
                        .corner_radius(egui::CornerRadius::same(14))
                        .inner_margin(egui::Margin::same(8)),
                )
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 6.0;
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 5.0;
                        let ic = ui.allocate_exact_size(Vec2::new(16.0, 16.0), egui::Sense::hover()).0;
                        crate::plush::paint(ui.painter(), ic, "list-tree", pal.accent);
                        ui.label(RichText::new("Outline").size(11.0).strong().color(pal.text));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let x = ui
                                .add(egui::Button::new(RichText::new("×").size(14.0).color(pal.text_dim)).frame(false).min_size(egui::vec2(28.0, 28.0)))
                                .on_hover_text("Hide outline");
                            if x.clicked() {
                                close_outline = true;
                            }
                        });
                    });
                    ui.separator();
                    outline_panel(ui, &symbols, &pal, &mut outline_jump);
                });
        }

        if !buf.plugin_diags.is_empty() {
            let all = buf.plugin_diags.iter().map(|(line, msg)| format!("Line {line}: {msg}")).collect::<Vec<_>>().join("\n");
            egui::Frame::new()
                .fill(pal.danger.gamma_multiply(0.07))
                .corner_radius(egui::CornerRadius::same(10))
                .inner_margin(egui::Margin::symmetric(9, 5))
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        for (line, msg) in buf.plugin_diags.iter().take(2) {
                            ui.label(RichText::new(format!("⚠ {line}: {msg}")).small().color(pal.danger));
                        }
                        if buf.plugin_diags.len() > 2 {
                            ui.label(RichText::new(format!("+{} more", buf.plugin_diags.len() - 2)).small().color(pal.text_muted))
                                .on_hover_text(all);
                        }
                    });
                });
            ui.add_space(4.0);
        }
        ui.add_space(if short_docked { 2.0 } else { 5.0 });

        let mut changed = false;
        let mut doc_undo_label: Option<&'static str> = None;
        if let Some(history) = chrome_action.history {
            if apply_history(ui.ctx(), editor_id, buf, history) {
                changed = true;
                doc_undo_label = Some(match history {
                    HistoryAction::Undo => "Undo script edit",
                    HistoryAction::Redo => "Redo script edit",
                });
            }
        }
        if chrome_action.format {
            let formatted = crate::studio_actions::format_luau_source(&buf.text, &editor_indent_unit());
            if formatted != buf.text {
                if let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), editor_id) {
                    let range = state.cursor.char_range().unwrap_or_else(|| egui::text::CCursorRange::one(egui::text::CCursor::new(0)));
                    let mut undoer = state.undoer();
                    undoer.add_undo(&(range, buf.text.clone()));
                    state.set_undoer(undoer);
                    state.store(ui.ctx(), editor_id);
                }
                buf.text = formatted;
                buf.edited = Instant::now();
                buf.checked = None;
                buf.ac.open = false;
                buf.history_text = None;
                changed = true;
                doc_undo_label = Some("Format Document");
            }
        }
        let mut goto = goto;
        let mut scroll_to_line: Option<usize> = goto;
        if outline_jump.is_some() && scroll_to_line.is_none() {
            scroll_to_line = outline_jump;
        }
        if close_outline {
            self.scripts.outline_open = false;
        }
        let mut select_char_range: Option<(usize, usize)> = None;
        let mut do_toggle_comment = std::mem::take(&mut buf.pending_toggle_comment);
        let mut keyboard_run: Option<run::RunRequest> = None;

        // In-editor keyboard shortcuts (Ctrl+F, Ctrl+H, Ctrl+G, Ctrl+/, Esc).
        if any_script_focus || is_maximized {
            let sc_find = egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::F);
            let sc_replace = egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::H);
            let sc_goto = egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::G);
            let sc_comment = egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::Slash);
            let sc_run_script = egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::Enter);
            let sc_run_selection = egui::KeyboardShortcut::new(egui::Modifiers::COMMAND.plus(egui::Modifiers::SHIFT), egui::Key::Enter);

            let prefill_selection = |ctx: &egui::Context, buf: &mut ScriptBuf| {
                if let Some(st) = egui::TextEdit::load_state(ctx, editor_id) {
                    if let Some(cr) = st.cursor.char_range() {
                        if !cr.is_empty() {
                            let [lo, hi] = cr.sorted_cursors();
                            let chars: Vec<char> = buf.text.chars().collect();
                            let a = lo.index.0.min(chars.len());
                            let b = hi.index.0.min(chars.len());
                            let sel: String = chars[a..b].iter().collect();
                            if !sel.is_empty() && !sel.contains('\n') {
                                buf.find.query = sel;
                                buf.find.active_match = 0;
                            }
                        }
                    }
                }
            };

            if ui.input_mut(|i| i.consume_shortcut(&sc_find)) {
                prefill_selection(ui.ctx(), buf);
                buf.find.open = true;
                buf.find.show_replace = false;
                buf.find.focus_find = true;
                buf.goto_bar.open = false;
                buf.ac.open = false;
            } else if ui.input_mut(|i| i.consume_shortcut(&sc_replace)) {
                prefill_selection(ui.ctx(), buf);
                buf.find.open = true;
                buf.find.show_replace = true;
                if buf.find.query.is_empty() {
                    buf.find.focus_find = true;
                } else {
                    buf.find.focus_replace = true;
                }
                buf.goto_bar.open = false;
                buf.ac.open = false;
            } else if ui.input_mut(|i| i.consume_shortcut(&sc_goto)) {
                buf.goto_bar.open = true;
                buf.goto_bar.input.clear();
                buf.goto_bar.focus_input = true;
                buf.ac.open = false;
            } else if ui.input_mut(|i| i.consume_shortcut(&sc_run_selection)) {
                keyboard_run = Some(run::RunRequest::Selection);
            } else if ui.input_mut(|i| i.consume_shortcut(&sc_run_script)) {
                keyboard_run = Some(run::RunRequest::Script);
            } else if ui.input_mut(|i| i.consume_shortcut(&sc_comment)) {
                do_toggle_comment = true;
            } else if !buf.ac.open
                && (buf.find.open || buf.goto_bar.open)
                && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
            {
                buf.find.open = false;
                buf.goto_bar.open = false;
                ui.ctx().memory_mut(|m| m.request_focus(editor_id));
            }
        }

        // Apply Toggle Comment (`Ctrl+/` or View > Toggle Comment).
        if do_toggle_comment {
            let mut te_state = egui::TextEdit::load_state(ui.ctx(), editor_id).unwrap_or_default();
            let total_chars = buf.text.chars().count();
            let cur_range = te_state
                .cursor
                .char_range()
                .unwrap_or_else(|| egui::text::CCursorRange::one(egui::text::CCursor::new(0)));
            let [lo, hi] = cur_range.sorted_cursors();
            let a = lo.index.0.min(total_chars);
            let b = hi.index.0.min(total_chars);
            let (new_text, new_lo, new_hi) = toggle_comment_lines(&buf.text, a, b);
            if new_text != buf.text {
                let mut u = te_state.undoer();
                u.add_undo(&(cur_range, buf.text.clone()));
                te_state.set_undoer(u);
                buf.text = new_text;
                buf.edited = Instant::now();
                buf.ac.open = false;
                changed = true;
                doc_undo_label = Some("Toggle Comment");
                let new_range = if new_lo == new_hi {
                    egui::text::CCursorRange::one(egui::text::CCursor::new(new_lo))
                } else {
                    egui::text::CCursorRange::two(
                        egui::text::CCursor::new(new_lo),
                        egui::text::CCursor::new(new_hi),
                    )
                };
                te_state.cursor.set_char_range(Some(new_range));
                te_state.store(ui.ctx(), editor_id);
                ui.ctx().memory_mut(|m| m.request_focus(editor_id));
            }
        }

        // Inline Find & Replace bar.
        if buf.find.open {
            let mut matches = find_matches_in_text(&buf.text, &buf.find.query, buf.find.match_case);
            if matches.is_empty() {
                buf.find.active_match = 0;
            } else if buf.find.active_match >= matches.len() {
                buf.find.active_match = 0;
            }

            let mut jump_delta: Option<isize> = None;
            let mut do_replace_one = false;
            let mut do_replace_all = false;
            let mut close_find = false;
            let mut query_changed = false;

            let find_width = ui.available_width();
            let sheet_anchor = find_short_sheet_anchor(ui, &buf.find, short_docked);
            let sheet_size = egui::vec2(find_width, find_card_budget(ui, &buf.find, find_width));
            let margin_y = if sheet_anchor.is_some() { 4 } else { 7 };
            let frame = || {
                egui::Frame::new()
                    .fill(pal.chrome)
                    .stroke(Stroke::new(1.0, pal.border_subtle))
                    .corner_radius(egui::CornerRadius::same(14))
                    .inner_margin(egui::Margin::symmetric(10, margin_y))
            };
            let contents = |ui: &mut egui::Ui| {
                let compact = find_width < 600.0;
                let inline_nav = !compact || find_width >= 360.0;
                let spacing = if compact { 6.0 } else { 8.0 };
                // Below 360 pt, navigation gets its own row. Above it —
                // including a narrow landscape dock — query, case/count,
                // previous/next and Close share one row with a flexible
                // query, keeping Find + Replace to two rows total.
                let query_width = if compact {
                    let nav = if inline_nav { 152.0 } else { 0.0 };
                    let gaps = if inline_nav { 6.0 } else { 2.0 };
                    (find_width - 20.0 - 28.0 - 28.0 - nav - spacing * gaps).max(96.0)
                } else {
                    180.0
                };
                if compact && !inline_nav {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = spacing;
                        find_disclosure(ui, &mut buf.find);
                        let (query_rect, edited, jump, esc) = find_query_edit(ui, &mut buf.find, find_id, query_width);
                        self.ui_rects.insert("script.find.query".into(), query_rect);
                        query_changed |= edited;
                        if jump.is_some() { jump_delta = jump; }
                        close_find |= esc || find_close_button(ui);
                    });
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = spacing;
                        let (case, jump) = find_nav_controls(ui, &mut buf.find, matches.len());
                        query_changed |= case;
                        if jump.is_some() { jump_delta = jump; }
                    });
                } else {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = spacing;
                        find_disclosure(ui, &mut buf.find);
                        let (query_rect, edited, jump, esc) = find_query_edit(ui, &mut buf.find, find_id, query_width);
                        self.ui_rects.insert("script.find.query".into(), query_rect);
                        query_changed |= edited;
                        if jump.is_some() { jump_delta = jump; }
                        close_find |= esc;
                        let (case, jump) = find_nav_controls(ui, &mut buf.find, matches.len());
                        query_changed |= case;
                        if jump.is_some() { jump_delta = jump; }
                        close_find |= find_close_button(ui);
                    });
                }

                if buf.find.show_replace {
                    ui.add_space(4.0);
                    let replace_compact = find_width < 560.0;
                    let replace_width = 180.0;
                    let mut replace_row = |ui: &mut egui::Ui, with_buttons: bool| {
                        ui.spacing_mut().item_spacing.x = spacing;
                        let row_width = ui.available_width();
                        let indent = if replace_compact { 28.0 } else { 22.0 };
                        ui.add_space(indent);
                        let width = if replace_compact {
                            let buttons = if with_buttons { 64.0 + 78.0 + spacing * 2.0 } else { 0.0 };
                            (row_width - indent - spacing - buttons).max(96.0)
                        } else {
                            replace_width
                        };
                        let repl_resp = ui.add(
                            egui::TextEdit::singleline(&mut buf.find.replace)
                                .id(replace_id)
                                .hint_text("Replace with…")
                                .desired_width(width),
                        );
                        self.ui_rects.insert("script.find.replace".into(), repl_resp.rect);
                        if buf.find.focus_replace {
                            ui.ctx().memory_mut(|m| m.request_focus(replace_id));
                            buf.find.focus_replace = false;
                        }
                        if repl_resp.lost_focus() {
                            let (enter, esc) = ui.input(|i| {
                                (i.key_pressed(egui::Key::Enter), i.key_pressed(egui::Key::Escape))
                            });
                            if esc {
                                close_find = true;
                            } else if enter && !matches.is_empty() {
                                do_replace_one = true;
                                ui.ctx().memory_mut(|m| m.request_focus(replace_id));
                            }
                        }
                        if with_buttons {
                            if ui
                                .add_enabled(!matches.is_empty(), egui::Button::new("Replace").small().min_size(egui::vec2(64.0, 30.0)))
                                .on_hover_text("Replace current match")
                                .clicked()
                            {
                                do_replace_one = true;
                            }
                            if ui
                                .add_enabled(!matches.is_empty(), egui::Button::new("Replace All").small().min_size(egui::vec2(78.0, 30.0)))
                                .on_hover_text("Replace all matches in this script")
                                .clicked()
                            {
                                do_replace_all = true;
                            }
                        }
                    };
                    if replace_compact && find_width < 340.0 {
                        ui.horizontal(|ui| replace_row(ui, false));
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = spacing;
                            ui.add_space(28.0);
                            if ui
                                .add_enabled(!matches.is_empty(), egui::Button::new("Replace").small().min_size(egui::vec2(72.0, 30.0)))
                                .on_hover_text("Replace current match")
                                .clicked()
                            {
                                do_replace_one = true;
                            }
                            if ui
                                .add_enabled(!matches.is_empty(), egui::Button::new("Replace All").small().min_size(egui::vec2(86.0, 30.0)))
                                .on_hover_text("Replace all matches in this script")
                                .clicked()
                            {
                                do_replace_all = true;
                            }
                        });
                    } else {
                        ui.horizontal(|ui| replace_row(ui, true));
                    }
                }
            };
            if let Some(anchor) = sheet_anchor {
                // Short landscape: the dock body cannot hold toolbar + Find/
                // Replace + code. Anchor the card to the bottom of the lower
                // dock lane so egui grows it upwards from its measured size,
                // keeping every code row visible above it.
                // `Area::anchor` aligns within `content_rect` and *ignores*
                // `fixed_pos`: express the dock's bottom-left lane corner as
                // an offset from that rect's own bottom-left corner.
                let screen = ui.ctx().content_rect();
                let offset = egui::vec2(anchor.x - screen.left(), anchor.y - screen.bottom());
                let card = egui::Area::new(egui::Id::new(("script_find_sheet", r)))
                    .order(egui::Order::Foreground)
                    .default_size(sheet_size)
                    .anchor(egui::Align2::LEFT_BOTTOM, offset)
                    .show(ui.ctx(), |ui| {
                        ui.set_min_width(find_width);
                        ui.set_max_width(find_width);
                        frame().show(ui, contents).response.rect
                    })
                    .inner;
                self.ui_rects.insert("script.find.card".into(), card);
            } else {
                let find_card = frame().show(ui, contents);
                self.ui_rects.insert("script.find.card".into(), find_card.response.rect);
                ui.add_space(if short_docked { 2.0 } else { 5.0 });
            }

            if query_changed {
                matches = find_matches_in_text(&buf.text, &buf.find.query, buf.find.match_case);
                buf.find.active_match = 0;
                if let Some((b_range, c_range)) = matches.first() {
                    scroll_to_line = Some(line_of_byte(&buf.text, b_range.start));
                    select_char_range = Some((c_range.start, c_range.end));
                }
            } else if let Some(delta) = jump_delta {
                if !matches.is_empty() {
                    let len = matches.len() as isize;
                    buf.find.active_match =
                        ((buf.find.active_match as isize + delta).rem_euclid(len)) as usize;
                    if let Some((b_range, c_range)) = matches.get(buf.find.active_match) {
                        scroll_to_line = Some(line_of_byte(&buf.text, b_range.start));
                        select_char_range = Some((c_range.start, c_range.end));
                    }
                }
            }

            if do_replace_one {
                if let Some((b_range, _)) = matches.get(buf.find.active_match).cloned() {
                    let mut te_state = egui::TextEdit::load_state(ui.ctx(), editor_id).unwrap_or_default();
                    let cur_range = te_state
                        .cursor
                        .char_range()
                        .unwrap_or_else(|| egui::text::CCursorRange::one(egui::text::CCursor::new(0)));
                    let mut u = te_state.undoer();
                    u.add_undo(&(cur_range, buf.text.clone()));
                    te_state.set_undoer(u);
                    te_state.store(ui.ctx(), editor_id);

                    let mut updated = String::with_capacity(buf.text.len() + buf.find.replace.len());
                    updated.push_str(&buf.text[..b_range.start]);
                    updated.push_str(&buf.find.replace);
                    updated.push_str(&buf.text[b_range.end..]);
                    buf.text = updated;
                    buf.edited = Instant::now();
                    buf.ac.open = false;
                    changed = true;
                    doc_undo_label = Some("Replace in script");

                    let next_matches = find_matches_in_text(&buf.text, &buf.find.query, buf.find.match_case);
                    if next_matches.is_empty() {
                        buf.find.active_match = 0;
                    } else {
                        buf.find.active_match %= next_matches.len();
                        let (nb, nc) = &next_matches[buf.find.active_match];
                        scroll_to_line = Some(line_of_byte(&buf.text, nb.start));
                        select_char_range = Some((nc.start, nc.end));
                    }
                }
            } else if do_replace_all {
                let (updated, count) = replace_all_in_text(
                    &buf.text,
                    &buf.find.query,
                    &buf.find.replace,
                    buf.find.match_case,
                );
                if count > 0 && updated != buf.text {
                    let mut te_state = egui::TextEdit::load_state(ui.ctx(), editor_id).unwrap_or_default();
                    let cur_range = te_state
                        .cursor
                        .char_range()
                        .unwrap_or_else(|| egui::text::CCursorRange::one(egui::text::CCursor::new(0)));
                    let mut u = te_state.undoer();
                    u.add_undo(&(cur_range, buf.text.clone()));
                    te_state.set_undoer(u);
                    te_state.store(ui.ctx(), editor_id);

                    buf.text = updated;
                    buf.edited = Instant::now();
                    buf.ac.open = false;
                    buf.find.active_match = 0;
                    changed = true;
                    doc_undo_label = Some("Replace All in script");
                }
            }

            if close_find {
                buf.find.open = false;
                ui.ctx().memory_mut(|m| m.request_focus(editor_id));
            }
        }

        // Inline Go to Line bar (`Ctrl+G` or Script > Go to Line).
        if buf.goto_bar.open {
            let total_lines = buf.text.split('\n').count().max(1);
            let mut commit_goto = false;
            let mut close_goto = false;

            egui::Frame::new()
                .fill(pal.bar)
                .stroke(Stroke::new(1.0, pal.border))
                .corner_radius(egui::CornerRadius::same(12))
                .inner_margin(egui::Margin::symmetric(10, 6))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Go to Line").small().strong().color(pal.text_dim));
                        let resp = ui.add(
                            egui::TextEdit::singleline(&mut buf.goto_bar.input)
                                .id(goto_id)
                                .hint_text(format!("1–{total_lines}"))
                                .desired_width(110.0),
                        );
                        if buf.goto_bar.focus_input {
                            ui.ctx().memory_mut(|m| m.request_focus(goto_id));
                            buf.goto_bar.focus_input = false;
                        }
                        if resp.lost_focus() {
                            let (enter, esc) = ui.input(|i| {
                                (i.key_pressed(egui::Key::Enter), i.key_pressed(egui::Key::Escape))
                            });
                            if esc {
                                close_goto = true;
                            } else if enter {
                                commit_goto = true;
                            }
                        }
                        if ui.small_button("Go").clicked() {
                            commit_goto = true;
                        }
                        if ui.small_button("✕").on_hover_text("Close (Esc)").clicked() {
                            close_goto = true;
                        }
                    });
                });

            if commit_goto {
                if let Ok(line_num) = buf.goto_bar.input.trim().parse::<usize>() {
                    let target = line_num.clamp(1, total_lines);
                    goto = Some(target);
                    scroll_to_line = Some(target);
                    buf.goto_bar.open = false;
                }
            } else if close_goto {
                buf.goto_bar.open = false;
                ui.ctx().memory_mut(|m| m.request_focus(editor_id));
            }
            ui.add_space(if short_docked { 2.0 } else { 5.0 });
        }

        // Compute find match byte ranges for syntax highlight background markers.
        let (highlight_matches, highlight_active_match): (Vec<std::ops::Range<usize>>, Option<usize>) =
            if buf.find.open && !buf.find.query.is_empty() {
                let m = find_matches_in_text(&buf.text, &buf.find.query, buf.find.match_case);
                let active = (!m.is_empty()).then_some(buf.find.active_match.min(m.len().saturating_sub(1)));
                (m.into_iter().map(|(br, _)| br).collect(), active)
            } else {
                (Vec::new(), None)
            };

        // Studio Settings > Script Editor autocomplete switches, also exposed
        // in this editor's "Lua" dropdown: with the master off the popup is
        // dead (even Ctrl+Space); with on-type off only a manual popup opens.
        let ac_enabled = crate::studio_settings::flag("Studio", "Enable Autocomplete", true);
        let ac_on_type = crate::studio_settings::flag("Studio", "EnableOnTypeAutocomplete", true);
        if !ac_enabled && buf.ac.open {
            buf.ac.open = false;
            buf.ac.items.clear();
        }

        // Intercept keyboard navigation for the autocomplete popup BEFORE
        // TextEdit consumes Enter/Tab/Arrows/Escape.
        let mut accept_ac_idx: Option<usize> = None;
        if focused && buf.ac.open && !buf.ac.items.is_empty() {
            let count = buf.ac.items.len();
            if ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown)) {
                buf.ac.selected = (buf.ac.selected + 1) % count;
            } else if ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp)) {
                buf.ac.selected = (buf.ac.selected + count - 1) % count;
            } else if ui.input_mut(|i| {
                i.consume_key(egui::Modifiers::NONE, egui::Key::Tab)
                    || i.consume_key(egui::Modifiers::NONE, egui::Key::Enter)
            }) {
                accept_ac_idx = Some(buf.ac.selected.min(count - 1));
            } else if ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
                buf.ac.open = false;
            }
        }

        // Tab / Shift+Tab: indent using Studio's Tab Width and Tabs/Spaces.
        // (egui would insert a literal TAB / only dedent the caret line).
        // Runs after the autocomplete popup has had first claim on Tab.
        let mut do_indent: Option<bool> = None;
        if focused {
            if ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Tab)) {
                do_indent = Some(false);
            } else if ui.input_mut(|i| i.consume_key(egui::Modifiers::SHIFT, egui::Key::Tab)) {
                do_indent = Some(true);
            }
        }
        if let Some(dedent) = do_indent {
            let mut te_state = egui::TextEdit::load_state(ui.ctx(), editor_id).unwrap_or_default();
            let total_chars = buf.text.chars().count();
            let cur_range = te_state
                .cursor
                .char_range()
                .unwrap_or_else(|| egui::text::CCursorRange::one(egui::text::CCursor::new(total_chars)));
            let [lo_c, hi_c] = cur_range.sorted_cursors();
            let (a, b) = (lo_c.index.0.min(total_chars), hi_c.index.0.min(total_chars));
            let indent_unit = editor_indent_unit();
            let (new_text, na, nb) = if a == b && !dedent {
                let mut chars: Vec<char> = buf.text.chars().collect();
                let at = a.min(chars.len());
                let ins: Vec<char> = indent_unit.chars().collect();
                let new_cur = at + ins.len();
                chars.splice(at..at, ins.iter().copied());
                (chars.into_iter().collect(), new_cur, new_cur)
            } else {
                indent_lines_with(&buf.text, a, b, dedent, &indent_unit)
            };
            if new_text != buf.text {
                let mut u = te_state.undoer();
                u.add_undo(&(cur_range, buf.text.clone()));
                te_state.set_undoer(u);
                buf.text = new_text;
                buf.edited = Instant::now();
                buf.ac.open = false;
                changed = true;
                doc_undo_label = Some(if dedent { "Outdent" } else { "Indent" });
                let new_range = if na == nb {
                    egui::text::CCursorRange::one(egui::text::CCursor::new(na))
                } else {
                    egui::text::CCursorRange::two(egui::text::CCursor::new(na), egui::text::CCursor::new(nb))
                };
                te_state.cursor.set_char_range(Some(new_range));
                te_state.store(ui.ctx(), editor_id);
                ui.ctx().memory_mut(|m| m.request_focus(editor_id));
            }
        }

        // Snapshot text and collapsed cursor before TextEdit runs so we can
        // apply auto-closing, smart skip-over, smart backspace, and block close.
        let prev_text = buf.text.clone();
        let prev_cursor = egui::TextEdit::load_state(ui.ctx(), editor_id)
            .and_then(|st| st.cursor.char_range())
            .and_then(|cr| {
                let (a, b) = (cr.primary.index.0, cr.secondary.index.0);
                (a == b).then_some(a)
            });

        // Studio Settings > Script Editor > Font (size), Background Color,
        // Text Wrapping.
        let font = FontId::monospace(crate::studio_settings::font_px("Studio", "Font"));
        let row_h = ui.fonts_mut(|f| f.row_height(&font));
        // The editor column owns the rest of the panel below this point:
        // hand that height down so the gutter and the TextEdit fill it
        // (a tap anywhere places the caret; the gutter stripe runs full
        // height, like Roblox Studio).
        let fill_h = ui.available_height();
        let wrap = crate::studio_settings::flag("Studio", "Text Wrapping", false);
        let settings_bg = crate::studio_settings::script_colors().background;
        // Fall back to the active ThemePalette's `script_bg` unless the user explicitly customized Studio Script Editor Background Color.
        let bg = if settings_bg == Color32::from_rgb(32, 34, 39) {
            pal.script_bg
        } else {
            settings_bg
        };
        let error_line = buf.error.as_ref().map(|e| e.0);
        let mut caret_pos: Option<(egui::Pos2, egui::Pos2)> = None;
        let mut post_edit_cursor: Option<usize> = None;

        // Portrait-only horizontally scrollable helper bar docked directly at the
        // bottom of the Script Editor (sits right above the soft keyboard when open,
        // never clipped by content_rect, and strictly hidden in Landscape).
        let screen_rect = ui.ctx().viewport_rect();
        let show_portrait_bar = cfg!(target_os = "android") && screen_rect.height() > screen_rect.width();
        let mut bar_select_mode = self.scripts.portrait_select_mode;
        let mut bar_slider_norm = self.scripts.portrait_slider_norm;
        let mut bar_slide_accum = self.scripts.portrait_slide_accum;
        let mut bar_slider_rect: Option<egui::Rect> = None;
        let bar_events: Vec<egui::Event> = Vec::new();
        let mut bar_acted = false;
        let mut bar_keep_kb = false;

        if show_portrait_bar {
            let mut te_state = egui::TextEdit::load_state(ui.ctx(), editor_id).unwrap_or_default();
            let total_chars = buf.text.chars().count();
            let mut cur_range = te_state
                .cursor
                .char_range()
                .unwrap_or_else(|| egui::text::CCursorRange::one(egui::text::CCursor::new(total_chars)));
            let has_selection = !cur_range.is_empty();
            let dt = ui.ctx().input(|i| i.stable_dt).clamp(0.001, 0.1);
            let mut cursor_dirty = false;

            let move_vertical = |text: &str, idx: usize, delta_lines: isize| -> usize {
                let chars: Vec<char> = text.chars().collect();
                let idx = idx.min(chars.len());
                let mut line_starts = vec![0usize];
                for (i, &c) in chars.iter().enumerate() {
                    if c == '\n' {
                        line_starts.push(i + 1);
                    }
                }
                let line = match line_starts.binary_search(&idx) {
                    Ok(i) => i,
                    Err(i) => i.saturating_sub(1),
                };
                let col = idx - line_starts[line];
                let target_line = (line as isize + delta_lines).clamp(0, (line_starts.len() - 1) as isize) as usize;
                let start = line_starts[target_line];
                let mut end = if target_line + 1 < line_starts.len() {
                    line_starts[target_line + 1].saturating_sub(1)
                } else {
                    chars.len()
                };
                if end > start && chars[end - 1] == '\r' {
                    end -= 1;
                }
                (start + col).min(end)
            };

            let move_cursor = |cr: &mut egui::text::CCursorRange, next_idx: usize, select: bool| {
                let c = egui::text::CCursor::new(next_idx.min(total_chars));
                if select {
                    cr.primary = c;
                } else {
                    *cr = egui::text::CCursorRange::one(c);
                }
            };

            let bar_panel = egui::Panel::bottom(egui::Id::new(("script_portrait_helper_bar", r)))
                .exact_size(44.0)
                .frame(
                    egui::Frame::new()
                        .fill(pal.bar)
                        .stroke(egui::Stroke::new(1.0, pal.border))
                        .inner_margin(egui::Margin::symmetric(6, 5)),
                )
                .show(ui, |ui| {
                    egui::ScrollArea::horizontal()
                        .id_salt(("portrait_script_bar_scroll", r))
                        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                        .show(ui, |ui| {
                            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                                ui.spacing_mut().item_spacing.x = 6.0;
                                let btn_h = 32.0;

                                // 1. Directional arrows — mutate CCursorRange directly (instant, zero focus race!)
                                if ui.add(egui::Button::new(RichText::new("◀").size(14.0)).min_size(egui::vec2(36.0, btn_h))).clicked() {
                                    let next = cur_range.primary.index.0.saturating_sub(1);
                                    move_cursor(&mut cur_range, next, bar_select_mode);
                                    cursor_dirty = true;
                                    bar_acted = true;
                                }
                                if ui.add(egui::Button::new(RichText::new("▶").size(14.0)).min_size(egui::vec2(36.0, btn_h))).clicked() {
                                    let next = (cur_range.primary.index.0 + 1).min(total_chars);
                                    move_cursor(&mut cur_range, next, bar_select_mode);
                                    cursor_dirty = true;
                                    bar_acted = true;
                                }
                                if ui.add(egui::Button::new(RichText::new("▲").size(14.0)).min_size(egui::vec2(36.0, btn_h))).clicked() {
                                    let next = move_vertical(&buf.text, cur_range.primary.index.0, -1);
                                    move_cursor(&mut cur_range, next, bar_select_mode);
                                    cursor_dirty = true;
                                    bar_acted = true;
                                }
                                if ui.add(egui::Button::new(RichText::new("▼").size(14.0)).min_size(egui::vec2(36.0, btn_h))).clicked() {
                                    let next = move_vertical(&buf.text, cur_range.primary.index.0, 1);
                                    move_cursor(&mut cur_range, next, bar_select_mode);
                                    cursor_dirty = true;
                                    bar_acted = true;
                                }

                                // 2. Spring-back center-snap cursor slider — mutates CCursorRange directly!
                                let (track_rect, track_resp) = ui.allocate_exact_size(
                                    egui::vec2(140.0, btn_h),
                                    egui::Sense::click_and_drag(),
                                );
                                bar_slider_rect = Some(track_rect.expand(6.0));

                                if track_resp.dragged() {
                                    if let Some(pos) = track_resp.interact_pointer_pos() {
                                        let half = (track_rect.width() * 0.5 - 12.0).max(1.0);
                                        let norm = ((pos.x - track_rect.center().x) / half).clamp(-1.0, 1.0);
                                        bar_slider_norm = norm;
                                        let abs_n = norm.abs();
                                        if abs_n > 0.14 {
                                            let speed = 5.0 + 26.0 * ((abs_n - 0.14) / 0.86).powf(1.5);
                                            bar_slide_accum += norm.signum() * speed * dt;
                                            while bar_slide_accum >= 1.0 {
                                                bar_slide_accum -= 1.0;
                                                let next = (cur_range.primary.index.0 + 1).min(total_chars);
                                                move_cursor(&mut cur_range, next, bar_select_mode);
                                                cursor_dirty = true;
                                                bar_acted = true;
                                            }
                                            while bar_slide_accum <= -1.0 {
                                                bar_slide_accum += 1.0;
                                                let next = cur_range.primary.index.0.saturating_sub(1);
                                                move_cursor(&mut cur_range, next, bar_select_mode);
                                                cursor_dirty = true;
                                                bar_acted = true;
                                            }
                                        }
                                        ui.ctx().request_repaint();
                                    }
                                } else {
                                    if bar_slider_norm.abs() > 0.01 {
                                        bar_slider_norm = 0.0;
                                        ui.ctx().request_repaint();
                                    }
                                    bar_slide_accum = 0.0;
                                }

                                let p = ui.painter();
                                let track_bg = if bar_select_mode {
                                    pal.accent_soft
                                } else {
                                    pal.input_bg
                                };
                                p.rect_filled(track_rect, 15.0, track_bg);
                                p.rect_stroke(
                                    track_rect,
                                    15.0,
                                    egui::Stroke::new(
                                        1.0,
                                        if track_resp.dragged() { pal.accent } else { pal.border },
                                    ),
                                    egui::StrokeKind::Inside,
                                );
                                let cx = track_rect.center().x;
                                let cy = track_rect.center().y;
                                p.line_segment(
                                    [egui::Pos2::new(cx, track_rect.min.y + 6.0), egui::Pos2::new(cx, track_rect.max.y - 6.0)],
                                    egui::Stroke::new(1.0, pal.border_strong),
                                );
                                p.text(
                                    egui::Pos2::new(track_rect.min.x + 10.0, cy),
                                    egui::Align2::CENTER_CENTER,
                                    "‹",
                                    egui::FontId::proportional(13.0),
                                    pal.text_dim,
                                );
                                p.text(
                                    egui::Pos2::new(track_rect.max.x - 10.0, cy),
                                    egui::Align2::CENTER_CENTER,
                                    "›",
                                    egui::FontId::proportional(13.0),
                                    pal.text_dim,
                                );
                                let max_travel = (track_rect.width() * 0.5 - 14.0).max(1.0);
                                let thumb_x = cx + bar_slider_norm * max_travel;
                                let thumb_color = if bar_select_mode || track_resp.dragged() {
                                    pal.accent
                                } else {
                                    pal.text_muted
                                };
                                p.circle_filled(egui::Pos2::new(thumb_x, cy), 10.5, thumb_color);

                                // 3. Select toggle (holds selection anchor while sliding or tapping arrows)
                                let sel_r = ui.add(
                                    egui::Button::new(RichText::new(" "))
                                        .fill(if bar_select_mode { pal.accent } else { pal.pill_bg })
                                        .min_size(egui::vec2(46.0, btn_h)),
                                )
                                .on_hover_text("Selection mode (hold or slide selects)");
                                crate::plush::paint(
                                    ui.painter(),
                                    chrome::icon_box(sel_r.rect, 18.0),
                                    "click",
                                    if bar_select_mode { pal.text_on_accent } else { pal.text },
                                );
                                if sel_r.clicked() {
                                    bar_select_mode = !bar_select_mode;
                                    bar_acted = true;
                                }

                                // 3b. Undo / Redo — direct TextEditUndoer operations!
                                {
                                    let cur_state = (cur_range, buf.text.clone());
                                    let undoer_snap = te_state.undoer();
                                    let can_undo = undoer_snap.has_undo(&cur_state);
                                    let can_redo = undoer_snap.has_redo(&cur_state);
                                    let undo_btn = ui.add_enabled(can_undo, egui::Button::new(RichText::new(" ")).min_size(egui::vec2(46.0, btn_h))).on_hover_text("Undo");
                                    crate::plush::paint(ui.painter(), chrome::icon_box(undo_btn.rect, 18.0), "arrow-back-up", if can_undo { pal.text } else { pal.text_dim });
                                    if undo_btn.clicked() {
                                        let mut u = te_state.undoer();
                                        if let Some((prev_r, prev_t)) = u.undo(&cur_state).cloned() {
                                            buf.text = prev_t;
                                            buf.edited = Instant::now();
                                            changed = true;
                                            cur_range = prev_r;
                                            te_state.set_undoer(u);
                                            cursor_dirty = true;
                                        }
                                        bar_select_mode = false;
                                        bar_acted = true;
                                    }
                                    let redo_btn = ui.add_enabled(can_redo, egui::Button::new(RichText::new(" ")).min_size(egui::vec2(46.0, btn_h))).on_hover_text("Redo");
                                    crate::plush::paint(ui.painter(), chrome::icon_box(redo_btn.rect, 18.0), "arrow-forward-up", if can_redo { pal.text } else { pal.text_dim });
                                    if redo_btn.clicked() {
                                        let mut u = te_state.undoer();
                                        if let Some((next_r, next_t)) = u.redo(&cur_state).cloned() {
                                            buf.text = next_t;
                                            buf.edited = Instant::now();
                                            changed = true;
                                            cur_range = next_r;
                                            te_state.set_undoer(u);
                                            cursor_dirty = true;
                                        }
                                        bar_select_mode = false;
                                        bar_acted = true;
                                    }
                                }

                                // 4. Select All, Cut, Copy, Paste — direct buffer & clipboard operations!
                                let all_r = ui.add(egui::Button::new(RichText::new(" ")).min_size(egui::vec2(46.0, btn_h))).on_hover_text("Select All");
                                crate::plush::paint(ui.painter(), chrome::icon_box(all_r.rect, 18.0), "checklist", pal.text);
                                if all_r.clicked() {
                                    cur_range = egui::text::CCursorRange::two(
                                        egui::text::CCursor::new(0),
                                        egui::text::CCursor::new(total_chars),
                                    );
                                    cursor_dirty = true;
                                    bar_select_mode = false;
                                    bar_acted = true;
                                }
                                if ui
                                    .add_enabled(
                                        has_selection,
                                        egui::Button::new(RichText::new("Cut").size(12.5)).min_size(egui::vec2(48.0, btn_h)),
                                    )
                                    .clicked()
                                {
                                    let [lo, hi] = cur_range.sorted_cursors();
                                    let chars: Vec<char> = buf.text.chars().collect();
                                    let a = lo.index.0.min(chars.len());
                                    let b = hi.index.0.min(chars.len());
                                    let selected: String = chars[a..b].iter().collect();
                                    ui.ctx().copy_text(selected);
                                    let mut u = te_state.undoer();
                                    u.add_undo(&(cur_range, buf.text.clone()));
                                    te_state.set_undoer(u);
                                    buf.text = chars[..a].iter().chain(chars[b..].iter()).collect();
                                    buf.edited = Instant::now();
                                    changed = true;
                                    cur_range = egui::text::CCursorRange::one(egui::text::CCursor::new(a));
                                    cursor_dirty = true;
                                    bar_select_mode = false;
                                    bar_acted = true;
                                }
                                if ui
                                    .add_enabled(
                                        has_selection,
                                        egui::Button::new(RichText::new("Copy").size(12.5)).min_size(egui::vec2(52.0, btn_h)),
                                    )
                                    .clicked()
                                {
                                    let [lo, hi] = cur_range.sorted_cursors();
                                    let chars: Vec<char> = buf.text.chars().collect();
                                    let a = lo.index.0.min(chars.len());
                                    let b = hi.index.0.min(chars.len());
                                    let selected: String = chars[a..b].iter().collect();
                                    ui.ctx().copy_text(selected);
                                    bar_select_mode = false;
                                    bar_acted = true;
                                }
                                if ui
                                    .add(egui::Button::new(RichText::new("Paste").size(12.5)).min_size(egui::vec2(54.0, btn_h)))
                                    .clicked()
                                {
                                    #[cfg(target_os = "android")]
                                    let text = crate::android::clipboard::text_now()
                                        .or_else(crate::android::clipboard::text)
                                        .unwrap_or_default();
                                    #[cfg(not(target_os = "android"))]
                                    let text = String::new();
                                    if !text.is_empty() {
                                        let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
                                        let [lo, hi] = cur_range.sorted_cursors();
                                        let chars: Vec<char> = buf.text.chars().collect();
                                        let a = lo.index.0.min(chars.len());
                                        let b = hi.index.0.min(chars.len());
                                        let ins: Vec<char> = normalized.chars().collect();
                                        let new_cur = a + ins.len();
                                        let mut u = te_state.undoer();
                                        u.add_undo(&(cur_range, buf.text.clone()));
                                        te_state.set_undoer(u);
                                        buf.text = chars[..a].iter().chain(ins.iter()).chain(chars[b..].iter()).collect();
                                        buf.edited = Instant::now();
                                        changed = true;
                                        cur_range = egui::text::CCursorRange::one(egui::text::CCursor::new(new_cur));
                                        cursor_dirty = true;
                                    }
                                    bar_select_mode = false;
                                    bar_acted = true;
                                }
                            });
                        });
                });
            if cursor_dirty {
                te_state.cursor.set_char_range(Some(cur_range));
                te_state.store(ui.ctx(), editor_id);
            }
            let bar_rect = bar_panel.response.rect;
            let pointer_in_bar = ui.ctx().input(|i| {
                (i.pointer.any_down() || i.pointer.any_pressed() || i.pointer.any_released() || i.pointer.any_click())
                    && i.pointer
                        .interact_pos()
                        .or_else(|| i.pointer.hover_pos())
                        .is_some_and(|p| bar_rect.expand(8.0).contains(p))
            });
            if bar_acted || pointer_in_bar {
                bar_keep_kb = true;
            }
        } else if cfg!(target_os = "android") {
            let mut te_state = egui::TextEdit::load_state(ui.ctx(), editor_id).unwrap_or_default();
            let total_chars = buf.text.chars().count();
            let mut cur_range = te_state
                .cursor
                .char_range()
                .unwrap_or_else(|| egui::text::CCursorRange::one(egui::text::CCursor::new(total_chars)));
            let has_selection = !cur_range.is_empty();
            let cur_state = (cur_range, buf.text.clone());
            let undoer_snap = te_state.undoer();
            let can_undo = undoer_snap.has_undo(&cur_state);
            let can_redo = undoer_snap.has_redo(&cur_state);
            let mut land_dirty = false;

            let land_bar = egui::ScrollArea::horizontal()
                .id_salt(("android_land_script_bar", r))
                .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        let btn_h = 28.0;

                        let undo_btn = ui
                            .add_enabled(can_undo, egui::Button::new(RichText::new(" ")).min_size(egui::vec2(40.0, btn_h)))
                            .on_hover_text("Undo (Ctrl+Z)");
                        crate::plush::paint(ui.painter(), chrome::icon_box(undo_btn.rect, 18.0), "arrow-back-up", if can_undo { pal.text } else { pal.text_dim });
                        if undo_btn.clicked() {
                            let mut u = te_state.undoer();
                            if let Some((prev_r, prev_t)) = u.undo(&cur_state).cloned() {
                                buf.text = prev_t;
                                buf.edited = Instant::now();
                                changed = true;
                                cur_range = prev_r;
                                te_state.set_undoer(u);
                                land_dirty = true;
                            }
                            bar_acted = true;
                        }
                        let redo_btn = ui
                            .add_enabled(can_redo, egui::Button::new(RichText::new(" ")).min_size(egui::vec2(40.0, btn_h)))
                            .on_hover_text("Redo (Ctrl+Y)");
                        crate::plush::paint(ui.painter(), chrome::icon_box(redo_btn.rect, 18.0), "arrow-forward-up", if can_redo { pal.text } else { pal.text_dim });
                        if redo_btn.clicked() {
                            let mut u = te_state.undoer();
                            if let Some((next_r, next_t)) = u.redo(&cur_state).cloned() {
                                buf.text = next_t;
                                buf.edited = Instant::now();
                                changed = true;
                                cur_range = next_r;
                                te_state.set_undoer(u);
                                land_dirty = true;
                            }
                            bar_acted = true;
                        }
                        if ui
                            .add_enabled(
                                has_selection,
                                egui::Button::new(RichText::new("Cut").size(12.0)).min_size(egui::vec2(44.0, btn_h)),
                            )
                            .clicked()
                        {
                            let [lo, hi] = cur_range.sorted_cursors();
                            let chars: Vec<char> = buf.text.chars().collect();
                            let a = lo.index.0.min(chars.len());
                            let b = hi.index.0.min(chars.len());
                            let selected: String = chars[a..b].iter().collect();
                            ui.ctx().copy_text(selected);
                            let mut u = te_state.undoer();
                            u.add_undo(&(cur_range, buf.text.clone()));
                            te_state.set_undoer(u);
                            buf.text = chars[..a].iter().chain(chars[b..].iter()).collect();
                            buf.edited = Instant::now();
                            changed = true;
                            cur_range = egui::text::CCursorRange::one(egui::text::CCursor::new(a));
                            land_dirty = true;
                            bar_acted = true;
                        }
                        if ui
                            .add_enabled(
                                has_selection,
                                egui::Button::new(RichText::new("Copy").size(12.0)).min_size(egui::vec2(48.0, btn_h)),
                            )
                            .clicked()
                        {
                            let [lo, hi] = cur_range.sorted_cursors();
                            let chars: Vec<char> = buf.text.chars().collect();
                            let a = lo.index.0.min(chars.len());
                            let b = hi.index.0.min(chars.len());
                            let selected: String = chars[a..b].iter().collect();
                            ui.ctx().copy_text(selected);
                            bar_acted = true;
                        }
                        if ui
                            .add(egui::Button::new(RichText::new("Paste").size(12.0)).min_size(egui::vec2(50.0, btn_h)))
                            .clicked()
                        {
                            #[cfg(target_os = "android")]
                            let text = crate::android::clipboard::text_now()
                                .or_else(crate::android::clipboard::text)
                                .unwrap_or_default();
                            #[cfg(not(target_os = "android"))]
                            let text = String::new();
                            if !text.is_empty() {
                                let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
                                let [lo, hi] = cur_range.sorted_cursors();
                                let chars: Vec<char> = buf.text.chars().collect();
                                let a = lo.index.0.min(chars.len());
                                let b = hi.index.0.min(chars.len());
                                let ins: Vec<char> = normalized.chars().collect();
                                let new_cur = a + ins.len();
                                let mut u = te_state.undoer();
                                u.add_undo(&(cur_range, buf.text.clone()));
                                te_state.set_undoer(u);
                                buf.text = chars[..a].iter().chain(ins.iter()).chain(chars[b..].iter()).collect();
                                buf.edited = Instant::now();
                                changed = true;
                                cur_range = egui::text::CCursorRange::one(egui::text::CCursor::new(new_cur));
                                land_dirty = true;
                            }
                            bar_acted = true;
                        }
                        let all_btn = ui.add(egui::Button::new(RichText::new(" ")).min_size(egui::vec2(40.0, btn_h))).on_hover_text("Select All");
                        crate::plush::paint(ui.painter(), chrome::icon_box(all_btn.rect, 18.0), "checklist", pal.text);
                        if all_btn.clicked() {
                            cur_range = egui::text::CCursorRange::two(
                                egui::text::CCursor::new(0),
                                egui::text::CCursor::new(total_chars),
                            );
                            land_dirty = true;
                            bar_acted = true;
                        }
                        if ui
                            .add(egui::Button::new(RichText::new("Tab").size(12.0)).min_size(egui::vec2(42.0, btn_h)))
                            .on_hover_text("Indent using Studio's Tab Width setting")
                            .clicked()
                        {
                            let [lo, hi] = cur_range.sorted_cursors();
                            let chars: Vec<char> = buf.text.chars().collect();
                            let a = lo.index.0.min(chars.len());
                            let b = hi.index.0.min(chars.len());
                            let ins: Vec<char> = editor_indent_unit().chars().collect();
                            let new_cur = a + ins.len();
                            let mut u = te_state.undoer();
                            u.add_undo(&(cur_range, buf.text.clone()));
                            te_state.set_undoer(u);
                            buf.text = chars[..a].iter().chain(ins.iter()).chain(chars[b..].iter()).collect();
                            buf.edited = Instant::now();
                            changed = true;
                            cur_range = egui::text::CCursorRange::one(egui::text::CCursor::new(new_cur));
                            land_dirty = true;
                            bar_acted = true;
                        }
                    });
                });
            ui.separator();
            if land_dirty {
                te_state.cursor.set_char_range(Some(cur_range));
                te_state.store(ui.ctx(), editor_id);
            }
            let land_rect = land_bar.inner_rect;
            let pointer_in_land = ui.ctx().input(|i| {
                (i.pointer.any_down() || i.pointer.any_pressed() || i.pointer.any_released() || i.pointer.any_click())
                    && i.pointer
                        .interact_pos()
                        .or_else(|| i.pointer.hover_pos())
                        .is_some_and(|p| land_rect.expand(8.0).contains(p))
            });
            if bar_acted || pointer_in_land {
                bar_keep_kb = true;
            }
        }

        let script_path = crate::mcp::tree::path(&self.game.doc, r);
        let script_bps = rustudio_engine::debugger::breakpoints_for(&script_path);
        let pause_snap = rustudio_engine::debugger::pause_snapshot();
        let paused_line_here = pause_snap
            .as_ref()
            .filter(|snap| rustudio_engine::debugger::source_matches(&snap.source, &script_path))
            .map(|snap| snap.line);
        let is_playing_now = self.game.is_playing();
        if pause_snap.is_some() || (is_playing_now && rustudio_engine::debugger::has_any_breakpoints()) {
            ui.horizontal_wrapped(|ui| {
                if let Some(ref snap) = pause_snap {
                    ui.label(
                        RichText::new(format!("⏸ Paused at {}:{}", snap.source, snap.line))
                            .strong()
                            .small()
                            .color(pal.warning),
                    );
                    if ui.small_button("▶ Continue").clicked() {
                        rustudio_engine::debugger::resume(rustudio_engine::debugger::StepAction::Continue);
                    }
                    if ui.small_button("⤵ Step Over").clicked() {
                        rustudio_engine::debugger::resume(rustudio_engine::debugger::StepAction::StepOver);
                    }
                    if ui.small_button("↓ Step Into").clicked() {
                        rustudio_engine::debugger::resume(rustudio_engine::debugger::StepAction::StepInto);
                    }
                    if ui.small_button("↑ Step Out").clicked() {
                        rustudio_engine::debugger::resume(rustudio_engine::debugger::StepAction::StepOut);
                    }
                    if !snap.locals.is_empty() {
                        let summary: String = snap
                            .locals
                            .iter()
                            .take(6)
                            .map(|v| format!("{}={}", v.name, v.value))
                            .collect::<Vec<_>>()
                            .join("  ");
                        ui.label(RichText::new(summary).monospace().small().color(pal.text_dim));
                    }
                } else {
                    ui.label(
                        RichText::new(format!("● Debugger armed ({} bp)", script_bps.len()))
                            .small()
                            .color(pal.danger),
                    );
                    if ui.small_button("⏸ Pause").clicked() {
                        rustudio_engine::debugger::request_pause_next();
                    }
                }
            });
            ui.separator();
            if pause_snap.is_some() {
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(60));
            }
        }

        // Flat, rounded reading surface. No texture or gradient behind code.
        let body_rect = ui.available_rect_before_wrap();
        ui.painter().rect_filled(body_rect, egui::CornerRadius::same(16), bg);
        ui.painter().rect_stroke(body_rect, egui::CornerRadius::same(16), Stroke::new(1.0, pal.border_subtle), egui::StrokeKind::Inside);
        self.ui_rects.insert("script.code".into(), body_rect);
        // The editor column plus the optional minimap strip on its right edge.
        let mut scroll_area = egui::ScrollArea::both()
            .auto_shrink([false, false])
            .id_salt(("script_scroll", r));
        if let Some(y) = self.scripts.minimap_jump.take() {
            scroll_area = scroll_area.vertical_scroll_offset(y);
        }
        // NOTE: `ui.horizontal` only assumes `interact_size.y` of cross-axis
        // height, so `available_height()` inside it is ~18pt and the editor
        // column would only fill the text's own height, leaving the rest of
        // the panel as dead space. `horizontal_top` allocates the full
        // remaining height and top-aligns children instead.
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            let side = if minimap_visible {
                (ui.available_width() * 0.09).clamp(64.0, 108.0)
            } else {
                0.0
            };
            let col_w = (ui.available_width() - side).max(48.0);
            let scroll_out = ui.allocate_ui(egui::vec2(col_w, ui.available_height()), |ui| {
                scroll_area.show(ui, |ui| {
                ui.horizontal_top(|ui| {
                    // Line numbers + active line indicator.
                    let active_line_1based: Option<usize> = egui::TextEdit::load_state(ui.ctx(), editor_id)
                        .and_then(|st| st.cursor.char_range())
                        .map(|cr| {
                            let idx = cr.primary.index.0.min(buf.text.chars().count());
                            buf.text.chars().take(idx).filter(|&c| c == '\n').count() + 1
                        });
                    let lines = buf.text.split('\n').count().max(1);
                    let digits = lines.to_string().len().max(2);
                    let mut gutter = LayoutJob::default();
                    for n in 1..=lines {
                        let c = if Some(n) == error_line {
                            pal.danger
                        } else if Some(n) == active_line_1based {
                            pal.text
                        } else {
                            pal.text_dim
                        };
                        let nl = if n == lines { "" } else { "\n" };
                        gutter.append(
                            &format!("{n:>digits$}{nl}"),
                            0.0,
                            TextFormat {
                                font_id: font.clone(),
                                color: c,
                                ..Default::default()
                            },
                        );
                    }
                    let galley = ui.fonts_mut(|f| f.layout_job(gutter));
                    let bp_pad = 14.0;
                    let (rect, gutter_resp) = ui.allocate_exact_size(
                        egui::vec2(galley.size().x + 10.0 + bp_pad, galley.size().y.max(row_h).max(fill_h)),
                        egui::Sense::click(),
                    );
                    ui.painter().rect_filled(
                        rect,
                        egui::CornerRadius { nw: 16, ne: 0, sw: 16, se: 0 },
                        pal.script_gutter,
                    );
                    ui.painter().line_segment(
                        [rect.right_top(), rect.right_bottom()],
                        Stroke::new(1.0, pal.border_subtle),
                    );
                    let line_h = (galley.size().y / lines as f32).max(row_h);
                    if let Some(al) = active_line_1based {
                        if al >= 1 && al <= lines {
                            let ly = rect.min.y + 2.0 + (al as f32 - 1.0) * line_h;
                            let hl_rect = egui::Rect::from_min_size(
                                egui::pos2(rect.min.x, ly),
                                egui::vec2(ui.available_width().max(rect.width()), line_h),
                            );
                            ui.painter().rect_filled(hl_rect, 0.0, pal.script_line_highlight);
                        }
                    }
                    if gutter_resp.clicked() {
                        if let Some(pos) = gutter_resp.interact_pointer_pos() {
                            let rel_y = pos.y - rect.min.y - 2.0;
                            // The gutter is full height; only the text rows are
                            // clickable for breakpoints.
                            if rel_y >= 0.0 && rel_y < lines as f32 * line_h {
                                let clicked_line = ((rel_y / line_h).floor() as isize + 1).clamp(1, lines as isize) as usize;
                                rustudio_engine::debugger::toggle_breakpoint(&script_path, clicked_line);
                            }
                        }
                    }
                    for &bp_line in &script_bps {
                        if bp_line >= 1 && bp_line <= lines {
                            let cy = rect.min.y + 2.0 + (bp_line as f32 - 0.5) * line_h;
                            ui.painter().circle_filled(
                                egui::pos2(rect.min.x + 8.0, cy),
                                4.5,
                                pal.danger,
                            );
                        }
                    }
                    if let Some(pl) = paused_line_here {
                        if pl >= 1 && pl <= lines {
                            let cy = rect.min.y + 2.0 + (pl as f32 - 0.5) * line_h;
                            let tri = vec![
                                egui::pos2(rect.min.x + 4.0, cy - 4.5),
                                egui::pos2(rect.min.x + 13.0, cy),
                                egui::pos2(rect.min.x + 4.0, cy + 4.5),
                            ];
                            ui.painter().add(egui::Shape::convex_polygon(
                                tri,
                                pal.warning,
                                egui::Stroke::NONE,
                            ));
                        }
                    }
                    ui.painter()
                        .galley(rect.min + egui::vec2(4.0 + bp_pad, 2.0), galley, pal.text_dim);

                    let mut layouter = |ui: &egui::Ui,
                                        text: &dyn egui::TextBuffer,
                                        wrap_w: f32|
                     -> Arc<egui::Galley> {
                        let mut job = highlight_with_matches(
                            text.as_str(),
                            error_line,
                            font.clone(),
                            &highlight_matches,
                            highlight_active_match,
                        );
                        if wrap {
                            job.wrap.max_width = wrap_w;
                        }
                        ui.fonts_mut(|f| f.layout_job(job))
                    };
                    let prev_surrender = if (bar_keep_kb && focused) || keep_chrome_focus {
                        Some(ui.ctx().options_mut(|o| {
                            std::mem::replace(
                                &mut o.input_options.surrender_focus_on,
                                egui::SurrenderFocusOn::Never,
                            )
                        }))
                    } else {
                        None
                    };
                    let out = egui::TextEdit::multiline(&mut buf.text)
                        .id(editor_id)
                        .code_editor()
                        .frame(egui::Frame::NONE)
                        .desired_width(f32::INFINITY)
                        .desired_rows(lines.max(24).max((fill_h / row_h).ceil().max(1.0) as usize))
                        .lock_focus(true)
                        .layouter(&mut layouter)
                        .show(ui);
                    if let Some(prev) = prev_surrender {
                        ui.ctx().options_mut(|o| o.input_options.surrender_focus_on = prev);
                    }
                    // The soft keyboard came up under the editor: the caret
                    // scrolls into the room left above it.
                    #[cfg(target_os = "android")]
                    crate::android::keyboard::reveal_cursor(ui, &out);

                    if let Some(cr) = out.cursor_range {
                        let mut cr_rect = out.galley.pos_from_cursor(cr.primary);
                        cr_rect.max.y = cr_rect.max.y.max(cr_rect.min.y + row_h);
                        let translated = cr_rect.translate(
                            out.galley_pos.to_vec2() - egui::vec2(out.galley.rect.left(), 0.0),
                        );
                        caret_pos = Some((translated.left_bottom(), translated.left_top()));
                        if bar_acted {
                            ui.scroll_to_rect(translated.expand2(egui::vec2(8.0, 8.0)), None);
                        }
                        let (a, b) = (cr.primary.index.0, cr.secondary.index.0);
                        if a == b {
                            post_edit_cursor = Some(a);
                        }
                    }

                    let resp = out.response.response;
                    if resp.changed() {
                        changed = true;
                        buf.edited = Instant::now();
                    }
                    if let Some(line) = scroll_to_line {
                        let y = resp.rect.top() + line.saturating_sub(1) as f32 * row_h;
                        ui.scroll_to_rect(
                            egui::Rect::from_min_size(
                                egui::pos2(resp.rect.left(), y),
                                egui::vec2(1.0, row_h),
                            ),
                            Some(egui::Align::Center),
                        );
                    }
                });
            })
            })
            .inner;
        if minimap_visible {
            let active_line = egui::TextEdit::load_state(ui.ctx(), editor_id)
                .and_then(|st| st.cursor.char_range())
                .map(|cr| buf.text.chars().take(cr.primary.index.0.min(buf.text.chars().count())).filter(|&c| c == '\n').count() + 1);
            let nav = minimap::minimap_panel(
                ui,
                r,
                side,
                &buf.text,
                &mut buf.minimap,
                &symbols,
                &buf.find,
                error_line,
                active_line,
                scroll_out.content_size.y,
                scroll_out.inner_rect.height(),
                scroll_out.state.offset.y,
                &pal,
            );
            self.ui_rects.insert("script.minimap".into(), egui::Rect::from_min_size(
                egui::pos2(body_rect.right() - side, body_rect.top()),
                egui::vec2(side, body_rect.height()),
            ));
            if let Some(y) = nav.offset {
                self.scripts.minimap_jump = Some(y);
            }
            if let Some(line) = nav.line {
                self.scripts.goto.insert(r, line);
            }
        }
        });
        if let Some((bottom, top)) = caret_pos {
            buf.ac.caret_bottom = Some(bottom);
            buf.ac.caret_top = Some(top);
        }

        // Apply auto-closing brackets/quotes, smart skip-over, smart backspace,
        // and smart Luau block auto-close on Enter.
        let mut cursor_override: Option<usize> = None;
        if changed && !bar_acted && doc_undo_label.is_none() {
            if let (Some(pc), Some(nc)) = (prev_cursor, post_edit_cursor) {
                if let Some((updated, new_cur)) = apply_auto_edit(&prev_text, pc, &buf.text, nc) {
                    buf.text = updated;
                    post_edit_cursor = Some(new_cur);
                    cursor_override = Some(new_cur);
                }
            }
        }

        // Render touch-friendly Luau autocomplete popup when open.
        if buf.ac.open && !buf.ac.items.is_empty() {
            let popup_w = 300.0_f32;
            let row_height = 34.0_f32; // comfortable tap target on tablets/phones
            let visible_rows = buf.ac.items.len().min(7);
            let est_h = (visible_rows as f32 * row_height + 12.0).min(230.0);
            let screen = ui.ctx().content_rect();
            let base_bottom = buf.ac.caret_bottom.unwrap_or(screen.center());
            let base_top = buf.ac.caret_top.unwrap_or(base_bottom);
            let x = base_bottom.x.clamp(screen.left() + 6.0, (screen.right() - popup_w - 6.0).max(screen.left() + 6.0));
            let y = if base_bottom.y + 4.0 + est_h <= screen.bottom() - 8.0 {
                base_bottom.y + 4.0
            } else {
                (base_top.y - est_h - 4.0).max(screen.top() + 6.0)
            };

            let area_resp = egui::Area::new(egui::Id::new(("script_ac_popup", r)))
                .order(egui::Order::Foreground)
                .constrain_to(crate::ui_bounds::window_rect(ui.ctx()))
                .fixed_pos(egui::pos2(x, y))
                .show(ui.ctx(), |ui| {
                    egui::Frame::popup(ui.style())
                        .fill(pal.popup_bg)
                        .stroke(Stroke::new(1.0, pal.border))
                        .corner_radius(egui::CornerRadius::same(14))
                        .inner_margin(egui::Margin::same(6))
                        .show(ui, |ui| {
                            ui.set_min_width(popup_w);
                            ui.set_max_width(popup_w);
                            egui::ScrollArea::vertical()
                                .id_salt(("script_ac_scroll", r))
                                .max_height(220.0)
                                .auto_shrink([false, true])
                                .show(ui, |ui| {
                                    ui.spacing_mut().item_spacing.y = 2.0;
                                    for (idx, item) in buf.ac.items.iter().enumerate() {
                                        let is_sel = idx == buf.ac.selected;
                                        let (rect, resp) = ui.allocate_exact_size(
                                            egui::vec2(popup_w - 12.0, row_height),
                                            egui::Sense::click(),
                                        );
                                        if is_sel || resp.hovered() {
                                            let fill = if is_sel {
                                                pal.selection
                                            } else {
                                                pal.hover
                                            };
                                            ui.painter().rect_filled(rect, 9.0, fill);
                                        }
                                        let (badge, badge_color) = item.kind.badge();
                                        let badge_rect = egui::Rect::from_min_size(
                                            egui::pos2(rect.left() + 5.0, rect.center().y - 10.0),
                                            egui::vec2(30.0, 20.0),
                                        );
                                        ui.painter().rect_filled(
                                            badge_rect,
                                            egui::CornerRadius::same(6),
                                            Color32::from_rgba_unmultiplied(
                                                badge_color.r(),
                                                badge_color.g(),
                                                badge_color.b(),
                                                if pal.is_light { 36 } else { 56 },
                                            ),
                                        );
                                        ui.painter().text(
                                            badge_rect.center(),
                                            egui::Align2::CENTER_CENTER,
                                            badge,
                                            FontId::monospace(10.0),
                                            badge_color,
                                        );
                                        let label_x = badge_rect.right() + 6.0;
                                        ui.painter().text(
                                            egui::pos2(label_x, rect.center().y),
                                            egui::Align2::LEFT_CENTER,
                                            &item.label,
                                            FontId::monospace(13.0),
                                            if is_sel { pal.selection_text } else { pal.text },
                                        );
                                        if !item.detail.is_empty() {
                                            ui.painter().text(
                                                egui::pos2(rect.right() - 6.0, rect.center().y),
                                                egui::Align2::RIGHT_CENTER,
                                                &item.detail,
                                                FontId::proportional(10.5),
                                                if is_sel { pal.selection_text } else { pal.text_dim },
                                            );
                                        }
                                        if resp.clicked() {
                                            accept_ac_idx = Some(idx);
                                        }
                                    }
                                });
                        });
                });

            // Dismiss popup if the user taps outside both the editor and the popup.
            if !focused
                && accept_ac_idx.is_none()
                && !area_resp.response.contains_pointer()
                && ui.input(|i| i.pointer.any_pressed())
            {
                buf.ac.open = false;
            }
        }

        // The cursor / selection as the plugins' ScriptDocument sees it
        // (Studio's 1-based line, character), and selections they set.
        let mut state = egui::TextEdit::load_state(ui.ctx(), editor_id);
        let mut word_end: Option<usize> = post_edit_cursor;
        if let Some(st) = state.as_mut() {
            if let Some(new_cur) = cursor_override {
                st.cursor.set_char_range(Some(egui::text::CCursorRange::one(
                    egui::text::CCursor::new(new_cur),
                )));
                st.clone().store(ui.ctx(), editor_id);
                word_end = Some(new_cur);
            }
            if let Some(cr) = st.cursor.char_range() {
                let (a, b) = (cr.primary.index.0, cr.secondary.index.0);
                let pa = crate::plugin_host::script_docs::pos_of(&buf.text, a);
                let pb = crate::plugin_host::script_docs::pos_of(&buf.text, b);
                crate::plugin_host::script_docs::set_selection(r, (pa.0, pa.1, pb.0, pb.1), true);
                if a == b {
                    word_end = Some(a);
                }
            }
        }

        // Apply accepted autocomplete suggestion (from tap or Tab/Enter).
        if let Some(idx) = accept_ac_idx {
            if let Some(item) = buf.ac.items.get(idx).cloned() {
                let chars: Vec<char> = buf.text.chars().collect();
                let end = word_end.unwrap_or(buf.ac.cursor).min(chars.len());
                let start = buf.ac.replace_start.min(end);
                let insert_chars: Vec<char> = item.insert.chars().collect();
                let new_cur = start + insert_chars.len();
                buf.text = chars[..start]
                    .iter()
                    .chain(insert_chars.iter())
                    .chain(chars[end..].iter())
                    .collect();
                buf.ac.open = false;
                buf.ac.items.clear();
                buf.completions.clear();
                buf.edited = Instant::now();
                changed = true;
                word_end = Some(new_cur);
                if let Some(st) = state.as_mut() {
                    st.cursor.set_char_range(Some(egui::text::CCursorRange::one(
                        egui::text::CCursor::new(new_cur),
                    )));
                    st.clone().store(ui.ctx(), editor_id);
                }
                ui.ctx().memory_mut(|m| m.request_focus(editor_id));
            }
        }

        // Apply Find match selection range to TextEdit without stealing focus from Find bar.
        if let (Some((sel_a, sel_b)), Some(st)) = (select_char_range, state.as_mut()) {
            st.cursor.set_char_range(Some(egui::text::CCursorRange::two(
                egui::text::CCursor::new(sel_a),
                egui::text::CCursor::new(sel_b),
            )));
            st.clone().store(ui.ctx(), editor_id);
        }

        // Manual Ctrl+Space autocomplete trigger (matches Roblox Studio).
        let manual_ac = ui.ctx().memory(|m| m.has_focus(editor_id))
            && ui.ctx().input(|i| i.modifiers.ctrl && i.key_pressed(egui::Key::Space));
        // Update built-in autocomplete candidates whenever text changes (with
        // on-type suggestions on, or while a manually opened popup keeps
        // filtering) or Ctrl+Space is pressed.
        let want_ac = ac_popup_wants(ac_enabled, ac_on_type, changed, manual_ac, buf.ac.open);
        if want_ac && accept_ac_idx.is_none() && doc_undo_label.is_none() {
            if let Some(cur) = word_end {
                if let Some((ac_ctx, items)) = build_completions_with_doc(&buf.text, cur, Some(&self.game.doc), Some(r), &buf.completions) {
                    buf.ac.open = true;
                    buf.ac.replace_start = ac_ctx.replace_start;
                    buf.ac.cursor = cur;
                    buf.ac.items = items;
                    buf.ac.selected = buf.ac.selected.min(buf.ac.items.len().saturating_sub(1));
                } else {
                    buf.ac.open = false;
                    buf.ac.items.clear();
                }
            } else {
                buf.ac.open = false;
                buf.ac.items.clear();
            }
        }

        if focused && ui.ctx().input(|i| i.key_pressed(egui::Key::F12)) {
            if let Some(cur) = state
                .as_ref()
                .and_then(|st| st.cursor.char_range())
                .map(|cr| cr.primary.index.0)
            {
                match crate::luau_intellisense::go_to_definition(&buf.text, cur, Some(&self.game.doc), Some(r)) {
                    Some(crate::luau_intellisense::GoToTarget::Line(target_line)) => {
                        self.scripts.goto.insert(r, target_line);
                    }
                    Some(crate::luau_intellisense::GoToTarget::Script(target_ref)) => {
                        self.open_script.push(target_ref);
                    }
                    None => {}
                }
            }
        }
        if let (Some(line), Some(mut st)) = (goto, state.clone()) {
            // (the profiler's jump: the cursor at the line's start, focused)
            let at = crate::plugin_host::script_docs::index_of(&buf.text, line as i64, 1);
            st.cursor.set_char_range(Some(egui::text::CCursorRange::one(
                egui::text::CCursor::new(at),
            )));
            st.store(ui.ctx(), editor_id);
            ui.ctx().memory_mut(|m| m.request_focus(editor_id));
            self.scripts.goto.remove(&r);
        }
        if let Some((sel, mut st)) =
            crate::plugin_host::script_docs::take_selection_request(r).zip(state)
        {
            let a = crate::plugin_host::script_docs::index_of(&buf.text, sel.0, sel.1);
            let b = crate::plugin_host::script_docs::index_of(&buf.text, sel.2, sel.3);
            st.cursor.set_char_range(Some(egui::text::CCursorRange::two(
                egui::text::CCursor::new(b),
                egui::text::CCursor::new(a),
            )));
            st.store(ui.ctx(), editor_id);
        }

        if changed {
            let text = self
                .scripts
                .bufs
                .get(&r)
                .map(|b| b.text.clone())
                .unwrap_or_default();
            // ScriptEditorService's TextDocumentDidChange for the person's typing.
            if let Some(c) = crate::plugin_host::script_docs::diff(&source, &text) {
                crate::plugin_host::script_docs::changed(r, vec![c]);
            }
            // Plugins' autocomplete for the word being typed.
            let pos = word_end.map(|i| crate::plugin_host::script_docs::pos_of(&text, i));
            let (undo_label, merge_key) = match doc_undo_label {
                Some(label) => (label, None),
                None => ("Edit script", Some(format!("source:{r:?}"))),
            };
            self.game.doc.set_props(
                undo_label,
                vec![(r, rbx_dom_weak::ustr("Source"), Variant::String(text.clone()))],
                merge_key,
            );
            if let Some(b) = self.scripts.bufs.get_mut(&r) {
                b.last_doc_source = text.clone();
            }
            let typing_word = word_end.is_some_and(|word_end| {
                let c: Vec<char> = text.chars().collect();
                let i = word_end.min(c.len());
                i > 0
                    && (c[i - 1].is_alphanumeric()
                        || c[i - 1] == '_'
                        || c[i - 1] == '.'
                        || c[i - 1] == ':')
            });
            let ac_suggest = ac_enabled
                && (ac_on_type || self.scripts.bufs.get(&r).is_some_and(|b| b.ac.open));
            let items = match (pos, typing_word) {
                (Some((line, ch)), true) if ac_suggest => self
                    .plugins
                    .with_edit(&mut self.game.doc, |rt| {
                        let lua = &rt.lua;
                        if crate::plugin_host::api::script_editor::has_callbacks(lua).0 {
                            crate::plugin_host::api::script_editor::autocomplete(lua, r, line, ch)
                                .unwrap_or_default()
                        } else {
                            Vec::new()
                        }
                    })
                    .unwrap_or_default(),
                _ => Vec::new(),
            };
            if let Some(b) = self.scripts.bufs.get_mut(&r) {
                b.completions = items;
                // Re-merge plugin items into the open popup if any arrived.
                if ac_suggest && !b.completions.is_empty() && accept_ac_idx.is_none() {
                    if let Some(cur) = word_end {
                        if let Some((ac_ctx, merged)) =
                            build_completions_with_doc(&b.text, cur, Some(&self.game.doc), Some(r), &b.completions)
                        {
                            b.ac.open = true;
                            b.ac.replace_start = ac_ctx.replace_start;
                            b.ac.cursor = cur;
                            b.ac.items = merged;
                            b.ac.selected = b.ac.selected.min(b.ac.items.len().saturating_sub(1));
                        }
                    }
                }
            }
        }

        // Commit Portrait helper bar state and keep focus on the code editor after bar actions.
        self.scripts.portrait_select_mode = bar_select_mode;
        self.scripts.portrait_slider_norm = bar_slider_norm;
        self.scripts.portrait_slide_accum = bar_slide_accum;
        self.scripts.portrait_slider_rect = bar_slider_rect;
        if bar_acted || bar_keep_kb {
            self.scripts.portrait_bar_keep_kb_frames = 12;
        } else {
            self.scripts.portrait_bar_keep_kb_frames = self.scripts.portrait_bar_keep_kb_frames.saturating_sub(1);
        }
        let keep_kb_active = self.scripts.portrait_bar_keep_kb_frames > 0;
        self.scripts.portrait_bar_keep_kb = keep_kb_active;
        if !bar_events.is_empty() {
            self.scripts.portrait_queued_events.extend(bar_events);
        }
        if keep_kb_active {
            ui.ctx().memory_mut(|m| {
                if !m.has_focus(editor_id) {
                    m.request_focus(editor_id);
                }
                m.set_focus_lock_filter(
                    editor_id,
                    egui::EventFilter {
                        horizontal_arrows: true,
                        vertical_arrows: true,
                        tab: true,
                        escape: false,
                    },
                );
            });
            ui.ctx().request_repaint();
        }

        // Deferred Editor actions run after the mutable ScriptBuf borrow ends.
        if chrome_action.stop {
            self.stop_run_or_play();
        }
        if let Some(request) = keyboard_run.or(chrome_action.run) {
            self.start_editor_run(ui.ctx(), r, editor_id, request);
        }
        if chrome_action.play {
            self.start_run(crate::studio_ui::RunType::Test);
        }
        if let Some(class) = chrome_action.new_script {
            self.create_editor_script(r, class, is_maximized);
        }
        if let Some(next) = chrome_action.switch_to {
            self.open_script.push(next);
            crate::plugin_host::script_docs::set_active(Some(next));
            if is_maximized {
                self.scripts.maximized = Some(next);
            }
        }
        if let Some(closed) = chrome_action.close {
            if is_maximized {
                self.close_fullscreen_document(ui.ctx(), closed);
            } else {
                self.close_script.push(closed);
            }
        }
        if chrome_action.maximize {
            match chrome {
                ScriptChrome::Maximized => self.begin_script_fullscreen_exit(ui.ctx(), r),
                ScriptChrome::Docked => self.begin_script_fullscreen_enter(ui.ctx(), r, docked_origin),
                ScriptChrome::Travelling { .. } => {}
            }
        }
        if chrome_action.portrait {
            let next_portrait = !is_portrait;
            self.scripts.script_portrait = next_portrait;
            if next_portrait && !is_maximized {
                self.begin_script_fullscreen_enter(ui.ctx(), r, docked_origin);
            }
            self.sync_orientation(true);
        }

        if buf_needs_repaint(self.scripts.bufs.get(&r)) {
            ui.ctx().request_repaint_after(Duration::from_millis(300));
        }
    }

    /// Opens the script at instance path `path` (as the profiler names it),
    /// at `line` if given. False when no script has that path.
    pub fn open_script_named(&mut self, path: &str, line: Option<u32>) -> bool {
        let found = self
            .game
            .doc
            .dom
            .descendants()
            .filter(|i| matches!(i.class.as_str(), "Script" | "LocalScript" | "ModuleScript"))
            .map(|i| i.referent())
            .find(|&r| self.full_name(r) == path);
        match found {
            Some(r) => {
                self.open_script.push(r);
                if let Some(l) = line {
                    self.scripts.goto.insert(r, l as usize);
                }
                true
            }
            None => {
                self.warn(format!("MicroProfiler: no script named {path} in the DataModel being shown"));
                false
            }
        }
    }

    fn full_name(&self, r: Ref) -> String {
        let root = self.game.doc.dom.root_ref();
        let mut parts = Vec::new();
        let mut cur = r;
        while let Some(i) = self.game.doc.dom.get_by_ref(cur) {
            if cur == root {
                break;
            }
            parts.push(i.name.clone());
            cur = i.parent();
        }
        parts.reverse();
        parts.join(".")
    }
}

fn editor_indent_unit() -> String {
    let spaces = crate::studio_settings::flag("Studio", "Indent Using Spaces", false);
    let width = (crate::studio_settings::num("Studio", "Tab Width", 4.0).round() as usize).clamp(1, 16);
    if spaces { " ".repeat(width) } else { "\t".to_string() }
}

/// egui surrenders a TextEdit's focus on an outside click, and its 0.36
/// builder collapses the selection as soon as IME ownership is lost. Editor
/// chrome is part of the text-editing interaction (Run selection, Format,
/// Find prefill, fullscreen IME), so keep focus only for presses/clicks that
/// land on that chrome or inside one of its open popups. Clicks elsewhere in
/// Studio retain egui's normal focus surrender.
fn chrome_click_keeps_text_focus(
    ctx: &egui::Context,
    rects: &HashMap<&'static str, egui::Rect>,
    script: Ref,
    editor_id: egui::Id,
) -> bool {
    if !ctx.memory(|m| m.has_focus(editor_id)) {
        return false;
    }
    let active_pointer = ctx.input(|i| i.pointer.any_pressed() || i.pointer.any_click());
    if !active_pointer {
        return false;
    }
    let Some(pos) = ctx.input(|i| i.pointer.interact_pos()).or_else(|| ctx.pointer_hover_pos()) else {
        return false;
    };
    const CHROME_RECTS: &[&str] = &[
        "script.toolbar",
        "script.status",
        "script.console",
        "script.minimap",
        "script.tab",
        "script.tab.close",
        "script.add",
    ];
    if CHROME_RECTS.iter().filter_map(|key| rects.get(key)).any(|rect| rect.contains(pos)) {
        return true;
    }
    let popups = [
        egui::Id::new("script_run_menu"),
        egui::Id::new("script_more_menu"),
        egui::Id::new("script_document_menu"),
        egui::Id::new("script_add_menu"),
        egui::Id::new(("script_language_menu", script)),
    ];
    popups.into_iter().any(|id| egui::Popup::is_id_open(ctx, id))
        && ctx.layer_id_at(pos).is_some_and(|layer| layer.order == egui::Order::Foreground)
}

fn buf_needs_repaint(b: Option<&ScriptBuf>) -> bool {
    b.is_some_and(|b| b.checked.as_deref() != Some(b.text.as_str()))
}

/// Studio Settings > Script Editor autocomplete switches (also in the editor's
/// "Lua" dropdown): the popup builds while typing only when both allow it, a
/// manually opened popup keeps filtering as you type, and Ctrl+Space needs only
/// the master switch.
fn ac_popup_wants(enabled: bool, on_type: bool, changed: bool, manual: bool, open: bool) -> bool {
    enabled && (manual || (changed && (on_type || open)))
}

#[cfg(test)]
mod tests {
    use super::*;

    // These pure text fixtures predate the Settings menu and use four spaces;
    // keep them independent from process-global Studio settings.
    fn apply_auto_edit(prev_text: &str, prev_cursor: usize, new_text: &str, new_cursor: usize) -> Option<(String, usize)> {
        apply_auto_edit_with_unit(prev_text, prev_cursor, new_text, new_cursor, "    ")
    }

    #[test]
    fn autocomplete_switches_gate_the_popup() {
        // Master off: nothing shows, not even Ctrl+Space.
        assert!(!ac_popup_wants(false, true, true, true, false));
        assert!(!ac_popup_wants(false, true, false, true, true));
        // Master on, on-type off: typing alone never opens the popup…
        assert!(!ac_popup_wants(true, false, true, false, false));
        // …but a manually opened popup keeps filtering as you type…
        assert!(ac_popup_wants(true, false, true, false, true));
        // …and Ctrl+Space always opens it.
        assert!(ac_popup_wants(true, false, false, true, false));
        // Both on: typing opens it; idle frames don't rebuild.
        assert!(ac_popup_wants(true, true, true, false, false));
        assert!(!ac_popup_wants(true, true, false, false, false));
    }

    #[test]
    fn tokens() {
        let t = tokenize("local x = 5 -- hi\nprint(\"a\")");
        let kinds: Vec<Tok> = t
            .iter()
            .filter(|(_, k)| *k != Tok::Plain || false)
            .map(|(_, k)| *k)
            .collect();
        assert_eq!(kinds[0], Tok::Keyword);
        assert!(
            kinds.contains(&Tok::Num)
                && kinds.contains(&Tok::Comment)
                && kinds.contains(&Tok::Str)
                && kinds.contains(&Tok::Global)
        );
    }

    #[test]
    fn syntax_error_line() {
        let e = runtime::check_syntax("local a = 1\nlocal = 2\n", "Workspace.S").unwrap();
        assert_eq!(e.0, 2, "{e:?}");
    }

    #[test]
    fn autocomplete_keywords_and_stdlib() {
        let (ctx, items) = build_completions("loc", 3, &[]).unwrap();
        assert_eq!(ctx.replace_start, 0);
        assert!(items.iter().any(|i| i.label == "local" && i.kind == AcKind::Keyword));

        let (_, items) = build_completions("task.", 5, &[]).unwrap();
        assert!(items.iter().any(|i| i.label == "wait"));
        assert!(items.iter().any(|i| i.label == "spawn"));

        let (_, items) = build_completions("game:", 5, &[]).unwrap();
        assert!(items.iter().any(|i| i.label == "GetService"));
        assert!(items.iter().any(|i| i.label == "FindFirstChild"));
    }

    #[test]
    fn autocomplete_dynamic_identifiers() {
        let src = "local mySpeed = 16\nfunction jumpBoost(power)\nend\nmyS";
        let (_, items) = build_completions(src, src.len(), &[]).unwrap();
        assert!(items.iter().any(|i| i.label == "mySpeed" && i.kind == AcKind::Local));
    }

    #[test]
    fn configured_indent_handles_spaces_and_tabs() {
        let (spaced, _, _) = indent_lines_with("local a = 1\n\nlocal b = 2", 0, 30, false, "  ");
        assert_eq!(spaced, "  local a = 1\n\n  local b = 2");
        let (outdented, _, _) = indent_lines_with(&spaced, 0, spaced.len(), true, "  ");
        assert_eq!(outdented, "local a = 1\n\nlocal b = 2");
        let (tabbed, _, _) = indent_lines_with("local a = 1", 0, 11, false, "\t");
        assert_eq!(tabbed, "\tlocal a = 1");
        let (outdented, _, _) = indent_lines_with(&tabbed, 0, tabbed.len(), true, "\t");
        assert_eq!(outdented, "local a = 1");
        let (block, cursor) = apply_auto_edit_with_unit("if x then", 9, "if x then\n", 10, "\t").unwrap();
        assert_eq!(block, "if x then\n\t\nend");
        assert_eq!(cursor, 11);
    }

    #[test]
    fn auto_close_skip_and_backspace() {
        // Auto-close `(`
        let (t, c) = apply_auto_edit("print", 5, "print(", 6).unwrap();
        assert_eq!(t, "print()");
        assert_eq!(c, 6);

        // Smart skip-over `)`
        let (t, c) = apply_auto_edit("print()", 6, "print())", 7).unwrap();
        assert_eq!(t, "print()");
        assert_eq!(c, 7);

        // Smart backspace on empty `()`
        let (t, c) = apply_auto_edit("print()", 6, "print)", 5).unwrap();
        assert_eq!(t, "print");
        assert_eq!(c, 5);

        // Auto-close quotes & skip-over
        let (t, c) = apply_auto_edit("local s = ", 10, "local s = \"", 11).unwrap();
        assert_eq!(t, "local s = \"\"");
        assert_eq!(c, 11);
        let (t, c) = apply_auto_edit("local s = \"\"", 11, "local s = \"\"\"", 12).unwrap();
        assert_eq!(t, "local s = \"\"");
        assert_eq!(c, 12);
    }

    #[test]
    fn auto_close_luau_blocks() {
        // `if ... then`
        let (t, c) = apply_auto_edit("  if x then", 11, "  if x then\n", 12).unwrap();
        assert_eq!(t, "  if x then\n      \n  end");
        assert_eq!(c, 18);

        // `function foo()`
        let (t, c) = apply_auto_edit("local function foo()", 20, "local function foo()\n", 21).unwrap();
        assert_eq!(t, "local function foo()\n    \nend");
        assert_eq!(c, 25);

        // `repeat`
        let (t, c) = apply_auto_edit("repeat", 6, "repeat\n", 7).unwrap();
        assert_eq!(t, "repeat\n    \nuntil ");
        assert_eq!(c, 11);

        // Already balanced `if ... then ... end` should NOT insert another `end`
        let balanced = "if x then\nend";
        let res = apply_auto_edit("if x then\nend", 9, "if x then\n\nend", 10);
        assert!(res.is_none(), "expected no duplicate end for balanced block: {balanced}");
    }

    #[test]
    fn find_and_replace_matches() {
        let src = "local foo = Foo + foo\nprint(FOO)";
        let m_ci = find_matches_in_text(src, "foo", false);
        assert_eq!(m_ci.len(), 4);
        let m_cs = find_matches_in_text(src, "foo", true);
        assert_eq!(m_cs.len(), 2);

        let (replaced, count) = replace_all_in_text(src, "foo", "bar", false);
        assert_eq!(count, 4);
        assert_eq!(replaced, "local bar = bar + bar\nprint(bar)");

        let (replaced_cs, count_cs) = replace_all_in_text(src, "foo", "bar", true);
        assert_eq!(count_cs, 2);
        assert_eq!(replaced_cs, "local bar = Foo + bar\nprint(FOO)");
    }

    #[test]
    fn toggle_comment_single_and_multi_line() {
        let (t, lo, hi) = toggle_comment_lines("    local x = 1", 8, 8);
        assert_eq!(t, "    -- local x = 1");
        assert_eq!((lo, hi), (11, 11));

        let (t2, lo2, hi2) = toggle_comment_lines(&t, lo, hi);
        assert_eq!(t2, "    local x = 1");
        assert_eq!((lo2, hi2), (8, 8));

        let multi = "  local a = 1\n  local b = 2\n  local c = 3";
        let (tm, mlo, mhi) = toggle_comment_lines(multi, 2, 26);
        assert_eq!(tm, "  -- local a = 1\n  -- local b = 2\n  local c = 3");
        let (tm2, _, _) = toggle_comment_lines(&tm, mlo, mhi);
        assert_eq!(tm2, multi);
    }

    #[test]
    fn highlights_const_and_contextual_export() {
        let src = "export const MAX = 10
export local x = 1
export function foo()
end
export type Foo = number
local export = 5
print(m.export)";
        let toks: Vec<(&str, Tok)> = tokenize(src)
            .into_iter()
            .map(|(r, k)| (&src[r], k))
            .filter(|(s, _)| !s.trim().is_empty())
            .collect();

        // First 4 `export` occurrences (before const/local/function/type) must be Tok::Keyword.
        let export_toks: Vec<Tok> = toks
            .iter()
            .filter(|(s, _)| *s == "export")
            .map(|(_, k)| *k)
            .collect();
        assert_eq!(
            export_toks,
            vec![
                Tok::Keyword,
                Tok::Keyword,
                Tok::Keyword,
                Tok::Keyword,
                Tok::Plain,
                Tok::Plain,
            ]
        );
        assert!(toks.iter().any(|(s, k)| *s == "const" && *k == Tok::Keyword));
    }

    #[test]
    fn auto_close_if_local_while_local_and_export_function() {
        // `if local x = foo() then`
        let (t, _) = apply_auto_edit(
            "if local x = foo() then",
            23,
            "if local x = foo() then
",
            24,
        )
        .unwrap();
        assert_eq!(t, "if local x = foo() then
    
end");

        // `elseif local y = bar() then` should NOT insert another `end`
        assert!(line_block_closer("elseif local y = bar() then").is_none());

        // `while local item = next() do`
        let (t, _) = apply_auto_edit(
            "while local item = next() do",
            28,
            "while local item = next() do
",
            29,
        )
        .unwrap();
        assert_eq!(t, "while local item = next() do
    
end");

        // `export function greet(name)`
        let (t, _) = apply_auto_edit(
            "export function greet(name)",
            27,
            "export function greet(name)
",
            28,
        )
        .unwrap();
        assert_eq!(t, "export function greet(name)
    
end");

        // `if local` expression should not unbalance block_balance
        let expr_src = "local v = if local x = opt then x else 0
if ok then
end";
        assert_eq!(block_balance(expr_src), (0, 0));
    }
}
