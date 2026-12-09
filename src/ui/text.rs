//! Text layout for the agent transcript: a small Markdown renderer and a
//! style-preserving word wrapper.

use super::code;
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

pub type Seg = (String, Style);

#[derive(Clone, Copy)]
pub struct Styles {
    pub text: Style,
    pub bold: Style,
    pub italic: Style,
    pub code: Style,
    pub code_block: Style,
    /// The parts of code in a block that names its language (see `code`),
    /// and the lines of a diff.
    pub code_comment: Style,
    pub code_text: Style,
    pub code_number: Style,
    pub code_keyword: Style,
    pub code_added: Style,
    pub code_removed: Style,
    pub code_hunk: Style,
    pub heading: Style,
    pub muted: Style,
    pub bullet: Style,
}

pub fn width(s: &str) -> usize {
    UnicodeWidthStr::width(s)
}

/// Shorten to `max` columns, ending with an ellipsis when cut.
/// A line cut into pieces no wider than `max`, so that none of it is hidden.
pub fn pieces(s: &str, max: usize) -> Vec<String> {
    let max = max.max(1);
    let mut out = vec![String::new()];
    let mut used = 0;
    for c in s.chars() {
        let w = width(c.encode_utf8(&mut [0; 4]));
        if used + w > max && used > 0 {
            out.push(String::new());
            used = 0;
        }
        out.last_mut().unwrap().push(c);
        used += w;
    }
    out
}

pub fn truncate(s: &str, max: usize) -> String {
    if width(s) <= max {
        return s.to_string();
    }
    let mut out = String::new();
    let mut w = 0;
    for c in s.chars() {
        let cw = c.width().unwrap_or(0);
        if w + cw + 1 > max {
            break;
        }
        out.push(c);
        w += cw;
    }
    out.push('…');
    out
}

/// Keep the end of a string (for paths and running text), with a leading ellipsis.
pub fn truncate_left(s: &str, max: usize) -> String {
    if width(s) <= max {
        return s.to_string();
    }
    let mut kept: Vec<char> = Vec::new();
    let mut w = 0;
    for c in s.chars().rev() {
        let cw = c.width().unwrap_or(0);
        if w + cw + 1 > max {
            break;
        }
        kept.push(c);
        w += cw;
    }
    let tail: String = kept.into_iter().rev().collect();
    format!("…{tail}")
}

/// How a row of folded text follows from the row before it: it starts a
/// line of its own, or it is the rest of that row's line, which was folded
/// at a space or in the middle of a word.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Joins {
    New,
    Space,
    Tight,
}

/// A row of text as it is drawn, with what it takes to get the text back
/// out of it (see `text_between`).
#[derive(Clone, Debug)]
pub struct Row {
    pub line: Line<'static>,
    pub joins: Joins,
    /// The cells at its start that are the drawing's own (an indent, a
    /// mark), not the text's.
    pub margin: usize,
    /// The block of code it is a row of, counted from the start of the text.
    pub code: Option<usize>,
}

impl Row {
    fn new(line: Line<'static>) -> Self {
        Row { line, joins: Joins::New, margin: 0, code: None }
    }

    /// What the row says, as one string.
    pub fn text(&self) -> String {
        self.line.spans.iter().map(|s| s.content.as_ref()).collect()
    }
}

/// Word-wrap styled segments. Lines after the first get `indent` spaces.
pub fn wrap(segs: &[Seg], max: usize, indent: usize) -> Vec<Vec<Seg>> {
    wrap_joined(segs, max, indent).into_iter().map(|(line, _)| line).collect()
}

/// `wrap`, saying of each line how it follows from the one before.
pub fn wrap_joined(segs: &[Seg], max: usize, indent: usize) -> Vec<(Vec<Seg>, Joins)> {
    let max = max.max(8);
    let indent = indent.min(max / 2);
    let mut lines: Vec<(Vec<Seg>, Joins)> = vec![(Vec::new(), Joins::New)];
    let mut col = 0usize;

    // Tokens are runs of spaces or runs of non-spaces, each with one style.
    let mut tokens: Vec<(String, Style, bool)> = Vec::new();
    for (text, style) in segs {
        let mut cur = String::new();
        let mut cur_space = false;
        for c in text.chars() {
            let is_space = c == ' ';
            if !cur.is_empty() && is_space != cur_space {
                tokens.push((std::mem::take(&mut cur), *style, cur_space));
            }
            cur_space = is_space;
            cur.push(c);
        }
        if !cur.is_empty() {
            tokens.push((cur, *style, cur_space));
        }
    }

    let new_line = |lines: &mut Vec<(Vec<Seg>, Joins)>, col: &mut usize, joins: Joins| {
        lines.push((if indent > 0 { vec![(" ".repeat(indent), Style::default())] } else { Vec::new() }, joins));
        *col = indent;
    };

    for (text, style, is_space) in tokens {
        let w = width(&text);
        if is_space {
            // Spaces never start a wrapped line.
            if col + w <= max && col > if lines.len() > 1 { indent } else { 0 } {
                lines.last_mut().unwrap().0.push((text, style));
                col += w;
            } else if col + w > max {
                new_line(&mut lines, &mut col, Joins::Space);
            } else if lines.len() == 1 && col == 0 {
                // Leading indentation on the very first line is meaningful.
                lines.last_mut().unwrap().0.push((text, style));
                col += w;
            }
            continue;
        }
        if col + w <= max {
            lines.last_mut().unwrap().0.push((text, style));
            col += w;
            continue;
        }
        if w <= max - indent {
            // Drop a trailing space run before wrapping.
            let mut at_space = false;
            if let Some((last, _)) = lines.last_mut() {
                if last.last().is_some_and(|(t, _)| t.chars().all(|c| c == ' ')) && last.len() > 1 {
                    last.pop();
                    at_space = true;
                }
            }
            // (A word that follows straight on from the one before, in
            // another style, is folded with nothing between them.)
            new_line(&mut lines, &mut col, if at_space { Joins::Space } else { Joins::Tight });
            lines.last_mut().unwrap().0.push((text, style));
            col += w;
            continue;
        }
        // A word longer than a whole line: split it by characters.
        let mut piece = String::new();
        for c in text.chars() {
            let cw = c.width().unwrap_or(0);
            if col + cw > max {
                if !piece.is_empty() {
                    lines.last_mut().unwrap().0.push((std::mem::take(&mut piece), style));
                }
                new_line(&mut lines, &mut col, Joins::Tight);
            }
            piece.push(c);
            col += cw;
        }
        if !piece.is_empty() {
            lines.last_mut().unwrap().0.push((piece, style));
        }
    }
    lines
}

/// Folded lines as rows: a line after the first begins with its indent,
/// which is the drawing's own.
fn rows_of(lines: Vec<(Vec<Seg>, Joins)>, indent: usize, max: usize) -> impl Iterator<Item = Row> {
    let indent = indent.min(max.max(8) / 2);
    lines.into_iter().map(move |(segs, joins)| Row { line: to_line(segs), joins, margin: if joins == Joins::New { 0 } else { indent }, code: None })
}

fn to_line(segs: Vec<Seg>) -> Line<'static> {
    Line::from(segs.into_iter().map(|(t, s)| Span::styled(t, s)).collect::<Vec<_>>())
}

/// Inline Markdown: `code`, **bold**, *italic*.
pub fn inline(text: &str, st: &Styles, base: Style) -> Vec<Seg> {
    let chars: Vec<char> = text.chars().collect();
    let mut out: Vec<Seg> = Vec::new();
    let mut cur = String::new();
    let mut i = 0;
    let find = |from: usize, pat: &[char]| -> Option<usize> {
        (from..chars.len().saturating_sub(pat.len() - 1)).find(|&j| chars[j..j + pat.len()] == *pat)
    };
    macro_rules! flush {
        () => {
            if !cur.is_empty() {
                out.push((std::mem::take(&mut cur), base));
            }
        };
    }
    while i < chars.len() {
        let c = chars[i];
        if c == '`' {
            if let Some(end) = find(i + 1, &['`']) {
                flush!();
                out.push((chars[i + 1..end].iter().collect(), st.code));
                i = end + 1;
                continue;
            }
        }
        if c == '*' && chars.get(i + 1) == Some(&'*') {
            if let Some(end) = find(i + 2, &['*', '*']) {
                if end > i + 2 {
                    flush!();
                    let inner: String = chars[i + 2..end].iter().collect();
                    for (t, s) in inline(&inner, st, st.bold) {
                        out.push((t, if s == st.code { s } else { st.bold }));
                    }
                    i = end + 2;
                    continue;
                }
            }
        }
        if (c == '*' || c == '_') && chars.get(i + 1).is_some_and(|n| !n.is_whitespace() && *n != c) {
            let boundary_before = i == 0 || !chars[i - 1].is_alphanumeric();
            if boundary_before {
                if let Some(end) = find(i + 1, &[c]) {
                    let boundary_after = chars.get(end + 1).is_none_or(|n| !n.is_alphanumeric());
                    if end > i + 1 && !chars[end - 1].is_whitespace() && boundary_after {
                        flush!();
                        out.push((chars[i + 1..end].iter().collect(), st.italic));
                        i = end + 1;
                        continue;
                    }
                }
            }
        }
        cur.push(c);
        i += 1;
    }
    flush!();
    out
}

/// Render Markdown-ish text into wrapped, styled lines.
#[cfg(test)]
pub fn markdown(text: &str, st: &Styles, max: usize) -> Vec<Line<'static>> {
    markdown_rows(text, st, max).into_iter().map(|row| row.line).collect()
}

/// Render Markdown-ish text into wrapped, styled rows: the lines to draw,
/// each with what it takes to get its text back out.
pub fn markdown_rows(text: &str, st: &Styles, max: usize) -> Vec<Row> {
    let mut out: Vec<Row> = Vec::new();
    let mut in_code = false;
    // How many blocks of code have begun.
    let mut blocks = 0usize;
    // The language the block being drawn names, where its colors are known.
    let mut lang: Option<code::Lang> = None;
    let mut coloring = code::State::default();
    let all: Vec<&str> = text.lines().collect();
    let mut at = 0;
    while at < all.len() {
        let raw = all[at];
        at += 1;
        let trimmed = raw.trim_start();
        if trimmed.starts_with("```") {
            in_code = !in_code;
            if in_code {
                blocks += 1;
                lang = code::lang(trimmed.trim_start_matches('`'));
                coloring = code::State::default();
            }
            continue;
        }
        // A table: a row of cells, then a row of dashes, then the rows.
        if !in_code && trimmed.contains('|') {
            if let Some(aligns) = all.get(at).and_then(|next| table_rule(next)).filter(|a| a.len() == table_row(trimmed).len()) {
                let mut rows = vec![table_row(trimmed)];
                at += 1;
                while let Some(next) = all.get(at).map(|l| l.trim()).filter(|l| l.contains('|') && !l.starts_with("```")) {
                    rows.push(table_row(next));
                    at += 1;
                }
                out.extend(table(&rows, &aligns, st, max).into_iter().map(Row::new));
                continue;
            }
        }
        if in_code {
            let expanded = raw.replace('\t', "    ");
            let code = Some(blocks - 1);
            // What each character is, where the block names a language
            // whose colors are known; else all of it is drawn alike.
            let kinds = lang.as_ref().map(|lang| code::kinds(&expanded, lang, &mut coloring));
            let style_of = |i: usize| match kinds.as_ref().and_then(|k| k.get(i)) {
                None | Some(code::Kind::Plain) => st.code_block,
                Some(code::Kind::Comment) => st.code_comment,
                Some(code::Kind::Text) => st.code_text,
                Some(code::Kind::Number) => st.code_number,
                Some(code::Kind::Keyword) => st.code_keyword,
                Some(code::Kind::Added) => st.code_added,
                Some(code::Kind::Removed) => st.code_removed,
                Some(code::Kind::Hunk) => st.code_hunk,
                Some(code::Kind::Context) => st.text,
            };
            // Code is hard-wrapped so indentation and alignment survive.
            // (A row is its margin, then stretches of one color each.)
            let mut spans: Vec<Span<'static>> = vec![Span::styled("  ", st.code_block)];
            let mut w = 2;
            let mut first = true;
            for (i, c) in expanded.chars().enumerate() {
                let cw = c.width().unwrap_or(0);
                if w + cw > max.max(8) {
                    let (joins, margin) = if first { (Joins::New, 2) } else { (Joins::Tight, 4) };
                    out.push(Row { line: Line::from(std::mem::take(&mut spans)), joins, margin, code });
                    spans.push(Span::styled("    ", st.code_block));
                    w = 4;
                    first = false;
                }
                let style = style_of(i);
                match spans.last_mut().filter(|last| last.style == style) {
                    Some(last) => last.content.to_mut().push(c),
                    None => spans.push(Span::styled(c.to_string(), style)),
                }
                w += cw;
            }
            let (joins, margin) = if first { (Joins::New, 2) } else { (Joins::Tight, 4) };
            out.push(Row { line: Line::from(spans), joins, margin, code });
            continue;
        }
        if trimmed.is_empty() {
            out.push(Row::new(Line::default()));
            continue;
        }
        let lead = raw.len() - trimmed.len();
        if let Some(h) = trimmed.strip_prefix('#') {
            let h = h.trim_start_matches('#').trim();
            out.extend(rows_of(wrap_joined(&[(h.to_string(), st.heading)], max, 0), 0, max));
            continue;
        }
        if trimmed.chars().all(|c| c == '-' || c == '*' || c == '_') && trimmed.len() >= 3 {
            out.push(Row::new(Line::from(Span::styled("─".repeat(max.min(40)), st.muted))));
            continue;
        }
        if let Some(q) = trimmed.strip_prefix('>') {
            let mut segs = vec![("▏ ".to_string(), st.muted)];
            segs.extend(inline(q.trim_start(), st, st.muted));
            out.extend(rows_of(wrap_joined(&segs, max, 2), 2, max));
            continue;
        }
        let bullet = ["- ", "* ", "+ "].iter().find_map(|b| trimmed.strip_prefix(b));
        if let Some(rest) = bullet {
            let pad = " ".repeat(lead.min(12));
            let mut segs = vec![(format!("{pad}• "), st.bullet)];
            segs.extend(inline(rest, st, st.text));
            out.extend(rows_of(wrap_joined(&segs, max, lead.min(12) + 2), lead.min(12) + 2, max));
            continue;
        }
        let digits = trimmed.chars().take_while(|c| c.is_ascii_digit()).count();
        if digits > 0 && digits <= 3 && trimmed[digits..].starts_with(". ") {
            let pad = " ".repeat(lead.min(12));
            let marker = &trimmed[..digits + 2];
            let mut segs = vec![(format!("{pad}{marker}"), st.bullet)];
            segs.extend(inline(&trimmed[digits + 2..], st, st.text));
            out.extend(rows_of(wrap_joined(&segs, max, lead.min(12) + digits + 2), lead.min(12) + digits + 2, max));
            continue;
        }
        let mut segs = Vec::new();
        if lead > 0 {
            segs.push((" ".repeat(lead.min(12)), st.text));
        }
        segs.extend(inline(trimmed, st, st.text));
        out.extend(rows_of(wrap_joined(&segs, max, 0), 0, max));
    }
    // Trim blank lines at the edges.
    while out.first().is_some_and(|l| l.line.width() == 0) {
        out.remove(0);
    }
    while out.last().is_some_and(|l| l.line.width() == 0) {
        out.pop();
    }
    out
}

/// The text of a block of code in Markdown-ish text, by its number from
/// the start (as `Row::code` counts them), without the lines that fence it.
pub fn code_block(text: &str, number: usize) -> Option<String> {
    let (mut in_code, mut blocks) = (false, 0usize);
    let mut found: Vec<&str> = Vec::new();
    for raw in text.lines() {
        if raw.trim_start().starts_with("```") {
            if in_code && blocks == number + 1 {
                break;
            }
            in_code = !in_code;
            if in_code {
                blocks += 1;
            }
            continue;
        }
        if in_code && blocks == number + 1 {
            found.push(raw);
        }
    }
    (blocks > number).then(|| found.join("\n"))
}

/// The cells of `s` from `from` up to (not including) `to`, counted as a
/// terminal counts them.
fn cells(s: &str, from: usize, to: usize) -> String {
    let mut out = String::new();
    let mut at = 0usize;
    for c in s.chars() {
        let w = c.width().unwrap_or(0);
        if at >= to {
            break;
        }
        if at >= from {
            out.push(c);
        }
        at += w;
    }
    out
}

/// The text between two places in rows as they are drawn: from the cell
/// `from` of the first row to the cell `to` of the last, both included.
/// What comes out is the text, not its drawing: a line folded to fit is
/// one line again, and each row's margin is left out.
pub fn text_between(rows: &[Row], from: usize, to: usize) -> String {
    let mut out = String::new();
    let last = rows.len().saturating_sub(1);
    for (i, row) in rows.iter().enumerate() {
        let text = row.text();
        let start = if i == 0 { from.max(row.margin) } else { row.margin };
        let end = if i == last { to.saturating_add(1) } else { usize::MAX };
        let piece = cells(&text, start, end);
        let piece = if i == last { piece.as_str() } else { piece.trim_end() };
        if i > 0 {
            match row.joins {
                Joins::New => out.push('\n'),
                Joins::Space => out.push(' '),
                Joins::Tight => {}
            }
        }
        out.push_str(piece);
    }
    out
}

/// The word at a cell of a row: the cells it begins and ends at. A run of
/// what is not a space, cut at the brackets and quotes around it.
pub fn word_at(row: &Row, cell: usize) -> Option<(usize, usize)> {
    let text = row.text();
    let edge = |c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '`' | '(' | ')' | '[' | ']' | '{' | '}' | '<' | '>' | ',' | ';' | '│');
    let mut spans: Vec<(usize, usize)> = Vec::new();
    let (mut at, mut begun) = (0usize, None);
    for c in text.chars() {
        let w = c.width().unwrap_or(0);
        if edge(c) {
            if let Some(start) = begun.take() {
                spans.push((start, at.saturating_sub(1)));
            }
        } else if begun.is_none() {
            begun = Some(at);
        }
        at += w;
    }
    if let Some(start) = begun {
        spans.push((start, at.saturating_sub(1)));
    }
    spans.into_iter().find(|(start, end)| cell >= *start && cell <= *end)
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Align {
    Left,
    Center,
    Right,
}

/// The cells of one row of a table: split at each `|` that is not escaped
/// and not inside `code`, the bars at either end aside.
fn table_row(line: &str) -> Vec<String> {
    let line = line.trim();
    let line = line.strip_prefix('|').unwrap_or(line);
    let mut cells = Vec::new();
    let mut cur = String::new();
    let mut in_code = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' if chars.peek() == Some(&'|') => {
                cur.push('|');
                chars.next();
            }
            '`' => {
                in_code = !in_code;
                cur.push(c);
            }
            '|' if !in_code => cells.push(std::mem::take(&mut cur).trim().to_string()),
            _ => cur.push(c),
        }
    }
    // What follows the last bar is a cell only if there is something in it.
    if !cur.trim().is_empty() {
        cells.push(cur.trim().to_string());
    }
    cells
}

/// The row of dashes under a table's header, as how each column is
/// aligned (`:---`, `:---:`, `---:`); `None` if the line is not one.
fn table_rule(line: &str) -> Option<Vec<Align>> {
    let line = line.trim();
    if !line.contains('-') || !line.chars().all(|c| matches!(c, '|' | '-' | ':' | ' ')) {
        return None;
    }
    let cells = table_row(line);
    let mut aligns = Vec::new();
    for cell in &cells {
        let dashes = cell.trim_matches(':');
        if dashes.is_empty() || !dashes.chars().all(|c| c == '-') {
            return None;
        }
        aligns.push(match (cell.starts_with(':'), cell.ends_with(':')) {
            (true, true) => Align::Center,
            (false, true) => Align::Right,
            _ => Align::Left,
        });
    }
    (!aligns.is_empty()).then_some(aligns)
}

fn seg_width(segs: &[Seg]) -> usize {
    segs.iter().map(|(t, _)| width(t)).sum()
}

/// A table, drawn. `rows[0]` is the header. Each column is as wide as its
/// widest cell; when that is wider than `max`, the widest columns are
/// narrowed and their cells wrapped; and when there is not the room even
/// for that, each row is shown as a list of its cells under their headers.
fn table(rows: &[Vec<String>], aligns: &[Align], st: &Styles, max: usize) -> Vec<Line<'static>> {
    /// The narrowest a column whose cells are wrapped may be.
    const NARROWEST: usize = 8;
    let n = aligns.len();
    let cells: Vec<Vec<Vec<Seg>>> = rows
        .iter()
        .enumerate()
        .map(|(r, row)| (0..n).map(|c| inline(row.get(c).map(String::as_str).unwrap_or(""), st, if r == 0 { st.bold } else { st.text })).collect())
        .collect();
    let mut widths: Vec<usize> = (0..n).map(|c| cells.iter().map(|row| seg_width(&row[c])).max().unwrap_or(0).max(1)).collect();
    // "│ a │ b │": a bar and a space before each cell, a space and a bar after the last.
    let frame = 3 * n + 1;
    let least: usize = widths.iter().map(|w| (*w).min(NARROWEST)).sum();
    if frame + least > max {
        return table_as_list(&cells, st, max);
    }
    while frame + widths.iter().sum::<usize>() > max {
        let widest = (0..n).max_by_key(|&c| widths[c]).unwrap_or(0);
        widths[widest] -= 1;
    }

    let rule = |left: &str, mid: &str, right: &str| {
        let bars: Vec<String> = widths.iter().map(|w| "─".repeat(w + 2)).collect();
        Line::from(Span::styled(format!("{left}{}{right}", bars.join(mid)), st.muted))
    };
    let wrapped: Vec<Vec<Vec<Vec<Seg>>>> = cells.iter().map(|row| (0..n).map(|c| wrap(&row[c], widths[c], 0)).collect()).collect();
    // With a cell on several lines, a rule between the rows keeps them apart.
    let tall = wrapped.iter().any(|row| row.iter().any(|cell| cell.len() > 1));
    let mut out = vec![rule("┌", "┬", "┐")];
    for (r, row) in wrapped.iter().enumerate() {
        if r == 1 || (r > 1 && tall) {
            out.push(rule("├", "┼", "┤"));
        }
        let height = row.iter().map(Vec::len).max().unwrap_or(1);
        for l in 0..height {
            let mut spans = Vec::new();
            for c in 0..n {
                spans.push(Span::styled(if c == 0 { "│ " } else { " │ " }, st.muted));
                let line: &[Seg] = row[c].get(l).map(Vec::as_slice).unwrap_or(&[]);
                let spare = widths[c].saturating_sub(seg_width(line));
                let before = match aligns[c] {
                    Align::Left => 0,
                    Align::Center => spare / 2,
                    Align::Right => spare,
                };
                spans.push(Span::raw(" ".repeat(before)));
                spans.extend(line.iter().map(|(t, s)| Span::styled(t.clone(), *s)));
                spans.push(Span::raw(" ".repeat(spare - before)));
            }
            spans.push(Span::styled(" │", st.muted));
            out.push(Line::from(spans));
        }
    }
    out.push(rule("└", "┴", "┘"));
    out
}

/// A table with no room to be one: each row as its cells, one under the
/// other, each after the header of its column.
fn table_as_list(cells: &[Vec<Vec<Seg>>], st: &Styles, max: usize) -> Vec<Line<'static>> {
    let mut out = Vec::new();
    for row in cells.iter().skip(1) {
        if !out.is_empty() {
            out.push(Line::default());
        }
        for (c, cell) in row.iter().enumerate() {
            if cell.is_empty() {
                continue;
            }
            let mut segs: Vec<Seg> = cells[0][c].iter().map(|(t, _)| (t.clone(), st.muted)).collect();
            if !segs.is_empty() {
                segs.push((": ".to_string(), st.muted));
            }
            segs.extend(cell.iter().cloned());
            out.extend(wrap(&segs, max, 2).into_iter().map(to_line));
        }
    }
    out
}

/// Wrap plain styled text into rows ready to draw, each with what it
/// takes to get its text back out.
pub fn plain_rows(segs: &[Seg], max: usize, indent: usize) -> Vec<Row> {
    rows_of(wrap_joined(segs, max, indent), indent, max).collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn text_comes_back_out_of_rows_as_it_was_written() {
        let st = styles();
        // A line folded at spaces is one line again, with its spaces.
        let long = "one two three four five six seven eight nine ten eleven twelve";
        let rows = markdown_rows(long, &st, 20);
        assert!(rows.len() > 2, "it was folded: {}", rows.len());
        let last = rows.len() - 1;
        assert_eq!(text_between(&rows, 0, rows[last].line.width() - 1), long);
        // From the middle of one row to the middle of a later one.
        assert_eq!(text_between(&rows[..2], 4, 3), "two three four five");
        // A word too long for a row is put together again with nothing between.
        let rows = markdown_rows("see aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa end", &st, 12);
        let last = rows.len() - 1;
        assert_eq!(text_between(&rows, 0, rows[last].line.width() - 1), "see aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa end");
        // Code keeps its own indentation and loses the panel's; a line of it
        // folded to fit is one line again.
        let md = "Run:\n\n```sh\ncargo build --release --locked --target x86_64-unknown-linux-musl\n  indented\n```";
        let rows = markdown_rows(md, &st, 30);
        let code: Vec<Row> = rows.iter().filter(|r| r.code == Some(0)).cloned().collect();
        assert!(code.len() >= 3, "{}", code.len());
        let last = code.len() - 1;
        assert_eq!(text_between(&code, 0, code[last].line.width() - 1), "cargo build --release --locked --target x86_64-unknown-linux-musl\n  indented");
        assert_eq!(code_block(md, 0).as_deref(), Some("cargo build --release --locked --target x86_64-unknown-linux-musl\n  indented"));
        assert_eq!(code_block(md, 1), None);
        // A list's items are lines of their own; what an item folds onto is its own.
        let rows = markdown_rows("- first item that goes on for a while\n- second", &st, 16);
        let last = rows.len() - 1;
        assert_eq!(text_between(&rows, 0, rows[last].line.width() - 1), "• first item that goes on for a while\n• second");
    }

    #[test]
    fn a_word_is_found_under_a_cell() {
        let st = styles();
        let rows = markdown_rows("run `cargo test` (twice)", &st, 60);
        let text = rows[0].text();
        let at = |needle: &str| width(&text[..text.find(needle).unwrap()]);
        assert_eq!(word_at(&rows[0], at("cargo") + 1), Some((at("cargo"), at("cargo") + 4)));
        assert_eq!(word_at(&rows[0], at("twice")), Some((at("twice"), at("twice") + 4)));
        assert_eq!(word_at(&rows[0], at("cargo") - 1), None);
    }

    #[test]
    fn a_line_is_cut_into_pieces_that_fit_and_lose_nothing() {
        let line = format!("{}tail", "x".repeat(150));
        let parts = super::pieces(&line, 40);
        assert!(parts.iter().all(|p| super::width(p) <= 40), "{parts:?}");
        assert_eq!(parts.concat(), line);
        // Wide characters are not split, and an empty line stays one line.
        assert_eq!(super::pieces("日本語", 4), vec!["日本", "語"]);
        assert_eq!(super::pieces("", 10), vec![String::new()]);
    }

    use super::*;
    use ratatui::style::{Color, Modifier};

    fn styles() -> Styles {
        let s = Style::default();
        Styles {
            text: s,
            bold: s.add_modifier(Modifier::BOLD),
            italic: s.add_modifier(Modifier::ITALIC),
            code: s.fg(Color::Cyan),
            code_block: s.fg(Color::Green),
            code_comment: s.fg(Color::DarkGray),
            code_text: s.fg(Color::Yellow),
            code_number: s.fg(Color::Cyan),
            code_keyword: s.fg(Color::Magenta),
            code_added: s.fg(Color::Green),
            code_removed: s.fg(Color::Red),
            code_hunk: s.fg(Color::Cyan),
            heading: s.fg(Color::Magenta),
            muted: s.fg(Color::DarkGray),
            bullet: s.fg(Color::Blue),
        }
    }

    fn text_of(lines: &[Line]) -> Vec<String> {
        lines.iter().map(|l| l.spans.iter().map(|s| s.content.as_ref()).collect::<String>()).collect()
    }

    #[test]
    fn code_that_names_its_language_is_colored_and_not_a_character_moves() {
        let reply = "Here:\n\n```rust\nlet n = 42; // why\n\tlet s = \"a rather long piece of text that will not fit\";\n```\n\n```\nlet n = 42; // why\n```";
        let (st, plain) = (styles(), "Here:\n\n```\nlet n = 42; // why\n\tlet s = \"a rather long piece of text that will not fit\";\n```\n\n```\nlet n = 42; // why\n```");
        let (colored, as_before) = (markdown_rows(reply, &st, 30), markdown_rows(plain, &st, 30));
        // The same rows, the same text in each, the same way back out.
        assert_eq!(colored.iter().map(Row::text).collect::<Vec<_>>(), as_before.iter().map(Row::text).collect::<Vec<_>>());
        assert_eq!(colored.iter().map(|r| (r.joins, r.margin, r.code)).collect::<Vec<_>>(), as_before.iter().map(|r| (r.joins, r.margin, r.code)).collect::<Vec<_>>());
        assert_eq!(code_block(reply, 0).as_deref(), Some("let n = 42; // why\n\tlet s = \"a rather long piece of text that will not fit\";"));
        // In the block that names its language: a word, a number, a comment, each its own color.
        let first = &colored[2].line.spans;
        let colors: Vec<(&str, Style)> = first.iter().map(|s| (s.content.as_ref(), s.style)).collect();
        assert_eq!(colors, [("  ", st.code_block), ("let", st.code_keyword), (" n = ", st.code_block), ("42", st.code_number), ("; ", st.code_block), ("// why", st.code_comment)]);
        // Text folded over two rows is text on both.
        assert!(colored[4].line.spans.iter().any(|s| s.style == st.code_text) && colored[5].line.spans.iter().any(|s| s.style == st.code_text));
        // The block that names none is one stretch of one color, as it was.
        let last = colored.last().unwrap();
        assert_eq!(last.line.spans.iter().map(|s| (s.content.as_ref(), s.style)).collect::<Vec<_>>(), [("  let n = 42; // why", st.code_block)]);
    }

    #[test]
    fn wraps_on_words() {
        let lines = wrap(&[("the quick brown fox jumps".into(), Style::default())], 10, 0);
        let got: Vec<String> = lines.iter().map(|l| l.iter().map(|(t, _)| t.as_str()).collect()).collect();
        assert_eq!(got, vec!["the quick", "brown fox", "jumps"]);
    }

    #[test]
    fn inline_styles() {
        let st = styles();
        let segs = inline("run `ls -la` in **bold** and *it* 2*3*4", &st, st.text);
        assert!(segs.contains(&("ls -la".to_string(), st.code)));
        assert!(segs.contains(&("bold".to_string(), st.bold)));
        assert!(segs.contains(&("it".to_string(), st.italic)));
        assert!(segs.iter().any(|(t, _)| t.contains("2*3*4")));
    }

    #[test]
    fn markdown_blocks() {
        let st = styles();
        let lines = markdown("# Title\n\n- one\n- two\n\n```sh\necho hi\n```\ndone", &st, 40);
        assert_eq!(text_of(&lines), vec!["Title", "", "• one", "• two", "", "  echo hi", "done"]);
    }

    #[test]
    fn a_table_is_drawn_with_each_column_as_wide_as_its_widest_cell() {
        let st = styles();
        let md = "Here:\n\n| Name | Qty | Note |\n|:---|---:|:---:|\n| **Apples** | 3 | ok |\n| Figs | 120 | `a|b` |\nafter";
        let lines = markdown(md, &st, 60);
        assert_eq!(
            text_of(&lines),
            vec![
                "Here:",
                "",
                "┌────────┬─────┬──────┐",
                "│ Name   │ Qty │ Note │",
                "├────────┼─────┼──────┤",
                "│ Apples │   3 │  ok  │",
                "│ Figs   │ 120 │ a|b  │",
                "└────────┴─────┴──────┘",
                "after",
            ]
        );
        // The header is bold, and so is what a cell marks as bold; code stays code.
        let style_of = |line: usize, text: &str| lines[line].spans.iter().find(|s| s.content == text).map(|s| s.style);
        assert_eq!(style_of(3, "Name"), Some(st.bold));
        assert_eq!(style_of(5, "Apples"), Some(st.bold));
        assert_eq!(style_of(6, "a|b"), Some(st.code));
        assert_eq!(style_of(6, "Figs"), Some(st.text));
    }

    #[test]
    fn a_table_too_wide_wraps_its_widest_cells_and_one_with_no_room_becomes_a_list() {
        let st = styles();
        let md = "| Country | Why |\n|---|---|\n| Malaysia | Affordable food, housing and private healthcare |\n| Mexico | Good value |";
        let lines = markdown(md, &st, 40);
        let got = text_of(&lines);
        assert!(got.iter().all(|l| width(l) == 40), "{got:#?}");
        assert_eq!(got[3], "│ Malaysia │ Affordable food, housing  │");
        assert_eq!(got[4], "│          │ and private healthcare    │");
        // A cell on two lines: the rows are ruled apart.
        assert_eq!(got[5], "├──────────┼───────────────────────────┤");
        assert_eq!(got[6], "│ Mexico   │ Good value                │");

        // Wide characters count two columns.
        let got = text_of(&markdown("| a | b |\n|---|---|\n| 日本 | x |", &st, 40));
        assert_eq!(got[3], "│ 日本 │ x │");
        assert_eq!(width(&got[0]), width(&got[3]));

        // No room for three columns of any use: each row as a list.
        let md = "| Country | Why consider it | Main trade-off |\n|---|---|---|\n| Malaysia | Affordable food | Hot, humid climate |\n| Mexico | Good value | Safety varies |";
        let got = text_of(&markdown(md, &st, 30));
        assert_eq!(got, vec!["Country: Malaysia", "Why consider it: Affordable", "  food", "Main trade-off: Hot, humid", "  climate", "", "Country: Mexico", "Why consider it: Good value", "Main trade-off: Safety varies"]);
    }

    #[test]
    fn what_only_looks_like_a_table_is_left_as_it_is() {
        let st = styles();
        // No row of dashes: text. In a code block: code. A rule of another size: text.
        assert_eq!(text_of(&markdown("a | b\nc | d", &st, 40)), vec!["a | b", "c | d"]);
        assert_eq!(text_of(&markdown("```\n| a | b |\n|---|---|\n```", &st, 40)), vec!["  | a | b |", "  |---|---|"]);
        assert_eq!(text_of(&markdown("| a | b |\n|---|", &st, 40)), vec!["| a | b |", "|---|"]);
        // Still arriving: the header alone is text, then a table as far as
        // it has come, a last row cut short and all.
        assert_eq!(text_of(&markdown("| a | b |", &st, 40)), vec!["| a | b |"]);
        assert_eq!(text_of(&markdown("| a | b |\n|---|---|\n| one | tw", &st, 40)), vec!["┌─────┬────┐", "│ a   │ b  │", "├─────┼────┤", "│ one │ tw │", "└─────┴────┘"]);
        assert_eq!(text_of(&markdown("| a | b |\n|---|---|\n| one |", &st, 40))[3], "│ one │   │");
        // No bars at the ends, and an escaped bar inside a cell.
        assert_eq!(text_of(&markdown("a | b\n---|---\nx \\| y | z", &st, 40))[3], "│ x | y │ z │");
        assert_eq!(table_rule("| :-- | :-: | --: |"), Some(vec![Align::Left, Align::Center, Align::Right]));
        assert_eq!(table_rule("---"), Some(vec![Align::Left]));
        assert_eq!(table_rule("| a | b |"), None);
    }

    #[test]
    fn truncation() {
        assert_eq!(truncate("hello world", 8), "hello w…");
        assert_eq!(truncate_left("/a/very/long/path", 9), "…ong/path");
        assert_eq!(truncate("short", 8), "short");
    }
}
