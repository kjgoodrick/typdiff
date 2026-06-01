use std::fmt::Write;

use crate::{
    Block, BlockKind, DiffResult, DiffSpan, SpanTag, TypstLabel, figure_caption_range,
    footnote_body_range, footnote_call_range, is_trackable_func_call, tracked_content_range,
};

const PREAMBLE: &str = r##"#let diff-added(body) = {
  set text(fill: rgb("#0000ff"))
  underline(body)
}
#let diff-deleted(body) = {
  set text(fill: rgb("#cc0000"))
  strike(body)
}
#let diff-added-marker(n) = {
  set text(fill: rgb("#0000ff"))
  underline(str(n))
}
#let diff-deleted-marker(n) = {
  set text(fill: rgb("#cc0000"))
  str(n) + "\u{0336}"
}
"##;

/// Render a list of diff results into a compilable Typst source string.
pub fn render(results: &[DiffResult]) -> String {
    let mut out = String::new();
    out.push_str(PREAMBLE);
    out.push('\n');

    for (index, result) in results.iter().enumerate() {
        let next = results.get(index + 1);
        match result {
            DiffResult::Unchanged(block) => {
                render_block(block, &mut out);
                out.push('\n');
            }
            DiffResult::Added(block) => {
                render_added_or_deleted(block, DiffTag::Added, next, &mut out);
                out.push('\n');
            }
            DiffResult::Deleted(block) => {
                render_added_or_deleted(block, DiffTag::Deleted, next, &mut out);
                out.push('\n');
            }
            DiffResult::Modified { kind, spans } => {
                render_modified(kind, spans, next, &mut out);
                out.push('\n');
            }
        }
        // Always add a blank line between blocks (paragraph break).
        // Parbreaks are filtered out before diffing, so we insert them
        // unconditionally here instead.
        out.push('\n');
    }

    out
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DiffTag {
    Added,
    Deleted,
}

impl DiffTag {
    fn func_name(self) -> &'static str {
        match self {
            DiffTag::Added => "diff-added",
            DiffTag::Deleted => "diff-deleted",
        }
    }
}

/// Render a block unchanged.
fn render_block(block: &Block, out: &mut String) {
    match block {
        Block::Paragraph { source_text } => out.push_str(source_text),
        Block::Heading { depth, body_text } => {
            write_heading_prefix(*depth, out);
            out.push_str(body_text);
        }
        Block::ListItem { body_text } => {
            out.push_str("- ");
            out.push_str(body_text);
        }
        Block::EnumItem { number, body_text } => {
            write_enum_prefix(*number, out);
            out.push_str(body_text);
        }
        Block::TermItem { term, description } => {
            out.push_str("/ ");
            out.push_str(term);
            out.push_str(": ");
            out.push_str(description);
        }
        Block::RawBlock { content } => out.push_str(content),
        Block::Equation { content, .. } => out.push_str(content),
        Block::FuncCall { content } => out.push_str(content),
        Block::Parbreak => {} // newline added by caller
    }
}

/// Returns true if the text consists only of a Typst label `<...>`.
fn is_label_only(text: &str) -> bool {
    TypstLabel::is_only(text)
}

/// Render a block wrapped in #diff-added[...] or #diff-deleted[...].
fn render_added_or_deleted(
    block: &Block,
    tag: DiffTag,
    next: Option<&DiffResult>,
    out: &mut String,
) {
    let escape_refs = tag == DiffTag::Deleted;
    let func = tag.func_name();

    match block {
        Block::Paragraph { source_text } => {
            // Labels must be output bare so they attach to the preceding element.
            // Deleted labels are suppressed to avoid duplicates with added labels.
            if is_label_only(source_text) {
                if tag == DiffTag::Added {
                    out.push_str(source_text.trim());
                }
                return;
            }
            if footnote_call_range(source_text).is_some() {
                render_styled_content(source_text, tag, out);
                return;
            }
            if is_trackable_func_call(source_text) && next_is_label(next) {
                render_label_target_func_call(source_text, tag, out);
                return;
            }
            render_diff_wrapper(source_text, tag, out);
        }
        Block::Heading { depth, body_text } => {
            write_heading_prefix(*depth, out);
            write!(out, "#{}[{}]", func, escape_content(body_text, escape_refs)).unwrap();
        }
        Block::ListItem { body_text } => {
            out.push_str("- ");
            write!(out, "#{}[{}]", func, escape_content(body_text, escape_refs)).unwrap();
        }
        Block::EnumItem { number, body_text } => {
            write_enum_prefix(*number, out);
            write!(out, "#{}[{}]", func, escape_content(body_text, escape_refs)).unwrap();
        }
        Block::TermItem { term, description } => {
            out.push_str("/ ");
            write!(
                out,
                "#{}[{}: {}]",
                func,
                escape_content(term, escape_refs),
                escape_content(description, escape_refs)
            )
            .unwrap();
        }
        // Raw blocks and equations are content-mode; they can be wrapped.
        Block::RawBlock { content } | Block::Equation { content, .. } => {
            write!(out, "#{}[{}]", func, escape_content(content, escape_refs)).unwrap();
        }
        Block::FuncCall { content } if is_trackable_func_call(content) && next_is_label(next) => {
            render_label_target_func_call(content, tag, out);
        }
        Block::FuncCall { content }
            if figure_caption_range(content).is_some()
                && footnote_call_range(content).is_some() =>
        {
            render_diff_wrapper_with_marked_footnotes(content, tag, out);
        }
        Block::FuncCall { content } if footnote_call_range(content).is_some() => {
            render_styled_content(content, tag, out);
        }
        Block::FuncCall { content } if tracked_content_range(content).is_some() => {
            write!(out, "#{}[{}]", func, escape_content(content, escape_refs)).unwrap();
        }
        // FuncCall represents code-mode expressions (#import, #show, etc.).
        // Wrapping them in a content block would change their semantics,
        // so we output added code as-is and deleted code as comments.
        Block::FuncCall { content } => {
            if tag == DiffTag::Added {
                out.push_str(content);
            } else {
                for line in content.lines() {
                    write!(out, "// {line}").unwrap();
                    out.push('\n');
                }
                // Remove the trailing newline since the caller adds one.
                if out.ends_with('\n') {
                    out.pop();
                }
            }
        }
        Block::Parbreak => {} // paragraph breaks have no visual content to mark
    }
}

fn render_label_target_func_call(content: &str, tag: DiffTag, out: &mut String) {
    if tracked_content_range(content).is_some() {
        render_tracked_func_call_content(content, tag, out);
    } else {
        out.push_str(content);
    }
}

fn next_is_label(next: Option<&DiffResult>) -> bool {
    next.is_some_and(|result| match result {
        DiffResult::Unchanged(Block::Paragraph { source_text })
        | DiffResult::Added(Block::Paragraph { source_text }) => is_label_only(source_text),
        _ => false,
    })
}

fn render_tracked_func_call_content(content: &str, tag: DiffTag, out: &mut String) {
    if let Some(range) = tracked_content_range(content) {
        out.push_str(&content[..range.start]);
        render_styled_content(&content[range.start..range.end], tag, out);
        out.push_str(&content[range.end..]);
    } else {
        out.push_str(content);
    }
}

fn render_styled_content(text: &str, tag: DiffTag, out: &mut String) -> bool {
    let mut cursor = 0;
    let mut last_was_diff = false;
    let mut found_footnote = false;

    while cursor < text.len() {
        let Some(range) = footnote_call_range(&text[cursor..]) else {
            break;
        };
        found_footnote = true;
        let start = cursor + range.start;
        let end = cursor + range.end;

        if start > cursor {
            render_diff_wrapper(&text[cursor..start], tag, out);
        }

        render_marked_footnote_call(&text[start..end], tag, out);
        last_was_diff = false;
        cursor = end;
    }

    if cursor < text.len() {
        last_was_diff = render_diff_wrapper(&text[cursor..], tag, out);
    } else if !found_footnote {
        last_was_diff = render_diff_wrapper(text, tag, out);
    }

    last_was_diff
}

fn render_diff_wrapper(text: &str, tag: DiffTag, out: &mut String) -> bool {
    if text.is_empty() {
        return false;
    }

    let escape_refs = tag == DiffTag::Deleted;
    write!(
        out,
        "#{}[{}]",
        tag.func_name(),
        escape_content(text, escape_refs)
    )
    .unwrap();
    true
}

fn render_diff_wrapper_with_marked_footnotes(text: &str, tag: DiffTag, out: &mut String) -> bool {
    if text.is_empty() {
        return false;
    }

    write!(out, "#{}[", tag.func_name()).unwrap();
    render_content_with_marked_footnotes(text, tag, out);
    out.push(']');
    true
}

fn render_content_with_marked_footnotes(text: &str, tag: DiffTag, out: &mut String) {
    let mut cursor = 0;
    while cursor < text.len() {
        let Some(range) = footnote_call_range(&text[cursor..]) else {
            break;
        };
        let start = cursor + range.start;
        let end = cursor + range.end;

        if start > cursor {
            render_code_chunk(&text[cursor..start], tag, out);
        }

        render_marked_footnote_call(&text[start..end], tag, out);
        cursor = end;
    }

    if cursor < text.len() {
        render_code_chunk(&text[cursor..], tag, out);
    }
}

fn render_code_chunk(text: &str, tag: DiffTag, out: &mut String) {
    if tag == DiffTag::Deleted {
        out.push_str(&escape_refs_only(text));
    } else {
        out.push_str(text);
    }
}

fn render_marked_footnote_call(call_text: &str, tag: DiffTag, out: &mut String) {
    let Some(body_range) = footnote_body_range(call_text) else {
        render_diff_wrapper(call_text, tag, out);
        return;
    };

    let (func, marker_func) = match tag {
        DiffTag::Added => ("diff-added", "diff-added-marker"),
        DiffTag::Deleted => ("diff-deleted", "diff-deleted-marker"),
    };
    let escaped_body = escape_content(
        &call_text[body_range.start..body_range.end],
        tag == DiffTag::Deleted,
    );

    write!(
        out,
        "#footnote(numbering: n => {marker_func}(n))[#{func}[{escaped_body}]"
    )
    .unwrap();
    out.push_str(&call_text[body_range.end..]);
}

/// Render a modified block with per-span diff markup.
fn render_modified(
    kind: &BlockKind,
    spans: &[DiffSpan],
    next: Option<&DiffResult>,
    out: &mut String,
) {
    match kind {
        BlockKind::Heading { depth } => write_heading_prefix(*depth, out),
        BlockKind::ListItem => out.push_str("- "),
        BlockKind::EnumItem { number } => write_enum_prefix(*number, out),
        BlockKind::TermItem => out.push_str("/ "),
        BlockKind::Paragraph => {}
        BlockKind::FuncCall | BlockKind::Atomic | BlockKind::Parbreak => {}
    }
    if next_is_label(next) {
        render_spans_before_label(spans, out);
    } else {
        render_spans(spans, out);
    }
}

fn render_spans_before_label(spans: &[DiffSpan], out: &mut String) {
    let mut prev_was_diff = false;
    for span in spans {
        if span.text.is_empty() {
            continue;
        }
        match span.tag {
            SpanTag::Inserted
                if footnote_call_range(&span.text).is_none()
                    && is_trackable_func_call(&span.text) =>
            {
                render_label_target_func_call(&span.text, DiffTag::Added, out);
                prev_was_diff = false;
            }
            SpanTag::Equal => {
                if prev_was_diff && (span.text.starts_with('(') || span.text.starts_with('[')) {
                    out.push('\u{200B}');
                }
                out.push_str(&span.text);
                prev_was_diff = false;
            }
            SpanTag::Deleted => {
                if is_label_only(&span.text) {
                    continue;
                }
                prev_was_diff = render_styled_content(&span.text, DiffTag::Deleted, out);
            }
            SpanTag::Inserted => {
                if is_label_only(&span.text) {
                    out.push_str(&span.text);
                    prev_was_diff = false;
                    continue;
                }
                if footnote_call_range(&span.text).is_some() {
                    prev_was_diff = render_styled_content(&span.text, DiffTag::Added, out);
                } else if is_trackable_func_call(&span.text) {
                    render_label_target_func_call(&span.text, DiffTag::Added, out);
                    prev_was_diff = false;
                } else {
                    prev_was_diff = render_diff_wrapper(&span.text, DiffTag::Added, out);
                }
            }
        }
    }
}

/// Render diff spans with markup for deleted/inserted text.
fn render_spans(spans: &[DiffSpan], out: &mut String) {
    let mut prev_was_diff = false;
    for span in spans {
        if span.text.is_empty() {
            continue;
        }
        match span.tag {
            SpanTag::Equal => {
                // After `#diff-added[...]` or `#diff-deleted[...]`, a `(` or `[`
                // would be parsed as function arguments by Typst. Insert a
                // zero-width space to break the call syntax.
                if prev_was_diff && (span.text.starts_with('(') || span.text.starts_with('[')) {
                    out.push('\u{200B}');
                }
                out.push_str(&span.text);
                prev_was_diff = false;
            }
            SpanTag::Deleted => {
                if is_label_only(&span.text) {
                    // Nothing is emitted, so keep `prev_was_diff` tied to the
                    // last actual output.
                    continue;
                }
                prev_was_diff = render_styled_content(&span.text, DiffTag::Deleted, out);
            }
            SpanTag::Inserted => {
                if is_label_only(&span.text) {
                    out.push_str(&span.text);
                    prev_was_diff = false;
                    continue;
                }
                prev_was_diff = render_styled_content(&span.text, DiffTag::Added, out);
            }
        }
    }
}

/// Write the heading prefix (`= `, `== `, etc.).
fn write_heading_prefix(depth: usize, out: &mut String) {
    for _ in 0..depth {
        out.push('=');
    }
    out.push(' ');
}

/// Write the enum item prefix (`+ ` for auto, `{n}. ` for explicit).
fn write_enum_prefix(number: Option<usize>, out: &mut String) {
    match number {
        Some(n) => write!(out, "{}. ", n).unwrap(),
        None => out.push_str("+ "),
    }
}

/// Escape content so it can safely be placed inside a Typst content block `[...]`.
///
/// - Tracks bracket depth so that balanced `[...]` pairs are left untouched.
/// - Unbalanced `]` is escaped as `\]`.
/// - If the content ends with an odd number of backslashes, a trailing space is
///   appended to prevent the closing `]` from being interpreted as `\]`.
/// - When `escape_refs` is true, `@` and `<` are escaped and `#ref(...)` calls
///   are replaced with a human-readable placeholder. This suppresses reference
///   resolution and label creation in deleted content, where the referenced
///   label may no longer exist or would create duplicates.
pub(crate) fn escape_content(s: &str, escape_refs: bool) -> String {
    let mut result = String::with_capacity(s.len());
    let mut depth: i32 = 0;
    let mut i = 0;

    while i < s.len() {
        if escape_refs
            && s[i..].starts_with("#ref(")
            && let Some(end) = ref_call_end(s, i)
        {
            result.push_str(&deleted_ref_placeholder(&s[i..end]));
            i = end;
            continue;
        }

        let ch = s[i..].chars().next().unwrap();
        let ch_len = ch.len_utf8();
        match ch {
            '[' => {
                depth += 1;
                result.push(ch);
            }
            ']' => {
                if depth > 0 {
                    depth -= 1;
                    result.push(ch);
                } else {
                    result.push('\\');
                    result.push(']');
                }
            }
            '@' if escape_refs => {
                result.push('\\');
                result.push('@');
            }
            '<' if escape_refs => {
                result.push('\\');
                result.push('<');
            }
            _ => result.push(ch),
        }
        i += ch_len;
    }
    // If the result ends with an odd number of backslashes, the closing `]`
    // added by the caller would be interpreted as `\]` (an escaped bracket).
    // Append a space to break the escape sequence.
    let trailing_backslashes = result.chars().rev().take_while(|&c| c == '\\').count();
    if trailing_backslashes % 2 != 0 {
        result.push(' ');
    }
    result
}

fn deleted_ref_placeholder(call: &str) -> String {
    let Some(supplement) = ref_supplement(call).map(str::trim) else {
        return "[deleted reference]".to_string();
    };

    if supplement.is_empty() {
        "[deleted reference]".to_string()
    } else {
        format!("{} [deleted reference]", escape_content(supplement, true))
    }
}

fn escape_refs_only(s: &str) -> String {
    let mut result = String::with_capacity(s.len());
    let mut i = 0;

    while i < s.len() {
        if s[i..].starts_with("#ref(")
            && let Some(end) = ref_call_end(s, i)
        {
            result.push_str(&deleted_ref_placeholder(&s[i..end]));
            i = end;
            continue;
        }

        let ch = s[i..].chars().next().unwrap();
        let ch_len = ch.len_utf8();
        match ch {
            '@' => {
                result.push('\\');
                result.push('@');
            }
            '<' => {
                result.push('\\');
                result.push('<');
            }
            _ => result.push(ch),
        }
        i += ch_len;
    }

    result
}

fn ref_call_end(s: &str, start: usize) -> Option<usize> {
    let open = start + "#ref".len();
    if !s[open..].starts_with('(') {
        return None;
    }
    balanced_group_end(s, open, '(', ')')
}

fn ref_supplement(call: &str) -> Option<&str> {
    let mut search_start = 0;
    while let Some(offset) = call[search_start..].find("supplement") {
        let start = search_start + offset;
        if is_ident_boundary(call, start, "supplement") {
            let mut i = start + "supplement".len();
            i = skip_ws(call, i);
            if call[i..].starts_with(':') {
                i += 1;
                i = skip_ws(call, i);
                if call[i..].starts_with('[') {
                    let end = balanced_group_end(call, i, '[', ']')?;
                    return Some(&call[(i + 1)..(end - 1)]);
                }
            }
        }
        search_start = start + "supplement".len();
    }

    None
}

fn balanced_group_end(s: &str, start: usize, open: char, close: char) -> Option<usize> {
    if !s[start..].starts_with(open) {
        return None;
    }

    let mut i = start;
    let mut depth = 0i32;
    while i < s.len() {
        let ch = s[i..].chars().next().unwrap();
        let ch_len = ch.len_utf8();

        if ch == '\\' {
            i += ch_len;
            if i < s.len() {
                i += s[i..].chars().next().unwrap().len_utf8();
            }
            continue;
        }

        if ch == '"' {
            i = skip_string(s, i);
            continue;
        }

        if open == '(' && ch == '[' {
            i = balanced_group_end(s, i, '[', ']')?;
            continue;
        }

        if ch == open {
            depth += 1;
        } else if ch == close {
            depth -= 1;
            if depth == 0 {
                return Some(i + ch_len);
            }
        }

        i += ch_len;
    }

    None
}

fn skip_string(s: &str, start: usize) -> usize {
    let mut i = start + 1;
    while i < s.len() {
        let ch = s[i..].chars().next().unwrap();
        let ch_len = ch.len_utf8();
        i += ch_len;
        if ch == '\\' {
            if i < s.len() {
                i += s[i..].chars().next().unwrap().len_utf8();
            }
        } else if ch == '"' {
            break;
        }
    }
    i
}

fn skip_ws(s: &str, mut i: usize) -> usize {
    while i < s.len() {
        let ch = s[i..].chars().next().unwrap();
        if !ch.is_whitespace() {
            break;
        }
        i += ch.len_utf8();
    }
    i
}

fn is_ident_boundary(s: &str, name_start: usize, name: &str) -> bool {
    let before_ok = s[..name_start]
        .chars()
        .next_back()
        .is_none_or(|ch| !is_ident_char(ch));
    let after = name_start + name.len();
    let after_ok = s[after..]
        .chars()
        .next()
        .is_none_or(|ch| !is_ident_char(ch));
    before_ok && after_ok
}

fn is_ident_char(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || ch == '-' || ch == '_'
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_escape_content_no_special() {
        assert_eq!(escape_content("hello world", false), "hello world");
    }

    #[test]
    fn test_escape_content_balanced_brackets() {
        assert_eq!(escape_content("a [b] c", false), "a [b] c");
    }

    #[test]
    fn test_escape_content_unbalanced_bracket() {
        assert_eq!(escape_content("a ] b", false), "a \\] b");
    }

    #[test]
    fn test_escape_content_trailing_backslash() {
        assert_eq!(escape_content("text\\", false), "text\\ ");
    }

    #[test]
    fn test_escape_content_trailing_double_backslash() {
        assert_eq!(escape_content("text\\\\", false), "text\\\\");
    }

    #[test]
    fn test_escape_content_refs_not_escaped_by_default() {
        assert_eq!(escape_content("see @ref here", false), "see @ref here");
    }

    #[test]
    fn test_escape_content_refs_escaped_when_requested() {
        assert_eq!(escape_content("see @ref here", true), "see \\@ref here");
    }

    #[test]
    fn test_escape_content_labels_escaped_when_requested() {
        assert_eq!(escape_content("text <my-label>", true), "text \\<my-label>");
    }

    #[test]
    fn test_escape_content_ref_call_replaced_when_requested() {
        assert_eq!(
            escape_content("compare #ref(<tbl-cobalt-notes>, supplement: [])", true),
            "compare [deleted reference]"
        );
        assert_eq!(
            escape_content(
                "compare #ref(<tbl-cobalt-notes>, supplement: [Table])",
                true
            ),
            "compare Table [deleted reference]"
        );
    }

    #[test]
    fn test_is_label_only() {
        assert!(is_label_only("<my-label>"));
        assert!(is_label_only("  <my-label>  "));
        assert!(!is_label_only("text <label>"));
        assert!(!is_label_only("<a> <b>"));
        assert!(!is_label_only("no label"));
    }

    #[test]
    fn test_render_preamble() {
        let output = render(&[]);
        assert!(output.contains("#let diff-added"));
        assert!(output.contains("#let diff-deleted"));
    }

    #[test]
    fn test_render_unchanged() {
        let results = vec![DiffResult::Unchanged(Block::Paragraph {
            source_text: "Hello".into(),
        })];
        let output = render(&results);
        assert!(output.contains("\nHello\n"));
        let body = output.split("\n\n").last().unwrap();
        assert!(!body.contains("#diff-added["));
        assert!(!body.contains("#diff-deleted["));
    }

    #[test]
    fn test_render_added_paragraph() {
        let results = vec![DiffResult::Added(Block::Paragraph {
            source_text: "New text".into(),
        })];
        let output = render(&results);
        assert!(output.contains("#diff-added[New text]"));
    }

    #[test]
    fn test_render_deleted_paragraph_escapes_refs() {
        let results = vec![DiffResult::Deleted(Block::Paragraph {
            source_text: "see @old-ref here".into(),
        })];
        let output = render(&results);
        assert!(output.contains("#diff-deleted[see \\@old-ref here]"));
    }

    #[test]
    fn test_render_label_only_paragraph_not_wrapped() {
        let results = vec![DiffResult::Added(Block::Paragraph {
            source_text: "<my-label>".into(),
        })];
        let output = render(&results);
        assert!(output.contains("<my-label>"));
        assert!(!output.contains("#diff-added[<my-label>]"));
    }

    #[test]
    fn test_render_modified() {
        let results = vec![DiffResult::Modified {
            kind: BlockKind::Paragraph,
            spans: vec![
                DiffSpan {
                    tag: SpanTag::Equal,
                    text: "Hello ".into(),
                },
                DiffSpan {
                    tag: SpanTag::Deleted,
                    text: "world".into(),
                },
                DiffSpan {
                    tag: SpanTag::Inserted,
                    text: "there".into(),
                },
            ],
        }];
        let output = render(&results);
        assert!(output.contains("Hello #diff-deleted[world]#diff-added[there]"));
    }

    #[test]
    fn test_render_modified_label_bare() {
        let results = vec![DiffResult::Modified {
            kind: BlockKind::Paragraph,
            spans: vec![
                DiffSpan {
                    tag: SpanTag::Deleted,
                    text: "<old-label>".into(),
                },
                DiffSpan {
                    tag: SpanTag::Inserted,
                    text: "<new-label>".into(),
                },
            ],
        }];
        let output = render(&results);
        assert!(output.contains("<new-label>"));
        assert!(!output.contains("#diff-added[<new-label>]"));
        assert!(!output.contains("#diff-deleted[\\<old-label>]"));
    }

    #[test]
    fn test_render_skipped_deleted_label_keeps_diff_call_guard() {
        let results = vec![DiffResult::Modified {
            kind: BlockKind::Paragraph,
            spans: vec![
                DiffSpan {
                    tag: SpanTag::Deleted,
                    text: "old".into(),
                },
                DiffSpan {
                    tag: SpanTag::Deleted,
                    text: "<old-label>".into(),
                },
                DiffSpan {
                    tag: SpanTag::Equal,
                    text: "(next)".into(),
                },
            ],
        }];
        let output = render(&results);
        assert!(output.contains("#diff-deleted[old]\u{200B}(next)"));
    }
}
