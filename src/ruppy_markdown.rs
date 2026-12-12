//! A compact Markdown renderer for the Ruppy chat bubbles.
//!
//! Hand-written (the workspace has no Markdown crate) and deliberately
//! forgiving: Ruppy writes sloppy Markdown all the time, and the bubble
//! must never blow out over the panel edge. Everything is laid out through
//! egui's [`egui::text::LayoutJob`] with an explicit `max_width`, so a
//! 400-character unbroken token still wraps — that was the overflow bug.
//!
//! Supported:
//! * paragraphs, `#`..`######` headings, `---` horizontal rules
//! * `**bold**`, `*italic*` / `_italic_`, `***both***`, `~~strike~~`,
//!   `` `inline code` ``, `\` escapes
//! * fenced code blocks (```lang) in a mono block
//! * links `[label](https://…)` — underlined, clickable (http/https/mailto)
//! * `-` / `*` / `+` bullet lists and `1.` numbered lists (2-space indent nesting)
//! * `>` blockquotes

use std::ops::Range;

use egui::{Color32, FontFamily, FontId, Id, Rect, Stroke, Vec2, pos2};

/// The colors the renderer needs; the caller passes the Ruppy palette.
#[derive(Clone, Copy)]
pub struct Skin {
    pub text: Color32,
    pub muted: Color32,
    pub accent: Color32,
    pub accent_hi: Color32,
    pub line: Color32,
    pub code_fg: Color32,
    pub code_bg: Color32,
}

impl Skin {
    /// Ruppy's default palette.
    pub fn ruppy() -> Self {
        Self {
            text: Color32::from_rgb(0xf4, 0xf2, 0xfb),
            muted: Color32::from_rgb(0xa9, 0xa6, 0xce),
            accent: Color32::from_rgb(0xb9, 0xb5, 0xec),
            accent_hi: Color32::from_rgb(0xd9, 0xd6, 0xff),
            line: Color32::from_rgba_unmultiplied_const(0xb4, 0xb0, 0xe8, 0x26),
            code_fg: Color32::from_rgb(0xe4, 0xe2, 0xff),
            code_bg: Color32::from_rgb(0x12, 0x10, 0x26),
        }
    }
}

#[derive(Clone, Default)]
struct Span {
    text: String,
    bold: bool,
    italic: bool,
    strike: bool,
    code: bool,
    link: Option<String>,
}

enum Block {
    Heading(u8, Vec<Span>),
    Paragraph(Vec<Span>),
    CodeBlock { lang: Option<String>, code: String },
    Quote(Vec<Span>),
    Bullet { depth: u32, spans: Vec<Span> },
    Numbered { depth: u32, number: u32, spans: Vec<Span> },
    Hr,
}

// --------------------------------------------------------------- parsing
fn is_hr(line: &str) -> bool {
    let t = line.trim();
    if t.len() < 3 {
        return false;
    }
    let marker = match t.chars().next().unwrap() {
        '-' => '-',
        '*' => '*',
        '_' => '_',
        _ => return false,
    };
    t.chars().filter(|c| *c == marker).count() >= 3 && t.chars().all(|c| c == marker || c == ' ')
}

fn parse_heading(line: &str) -> Option<Block> {
    let t = line.trim_end();
    let mut level = 0usize;
    for ch in t.chars() {
        if ch == '#' {
            level += 1;
        } else {
            break;
        }
    }
    if level == 0 || level > 6 {
        return None;
    }
    let rest = t[level..].strip_prefix(' ')?;
    Some(Block::Heading(level as u8, parse_inline(rest.trim())))
}

fn parse_list_item(line: &str) -> Option<Block> {
    let indent = line.chars().take_while(|c| *c == ' ').count();
    if indent > 8 {
        return None;
    }
    let t = line.trim_start();
    for marker in ["- ", "* ", "+ "] {
        if let Some(rest) = t.strip_prefix(marker) {
            return Some(Block::Bullet {
                depth: (indent / 2) as u32,
                spans: parse_inline(rest.trim()),
            });
        }
    }
    // Numbered: 1. 2. 3. ...
    let digits: String = t.chars().take_while(|c| c.is_ascii_digit()).collect();
    if !digits.is_empty() {
        let after = &t[digits.len()..];
        if let Some(rest) = after.strip_prefix(". ").or_else(|| after.strip_prefix(") ")) {
            let number = digits.parse::<u32>().unwrap_or(1);
            return Some(Block::Numbered {
                depth: (indent / 2) as u32,
                number,
                spans: parse_inline(rest.trim()),
            });
        }
    }
    None
}

fn starts_special(line: &str) -> bool {
    let t = line.trim_start();
    t.starts_with("```")
        || t.starts_with('>')
        || parse_heading(line).is_some()
        || is_hr(line)
        || parse_list_item(line).is_some()
}

fn parse_blocks(src: &str) -> Vec<Block> {
    let lines: Vec<&str> = src.lines().collect();
    let mut blocks = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        let trimmed = line.trim();
        if trimmed.is_empty() {
            i += 1;
            continue;
        }
        // Fenced code block.
        if let Some(rest) = trimmed.strip_prefix("```") {
            let lang = rest.trim().to_string();
            let mut code_lines = Vec::new();
            i += 1;
            while i < lines.len() {
                if lines[i].trim_start().starts_with("```") {
                    i += 1;
                    break;
                }
                code_lines.push(lines[i]);
                i += 1;
            }
            blocks.push(Block::CodeBlock {
                lang: if lang.is_empty() { None } else { Some(lang) },
                code: code_lines.join("\n"),
            });
            continue;
        }
        // ATX heading.
        if let Some(h) = parse_heading(line) {
            blocks.push(h);
            i += 1;
            continue;
        }
        // Horizontal rule.
        if is_hr(line) {
            blocks.push(Block::Hr);
            i += 1;
            continue;
        }
        // Blockquote (consecutive lines).
        if line.trim_start().starts_with('>') {
            let mut buf = String::new();
            while i < lines.len() && lines[i].trim_start().starts_with('>') {
                let q = lines[i].trim_start()[1..].trim_start();
                if !buf.is_empty() {
                    buf.push(' ');
                }
                buf.push_str(q.trim_end());
                i += 1;
            }
            blocks.push(Block::Quote(parse_inline(&buf)));
            continue;
        }
        // List item (single line each).
        if let Some(item) = parse_list_item(line) {
            blocks.push(item);
            i += 1;
            continue;
        }
        // Paragraph: gather until a blank line or a special block opener.
        let mut buf = String::new();
        while i < lines.len() {
            let l = lines[i];
            if l.trim().is_empty() || starts_special(l) {
                break;
            }
            if !buf.is_empty() {
                buf.push(' ');
            }
            buf.push_str(l.trim());
            i += 1;
        }
        if !buf.is_empty() {
            blocks.push(Block::Paragraph(parse_inline(&buf)));
        }
    }
    blocks
}

/// Find `[label](url)` starting at the `[` at byte index `at`. Returns the
/// inline-parsed label, the URL, and the byte index just past `)`.
fn find_link(s: &str, at: usize) -> Option<(Vec<Span>, String, usize)> {
    let close_bracket = s[at..].find(']').map(|i| at + i)?;
    let after = &s[close_bracket + 1..];
    let after = after.strip_prefix('(')?;
    let url_end = after.find(')')?;
    let url = after[..url_end].trim().to_string();
    // No nested parens/whitespace-bearing URLs; keep it to one token.
    if url.is_empty() || url.chars().any(char::is_whitespace) {
        return None;
    }
    let label = &s[at + 1..close_bracket];
    Some((parse_inline(label), url, close_bracket + 2 + url_end + 1))
}

#[derive(Clone, Copy, Default)]
struct Ctx {
    bold: bool,
    italic: bool,
    strike: bool,
}

fn push_span(spans: &mut Vec<Span>, text: &mut String, ctx: Ctx, link: Option<String>) {
    if text.is_empty() {
        return;
    }
    spans.push(Span {
        text: std::mem::take(text),
        bold: ctx.bold,
        italic: ctx.italic,
        strike: ctx.strike,
        code: false,
        link,
    });
}

fn parse_inline(s: &str) -> Vec<Span> {
    let mut spans = Vec::new();
    let mut cur = String::new();
    let mut ctx = Ctx::default();
    let mut pos = 0usize;
    while pos < s.len() {
        let rest = &s[pos..];
        // Backslash escape.
        if let Some(tail) = rest.strip_prefix('\\') {
            if let Some(ch) = tail.chars().next() {
                if ch.is_ascii_punctuation() {
                    cur.push(ch);
                    pos += 1 + ch.len_utf8();
                    continue;
                }
            }
            cur.push('\\');
            pos += 1;
            continue;
        }
        // Inline code.
        if rest.starts_with('`') {
            push_span(&mut spans, &mut cur, ctx, None);
            let body_start = pos + 1;
            match s[body_start..].find('`') {
                Some(rel) => {
                    spans.push(Span {
                        text: s[body_start..body_start + rel].to_string(),
                        code: true,
                        ..Span::default()
                    });
                    pos = body_start + rel + 1;
                }
                None => {
                    // Unmatched backtick: render literally.
                    cur.push('`');
                    pos += 1;
                }
            }
            continue;
        }
        // Links.
        if rest.starts_with('[') {
            match find_link(s, pos) {
                Some((label_spans, url, end)) => {
                    push_span(&mut spans, &mut cur, ctx, None);
                    for mut ls in label_spans {
                        ls.link = Some(url.clone());
                        ls.bold = ls.bold || ctx.bold;
                        ls.italic = ls.italic || ctx.italic;
                        spans.push(ls);
                    }
                    pos = end;
                }
                None => {
                    cur.push('[');
                    pos += 1;
                }
            }
            continue;
        }
        // Emphasis markers.
        if rest.starts_with("***") || rest.starts_with("___") {
            push_span(&mut spans, &mut cur, ctx, None);
            ctx.bold = !ctx.bold;
            ctx.italic = !ctx.italic;
            pos += 3;
            continue;
        }
        if rest.starts_with("**") || rest.starts_with("__") {
            push_span(&mut spans, &mut cur, ctx, None);
            ctx.bold = !ctx.bold;
            pos += 2;
            continue;
        }
        if rest.starts_with("*") || rest.starts_with("_") {
            push_span(&mut spans, &mut cur, ctx, None);
            ctx.italic = !ctx.italic;
            pos += 1;
            continue;
        }
        if rest.starts_with("~~") {
            push_span(&mut spans, &mut cur, ctx, None);
            ctx.strike = !ctx.strike;
            pos += 2;
            continue;
        }
        // Plain text: consume one char.
        let ch = rest.chars().next().unwrap();
        cur.push(ch);
        pos += ch.len_utf8();
    }
    push_span(&mut spans, &mut cur, ctx, None);
    spans
}

// ------------------------------------------------------------ rendering
struct LinkMeta {
    /// Char range inside the laid-out text (inclusive_start..exclusive_end).
    range: Range<usize>,
    url: String,
}

struct Built {
    galley: std::sync::Arc<egui::text::Galley>,
    links: Vec<LinkMeta>,
}

fn safe_url(url: &str) -> bool {
    url.starts_with("https://") || url.starts_with("http://") || url.starts_with("mailto:")
}

const STREAM_FADE: std::time::Duration = std::time::Duration::from_millis(180);
const FADE_GROUP_CHARS: usize = 3;

#[derive(Clone, Copy)]
struct Arrival {
    start: usize,
    end: usize,
    at: std::time::Instant,
}

#[derive(Clone, Default)]
struct StreamArrivals {
    seen_chars: usize,
    recent: Vec<Arrival>,
}

/// Recent token ranges and their arrival times. Each SSE delta fades on its
/// own, so a delta that lands while the previous one is still fading never
/// pops in opaque and never queues behind a typewriter cursor.
#[derive(Clone)]
struct StreamReveal {
    recent: Vec<Arrival>,
    now: std::time::Instant,
}

impl StreamReveal {
    fn alpha(&self, char_index: usize) -> f32 {
        self.recent
            .iter()
            .rev()
            .find(|a| char_index >= a.start && char_index < a.end)
            .map(|a| {
                let t = (self.now.saturating_duration_since(a.at).as_secs_f32() / STREAM_FADE.as_secs_f32())
                    .clamp(0.0, 1.0);
                t * t * (3.0 - 2.0 * t)
            })
            .unwrap_or(1.0)
    }
}

fn spans_chars(spans: &[Span]) -> usize {
    spans.iter().map(|s| s.text.chars().count()).sum()
}

fn block_chars(block: &Block) -> usize {
    match block {
        Block::Heading(_, spans) | Block::Paragraph(spans) | Block::Quote(spans) => spans_chars(spans),
        Block::Bullet { spans, .. } | Block::Numbered { spans, .. } => spans_chars(spans),
        Block::CodeBlock { code, .. } => code.chars().count(),
        Block::Hr => 1,
    }
}

fn active_stream_slot() -> Id {
    Id::new("ruppy_markdown_active_stream")
}

fn stream_reveal(ui: &egui::Ui, id: Id, blocks: &[Block], streaming: bool) -> Option<StreamReveal> {
    if !streaming || !crate::motion::enabled() {
        ui.ctx().data_mut(|d| {
            d.remove_temp::<StreamArrivals>(id);
            let active = d.get_temp::<Option<Id>>(active_stream_slot()).flatten();
            if streaming || active == Some(id) {
                d.remove_temp::<Option<Id>>(active_stream_slot());
                if let Some(old) = active {
                    d.remove_temp::<StreamArrivals>(old);
                }
            }
        });
        return None;
    }
    ui.ctx().data_mut(|d| {
        let previous = d.get_temp::<Option<Id>>(active_stream_slot()).flatten();
        if previous != Some(id) {
            if let Some(old) = previous {
                d.remove_temp::<StreamArrivals>(old);
            }
            d.insert_temp(active_stream_slot(), Some(id));
        }
    });
    let char_count = blocks.iter().map(block_chars).sum::<usize>();
    if char_count == 0 {
        ui.ctx().data_mut(|d| d.remove_temp::<StreamArrivals>(id));
        return None;
    }
    let now = std::time::Instant::now();
    let recent = ui.ctx().data_mut(|d| {
        let state = d.get_temp_mut_or_default::<StreamArrivals>(id);
        if char_count < state.seen_chars {
            // Closing `**` or recognizing a block opener can reduce the number
            // of *visible* chars without removing any reply text. Clamp the
            // ranges instead of restarting the fade on already-visible words.
            state.seen_chars = char_count;
            for arrival in &mut state.recent {
                arrival.start = arrival.start.min(char_count);
                arrival.end = arrival.end.min(char_count);
            }
            state.recent.retain(|a| a.start < a.end);
        }
        if char_count > state.seen_chars {
            state.recent.push(Arrival { start: state.seen_chars, end: char_count, at: now });
            state.seen_chars = char_count;
        }
        state.recent.retain(|a| now.saturating_duration_since(a.at) < STREAM_FADE);
        if state.recent.len() > 32 {
            let keep = state.recent.split_off(state.recent.len() - 32);
            state.recent = keep;
        }
        state.recent.clone()
    });
    if recent.is_empty() {
        None
    } else {
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(16));
        crate::motion::mark_ui_anim(ui.ctx());
        Some(StreamReveal { recent, now })
    }
}

fn byte_at_char(text: &str, char_index: usize) -> usize {
    text.char_indices()
        .nth(char_index)
        .map(|(byte, _)| byte)
        .unwrap_or(text.len())
}

/// Append tiny format runs only around arrivals that are still fading. Long
/// settled prefixes/suffixes stay single runs. Every slice lands on a UTF-8
/// `char_indices` boundary, and alpha-zero glyphs reserve their real layout.
fn append_revealed(
    job: &mut egui::text::LayoutJob,
    text: &str,
    char_start: usize,
    reveal: Option<(&StreamReveal, usize)>,
    mut format: impl FnMut(f32) -> egui::text::TextFormat,
) {
    let Some((reveal, block_start)) = reveal else {
        job.append(text, 0.0, format(1.0));
        return;
    };
    let global_start = block_start + char_start;
    let char_count = text.chars().count();
    let global_end = global_start + char_count;
    let mut first = global_end;
    let mut last = global_start;
    for arrival in reveal.recent.iter().filter(|a| a.end > global_start && a.start < global_end) {
        first = first.min(arrival.start);
        last = last.max(arrival.end);
    }
    if first >= last {
        job.append(text, 0.0, format(1.0));
        return;
    }
    let local_first = first.saturating_sub(global_start).min(char_count);
    let local_last = last.saturating_sub(global_start).min(char_count);
    let byte_first = byte_at_char(text, local_first);
    let byte_last = byte_at_char(text, local_last);
    if byte_first > 0 {
        job.append(&text[..byte_first], 0.0, format(1.0));
    }
    let fading_text = &text[byte_first..byte_last];
    let boundaries: Vec<usize> = fading_text.char_indices().map(|(i, _)| i).collect();
    for (group, bytes) in boundaries.chunks(FADE_GROUP_CHARS).enumerate() {
        let from = bytes[0];
        let to = boundaries
            .get((group + 1) * FADE_GROUP_CHARS)
            .copied()
            .unwrap_or(fading_text.len());
        let char_index = global_start + local_first + group * FADE_GROUP_CHARS;
        job.append(&fading_text[from..to], 0.0, format(reveal.alpha(char_index)));
    }
    if byte_last < text.len() {
        job.append(&text[byte_last..], 0.0, format(1.0));
    }
}

fn format_for(span: &Span, base_size: f32, color: Color32, strong: bool, alpha: f32) -> egui::text::TextFormat {
    let font_id = if span.code {
        FontId::new(base_size * 0.92, FontFamily::Monospace)
    } else if span.bold {
        crate::display::bold(base_size)
    } else if strong {
        crate::display::semibold(base_size)
    } else {
        crate::display::regular(base_size)
    };
    let link = span.link.is_some();
    let mut fg = color;
    if link {
        fg = Color32::from_rgb(0xd9, 0xd6, 0xff);
    } else if span.code {
        fg = Color32::from_rgb(0xe4, 0xe2, 0xff);
    }
    fg = crate::motion::fade(fg, alpha);
    egui::text::TextFormat {
        font_id,
        color: fg,
        expand_bg: if span.code { 2.0 } else { 0.0 },
        background: if span.code {
            crate::motion::fade(Color32::from_rgb(0x12, 0x10, 0x26), alpha)
        } else {
            Color32::TRANSPARENT
        },
        italics: span.italic,
        underline: if link { Stroke::new(1.0, fg) } else { Stroke::NONE },
        strikethrough: if span.strike { Stroke::new(1.1, fg) } else { Stroke::NONE },
        ..Default::default()
    }
}

fn build_galley(
    ui: &egui::Ui,
    spans: &[Span],
    size: f32,
    max_width: f32,
    base_color: Color32,
    strong: bool,
    reveal: Option<(&StreamReveal, usize)>,
) -> Built {
    let mut job = egui::text::LayoutJob::default();
    job.wrap = egui::text::TextWrapping {
        max_width: max_width.max(40.0),
        break_anywhere: false,
        max_rows: usize::MAX,
        overflow_character: Some('…'),
    };
    job.break_on_newline = true;
    let mut links = Vec::new();
    let mut char_pos = 0usize;
    for span in spans {
        append_revealed(&mut job, &span.text, char_pos, reveal, |alpha| {
            format_for(span, size, base_color, strong, alpha)
        });
        let len = span.text.chars().count();
        if let Some(url) = &span.link {
            if safe_url(url) {
                links.push(LinkMeta { range: char_pos..char_pos + len, url: url.clone() });
            }
        }
        char_pos += len;
    }
    let galley = ui.painter().layout_job(job);
    Built { galley, links }
}

/// Allocate the vertical space for `built` on `ui`, paint it with
/// horizontal `indent` (used by quotes and lists), wire link clicks, and
/// return the allocated rect.
fn place(ui: &mut egui::Ui, built: Built, indent: f32, total_width: f32, tag: &mut usize) -> Rect {
    let size = built.galley.size();
    // Shrink to the content so short messages get tight bubbles; the wrap
    // width is still the hard cap, so a long unbroken token cannot overflow.
    let w = (size.x + indent).min(total_width).max(1.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, size.y), egui::Sense::hover());
    let origin = rect.min + Vec2::new(indent, 0.0);
    let galley = built.galley;
    ui.painter().galley(origin, galley.clone(), Color32::WHITE);
    // Link hit-areas: walk glyphs row by row, tracking the global char index.
    if !built.links.is_empty() {
        let mut per_row: Vec<(Rect, String)> = Vec::new();
        for link in &built.links {
            let mut char_i = 0usize;
            for placed in &galley.rows {
                let mut min_x: Option<f32> = None;
                let mut max_x = f32::MIN;
                for glyph in &placed.row.glyphs {
                    let gi = char_i;
                    char_i += 1;
                    if gi >= link.range.start && gi < link.range.end {
                        let gx = origin.x + placed.pos.x + glyph.pos.x;
                        min_x = Some(min_x.map_or(gx, |v: f32| v.min(gx)));
                        max_x = max_x.max(gx + glyph.advance_width);
                    }
                }
                if let Some(x0) = min_x {
                    per_row.push((
                        Rect::from_min_max(
                            pos2(x0 - 1.0, origin.y + placed.pos.y),
                            pos2(max_x + 1.0, origin.y + placed.pos.y + placed.row.size.y),
                        ),
                        link.url.clone(),
                    ));
                }
            }
        }
        for (r, url) in per_row {
            let t = *tag;
            *tag += 1;
            let resp = ui.interact(r, ui.id().with(("ruppy_md_link", t)), egui::Sense::click());
            let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
            if resp.clicked() && safe_url(&url) {
                ui.ctx().open_url(egui::OpenUrl::new_tab(url));
            }
        }
    }
    rect
}

fn heading_size(level: u8) -> f32 {
    match level {
        1 => 20.0,
        2 => 17.0,
        3 => 15.0,
        4 => 13.5,
        5 => 12.5,
        _ => 12.0,
    }
}

fn block_gap(block: &Block, index: usize) -> f32 {
    match block {
        Block::Hr => 4.0,
        Block::Bullet { .. } | Block::Numbered { .. } => 2.5,
        Block::CodeBlock { .. } => 4.0,
        Block::Heading(..) => if index == 0 { 0.0 } else { 8.0 },
        _ => if index == 0 { 0.0 } else { 6.0 },
    }
}

const CODE_HEADER_H: f32 = 22.0;

fn layout_code(
    ui: &egui::Ui,
    code: &str,
    max_width: f32,
    skin: &Skin,
    reveal: Option<(&StreamReveal, usize)>,
) -> std::sync::Arc<egui::text::Galley> {
    let mut job = egui::text::LayoutJob::default();
    job.wrap = egui::text::TextWrapping {
        max_width: (max_width - 20.0).max(40.0),
        break_anywhere: true,
        max_rows: usize::MAX,
        overflow_character: Some('…'),
    };
    job.break_on_newline = true;
    append_revealed(&mut job, code, 0, reveal, |alpha| egui::text::TextFormat {
        font_id: FontId::new(10.5, FontFamily::Monospace),
        color: crate::motion::fade(skin.code_fg, alpha),
        ..Default::default()
    });
    ui.painter().layout_job(job)
}

/// Measure the content extent that [`render`] allocates in a top-down,
/// left-aligned `Ui` (up to egui's per-widget pixel snapping). Bubbles use the
/// width to shrink-wrap and align without reserving the wrap ceiling.
pub fn measure(ui: &egui::Ui, text: &str, max_width: f32, skin: &Skin) -> Vec2 {
    fn placed(galley: &egui::text::Galley, indent: f32, total_width: f32) -> Vec2 {
        let s = galley.size();
        Vec2::new((s.x + indent).min(total_width).max(1.0), s.y)
    }

    let mut size = Vec2::ZERO;
    for (index, block) in parse_blocks(text).into_iter().enumerate() {
        // `render` allocates one widget per block; egui inserts item_spacing
        // after each one, and the explicit block gap is added on top of it.
        if index > 0 {
            size.y += ui.spacing().item_spacing.y;
        }
        size.y += block_gap(&block, index);
        let block_size = match block {
            Block::Heading(level, spans) => {
                let built = build_galley(ui, &spans, heading_size(level), max_width, skin.text, true, None);
                placed(&built.galley, 0.0, max_width)
            }
            Block::Paragraph(spans) => {
                let built = build_galley(ui, &spans, 12.5, max_width, skin.text, false, None);
                placed(&built.galley, 0.0, max_width)
            }
            Block::Quote(spans) => {
                let built = build_galley(ui, &spans, 12.5, max_width - 12.0, skin.muted, false, None);
                placed(&built.galley, 12.0, max_width)
            }
            Block::Bullet { depth, spans } => {
                let indent = depth as f32 * 14.0 + 15.0;
                let built = build_galley(ui, &spans, 12.5, max_width - indent, skin.text, false, None);
                placed(&built.galley, indent, max_width)
            }
            Block::Numbered { depth, spans, .. } => {
                let indent = depth as f32 * 14.0 + 19.0;
                let built = build_galley(ui, &spans, 12.5, max_width - indent, skin.text, false, None);
                placed(&built.galley, indent, max_width)
            }
            Block::CodeBlock { code, .. } => {
                let h = CODE_HEADER_H + 6.0 + layout_code(ui, &code, max_width, skin, None).size().y + 10.0;
                Vec2::new(max_width, h)
            }
            Block::Hr => Vec2::new(max_width, 12.0),
        };
        size.x = size.x.max(block_size.x);
        size.y += block_size.y;
    }
    size
}

/// Render `text` as Markdown inside the current ui. `max_width` is the hard
/// cap every line wraps to — the bubble can never overflow again.
///
/// While `streaming` is true, `message_id` scopes the short-lived arrival
/// fades to this reply. Finished/static replies always use the plain galley.
pub fn render(ui: &mut egui::Ui, text: &str, max_width: f32, skin: &Skin, message_id: Id, streaming: bool) {
    let blocks = parse_blocks(text);
    let reveal = stream_reveal(ui, message_id, &blocks, streaming);
    if blocks.is_empty() {
        return;
    }
    let mut link_tag = 0usize;
    let mut char_cursor = 0usize;
    for (bi, block) in blocks.into_iter().enumerate() {
        let block_start = char_cursor;
        char_cursor += block_chars(&block);
        let block_reveal = reveal.as_ref().map(|r| (r, block_start));
        let decoration_alpha = reveal.as_ref().map_or(1.0, |r| r.alpha(block_start));
        let gap = block_gap(&block, bi);
        if gap > 0.0 {
            ui.add_space(gap);
        }
        match block {
            Block::Heading(level, spans) => {
                let built = build_galley(ui, &spans, heading_size(level), max_width, skin.text, true, block_reveal);
                place(ui, built, 0.0, max_width, &mut link_tag);
            }
            Block::Paragraph(spans) => {
                let built = build_galley(ui, &spans, 12.5, max_width, skin.text, false, block_reveal);
                place(ui, built, 0.0, max_width, &mut link_tag);
            }
            Block::Quote(spans) => {
                let indent = 12.0;
                let start_y = ui.cursor().min.y;
                let built = build_galley(ui, &spans, 12.5, max_width - indent, skin.muted, false, block_reveal);
                let rect = place(ui, built, indent, max_width, &mut link_tag);
                let h = rect.height().max(14.0);
                ui.painter().rect_filled(
                    Rect::from_min_size(pos2(rect.min.x, start_y), Vec2::new(3.0, h)),
                    1.5,
                    crate::motion::fade(skin.accent.gamma_multiply(0.65), decoration_alpha),
                );
            }
            Block::Bullet { depth, spans } => {
                let indent = depth as f32 * 14.0;
                let start_y = ui.cursor().min.y;
                ui.painter().text(
                    pos2(ui.cursor().min.x + indent, start_y + 6.5),
                    egui::Align2::LEFT_CENTER,
                    "•",
                    crate::display::semibold(13.0),
                    crate::motion::fade(skin.accent, decoration_alpha),
                );
                let text_indent = indent + 15.0;
                let built = build_galley(ui, &spans, 12.5, max_width - text_indent, skin.text, false, block_reveal);
                place(ui, built, text_indent, max_width, &mut link_tag);
            }
            Block::Numbered { depth, number, spans } => {
                let indent = depth as f32 * 14.0;
                let start_y = ui.cursor().min.y;
                ui.painter().text(
                    pos2(ui.cursor().min.x + indent, start_y + 6.5),
                    egui::Align2::LEFT_CENTER,
                    format!("{number}."),
                    crate::display::semibold(11.5),
                    crate::motion::fade(skin.accent, decoration_alpha),
                );
                let text_indent = indent + 19.0;
                let built = build_galley(ui, &spans, 12.5, max_width - text_indent, skin.text, false, block_reveal);
                place(ui, built, text_indent, max_width, &mut link_tag);
            }
            Block::CodeBlock { lang, code } => {
                // Header strip: language on the left, a Copy button on the
                // right — the code is the thing you came for, so it keeps
                // the full width and the chrome stays out of the way.
                let header_h = CODE_HEADER_H;
                let code_reveal = if decoration_alpha < 1.0 { None } else { block_reveal };
                let galley = layout_code(ui, &code, max_width, skin, code_reveal);
                let parent_opacity = ui.opacity();
                ui.multiply_opacity(decoration_alpha);
                let content = galley.size();
                let block_h = header_h + 6.0 + content.y + 10.0;
                let (block, _) = ui.allocate_exact_size(Vec2::new(max_width, block_h), egui::Sense::hover());
                ui.painter().rect_filled(block, 10.0, skin.code_bg);
                ui.painter().rect_stroke(block, 10.0, Stroke::new(1.0, skin.line), egui::StrokeKind::Inside);
                // Header band: a hair lighter than the body so the strip reads.
                let band = Rect::from_min_max(block.min, pos2(block.max.x, block.min.y + header_h));
                ui.painter().rect_filled(band, 10.0, Color32::from_rgba_unmultiplied(255, 255, 255, 7));
                // Square off the band's bottom corners under the hairline.
                ui.painter().rect_filled(
                    Rect::from_min_max(pos2(band.min.x, band.min.y + header_h * 0.5), band.max),
                    0.0,
                    Color32::from_rgba_unmultiplied(255, 255, 255, 7),
                );
                ui.painter().line_segment(
                    [pos2(block.min.x + 1.0, block.min.y + header_h), pos2(block.max.x - 1.0, block.min.y + header_h)],
                    Stroke::new(1.0, skin.line),
                );
                if let Some(lang_label) = lang.as_deref().map(|l| l.to_lowercase()).filter(|l| !l.is_empty()) {
                    ui.painter().text(
                        pos2(block.min.x + 10.0, block.min.y + header_h * 0.5),
                        egui::Align2::LEFT_CENTER,
                        lang_label,
                        FontId::new(8.5, FontFamily::Monospace),
                        skin.muted,
                    );
                }
                // Copy button, fading to a check for a beat after the tap.
                let code_hash = code.bytes().fold(0xcbf29ce484222325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100000001b3));
                let copy_id = Id::new(("ruppy_code_copy", code_hash));
                let copied = ui
                    .ctx()
                    .data(|d| d.get_temp::<std::time::Instant>(copy_id))
                    .is_some_and(|t| t.elapsed().as_secs_f32() < 1.6);
                let copy_w = 66.0;
                let copy_r = Rect::from_min_max(
                    pos2(block.max.x - copy_w - 6.0, block.min.y + 3.0),
                    pos2(block.max.x - 6.0, block.min.y + header_h - 3.0),
                );
                let copy_resp = ui.interact(copy_r, copy_id, egui::Sense::click());
                let copy_hov = copy_resp.hovered();
                if copy_hov || copied {
                    ui.painter().rect_filled(copy_r, 5.0, Color32::from_rgba_unmultiplied(255, 255, 255, if copy_hov { 16 } else { 10 }));
                }
                let icon_r = Rect::from_center_size(pos2(copy_r.min.x + 9.5, copy_r.center().y), Vec2::new(12.0, 12.0));
                crate::plush::paint(
                    ui.painter(),
                    icon_r,
                    if copied { "check" } else { "copy" },
                    if copied { Color32::from_rgb(0x9b, 0xe3, 0xb1) } else { skin.accent_hi },
                );
                let copied_text = rustudio_core::i18n::t("Copied");
                let copy_text = rustudio_core::i18n::t("Copy");
                ui.painter().text(
                    pos2(copy_r.min.x + 18.0, copy_r.center().y),
                    egui::Align2::LEFT_CENTER,
                    if copied { copied_text.as_ref() } else { copy_text.as_ref() },
                    FontId::new(9.0, FontFamily::Proportional),
                    if copied { Color32::from_rgb(0x9b, 0xe3, 0xb1) } else { skin.accent_hi },
                );
                let hover = if copied {
                    rustudio_core::i18n::t("Copied to clipboard")
                } else {
                    rustudio_core::i18n::t("Copy code to clipboard")
                };
                let copy_resp = copy_resp
                    .on_hover_text(hover.as_ref())
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                if copy_resp.clicked() {
                    ui.ctx().copy_text(code.clone());
                    ui.ctx().data_mut(|d| d.insert_temp(copy_id, std::time::Instant::now()));
                    ui.ctx().request_repaint();
                }
                if copied {
                    ui.ctx().request_repaint_after(std::time::Duration::from_millis(150));
                }
                ui.painter().galley(block.min + Vec2::new(10.0, header_h + 4.0), galley, skin.code_fg);
                ui.set_opacity(parent_opacity);
            }
            Block::Hr => {
                let (rect, _) = ui.allocate_exact_size(Vec2::new(max_width, 12.0), egui::Sense::hover());
                ui.painter().line_segment(
                    [pos2(rect.min.x, rect.center().y), pos2(rect.max.x, rect.center().y)],
                    Stroke::new(1.0, crate::motion::fade(skin.line, decoration_alpha)),
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::Pos2;

    fn texts(spans: &[Span]) -> Vec<&str> {
        spans.iter().map(|s| s.text.as_str()).collect()
    }

    #[test]
    fn paragraph_collects_lines() {
        let b = parse_blocks("one\ntwo\n\nthree");
        assert_eq!(b.len(), 2);
        match &b[0] {
            Block::Paragraph(spans) => assert_eq!(texts(spans), vec!["one two"]),
            _ => panic!("expected paragraph"),
        }
    }

    #[test]
    fn heading_levels() {
        match &parse_blocks("## Title")[0] {
            Block::Heading(2, spans) => assert_eq!(texts(spans), vec!["Title"]),
            _ => panic!("expected h2"),
        }
        // No space after the #: not a heading, just a paragraph.
        assert!(matches!(parse_blocks("#nospace")[0], Block::Paragraph(_)));
    }

    #[test]
    fn fenced_code_block() {
        let b = parse_blocks("```luau\nlocal x = 1\nprint(x)\n```");
        match &b[0] {
            Block::CodeBlock { lang, code } => {
                assert_eq!(lang.as_deref(), Some("luau"));
                assert_eq!(code, "local x = 1\nprint(x)");
            }
            _ => panic!("expected code block"),
        }
    }

    #[test]
    fn bold_italic_strike_code() {
        let spans = parse_inline("a **b** *i* ~~s~~ `c`");
        let kinds: Vec<(bool, bool, bool, bool)> =
            spans.iter().map(|s| (s.bold, s.italic, s.strike, s.code)).collect();
        assert!(kinds.contains(&(true, false, false, false)));
        assert!(kinds.contains(&(false, true, false, false)));
        assert!(kinds.contains(&(false, false, true, false)));
        assert!(kinds.contains(&(false, false, false, true)));
    }

    #[test]
    fn link_parsing() {
        let spans = parse_inline("see [the docs](https://example.com) please");
        let link = spans.iter().find(|s| s.link.is_some()).expect("link span");
        assert_eq!(link.link.as_deref(), Some("https://example.com"));
        assert_eq!(link.text, "the docs");
    }

    #[test]
    fn link_rejects_whitespace_url() {
        let spans = parse_inline("[x](not a url)");
        assert!(spans.iter().all(|s| s.link.is_none()));
    }

    #[test]
    fn lists_and_numbering() {
        let b = parse_blocks("- one\n- two\n1. first\n2. second");
        assert_eq!(b.len(), 4);
        assert!(matches!(&b[2], Block::Numbered { number: 1, .. }));
        assert!(matches!(&b[3], Block::Numbered { number: 2, .. }));
    }

    #[test]
    fn blockquote_merges() {
        let b = parse_blocks("> quoted\n> lines");
        match &b[0] {
            Block::Quote(spans) => assert_eq!(texts(spans), vec!["quoted lines"]),
            _ => panic!("expected quote"),
        }
    }

    #[test]
    fn unsafe_urls_are_not_linked() {
        assert!(!safe_url("javascript:alert(1)"));
        assert!(!safe_url("file:///etc/passwd"));
        assert!(safe_url("https://example.com"));
    }

    #[test]
    fn stream_arrivals_fade_independently_without_typewriter_backlog() {
        let now = std::time::Instant::now();
        let reveal = StreamReveal {
            recent: vec![
                Arrival { start: 0, end: 4, at: now - STREAM_FADE },
                Arrival { start: 4, end: 8, at: now - STREAM_FADE / 2 },
                Arrival { start: 8, end: 12, at: now },
            ],
            now,
        };
        assert_eq!(reveal.alpha(0), 1.0, "settled text is fully opaque");
        assert!((reveal.alpha(4) - 0.5).abs() < 0.001, "mid-fade uses smoothstep");
        assert_eq!(reveal.alpha(8), 0.0, "a new delta starts transparent immediately");
    }

    #[test]
    fn reveal_slices_only_utf8_boundaries_and_preserves_the_job_text() {
        let now = std::time::Instant::now();
        let text = "A🦀é中Z";
        let reveal = StreamReveal {
            // Distinct arrival ages keep the two format runs distinct; egui
            // intentionally coalesces adjacent runs whose formats are equal.
            recent: vec![
                Arrival { start: 0, end: 3, at: now - STREAM_FADE / 2 },
                Arrival { start: 3, end: text.chars().count(), at: now },
            ],
            now,
        };
        let mut job = egui::text::LayoutJob::default();
        append_revealed(&mut job, text, 0, Some((&reveal, 0)), |alpha| egui::text::TextFormat {
            color: crate::motion::fade(Color32::WHITE, alpha),
            ..Default::default()
        });
        job.debug_sanity_check();
        assert_eq!(job.text, text);
        assert!(job.sections.len() >= 2);
    }

    #[test]
    fn reduced_motion_skips_stream_fade_and_clears_scoped_state() {
        let _pin = crate::motion::test_support::pin(false);
        let ctx = egui::Context::default();
        rustudio_engine::ti::install(&ctx);
        let id = Id::new("reduced_stream");
        ctx.data_mut(|d| d.insert_temp(id, StreamArrivals { seen_chars: 4, recent: vec![] }));
        ctx.run_ui(Default::default(), |ui| {
            assert!(stream_reveal(ui, id, &parse_blocks("Hola"), true).is_none());
        })
        .drop_without_applying_deltas();
        assert!(ctx.data(|d| d.get_temp::<StreamArrivals>(id)).is_none());
    }

    #[test]
    fn switching_or_finishing_a_stream_releases_its_scoped_state() {
        let _pin = crate::motion::test_support::pin(true);
        let ctx = egui::Context::default();
        rustudio_engine::ti::install(&ctx);
        let first = Id::new("first_stream");
        let second = Id::new("second_stream");
        ctx.run_ui(Default::default(), |ui| {
            assert!(stream_reveal(ui, first, &parse_blocks("one"), true).is_some());
            assert!(stream_reveal(ui, second, &parse_blocks("two"), true).is_some());
            assert!(ctx.data(|d| d.get_temp::<StreamArrivals>(first)).is_none());
            assert!(stream_reveal(ui, second, &parse_blocks("two"), false).is_none());
            assert!(ctx.data(|d| d.get_temp::<StreamArrivals>(second)).is_none());
            assert!(ctx.data(|d| d.get_temp::<Option<Id>>(active_stream_slot()).flatten()).is_none());
        })
        .drop_without_applying_deltas();
    }

    #[test]
    fn measure_matches_render_for_every_block_kind() {
        let _pin = crate::motion::test_support::pin(true);
        let ctx = egui::Context::default();
        rustudio_engine::ti::install(&ctx);
        let text = "# Heading\n\nShort **bold** paragraph with [a link](https://example.com).\n\n> quoted text\n> on two lines\n\n- first item\n  - nested item\n\n1. numbered item\n\n```luau\nlocal value = 42\nprint(value)\n```\n\n---\n\nFinal paragraph.";
        for width in [120.0, 260.0, 520.0] {
            for streaming in [false, true] {
                let raw = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 2_000.0))),
                    ..Default::default()
                };
                ctx.run_ui(raw, |ui| {
                    let skin = Skin::ruppy();
                    let measured = measure(ui, text, width, &skin);
                    let origin = ui.cursor().min;
                    let rendered = ui
                        .scope_builder(
                            egui::UiBuilder::new()
                                .max_rect(Rect::from_min_size(origin, Vec2::new(width, 1_800.0)))
                                .layout(egui::Layout::top_down(egui::Align::LEFT)),
                            |ui| {
                                render(ui, text, width, &skin, Id::new(("layout_test", streaming)), streaming);
                                ui.min_rect().size()
                            },
                        )
                        .inner;
                    assert!(
                        (measured.x - rendered.x).abs() <= 1.0
                            // Each block's gap and widget rect is pixel-snapped
                            // independently by egui; allow that accumulated rounding.
                            && (measured.y - rendered.y).abs() <= 8.0,
                        "width={width}, streaming={streaming}: measured={measured:?}, rendered={rendered:?}"
                    );
                    assert!(measured.x <= width + 0.5);
                    assert!(measured.y < 1_000.0, "layout must never reserve an 8192 px slab");
                }).drop_without_applying_deltas();
            }
        }
    }

    #[test]
    fn measure_short_reply_hugs_its_galley() {
        let ctx = egui::Context::default();
        rustudio_engine::ti::install(&ctx);
        ctx.run_ui(Default::default(), |ui| {
            let skin = Skin::ruppy();
            let short = measure(ui, "OK", 500.0, &skin);
            let long = measure(ui, "A considerably longer reply that needs more room.", 500.0, &skin);
            assert!(short.x < 80.0, "short text must not take the wrap ceiling: {short:?}");
            assert!(long.x > short.x);
            assert!(short.y < 30.0);
        }).drop_without_applying_deltas();
    }
}
