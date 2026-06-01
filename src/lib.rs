pub mod diff;
pub mod parse;
pub mod render;

pub(crate) struct TypstLabel;

impl TypstLabel {
    pub(crate) fn end(text: &str) -> Option<usize> {
        if !text.starts_with('<') {
            return None;
        }

        let end = text[1..].find('>')?;
        let id = &text[1..(1 + end)];
        typst_syntax::is_valid_label_literal_id(id).then_some(end + 2)
    }

    pub(crate) fn is_only(text: &str) -> bool {
        let trimmed = text.trim();
        Self::end(trimmed).is_some_and(|end| end == trimmed.len())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct TextRange {
    pub(crate) start: usize,
    pub(crate) end: usize,
}

/// Returns true for function calls whose content body can safely carry diff
/// markup without wrapping the whole code expression.
pub(crate) fn is_trackable_func_call(content: &str) -> bool {
    is_named_markup_call(content, "figure") || is_named_markup_call(content, "footnote")
}

pub(crate) fn tracked_content_range(content: &str) -> Option<TextRange> {
    figure_caption_range(content).or_else(|| footnote_body_range(content))
}

pub(crate) fn footnote_body_range(content: &str) -> Option<TextRange> {
    let name_start = find_markup_call(content, "footnote")?;
    let mut i = name_start + "#footnote".len();
    i = skip_ws(content, i);

    if content[i..].starts_with('(') {
        i = skip_balanced(content, i, '(', ')')?;
        i = skip_ws(content, i);
    }

    bracket_body_range(content, i)
}

pub(crate) fn footnote_call_range(content: &str) -> Option<TextRange> {
    let start = find_markup_call(content, "footnote")?;
    let body = footnote_body_range(&content[start..])?;
    Some(TextRange {
        start,
        end: start + body.end + 1,
    })
}

pub(crate) fn figure_caption_range(content: &str) -> Option<TextRange> {
    if !is_named_markup_call(content, "figure") {
        return None;
    }

    let mut paren_depth = 0usize;
    let mut bracket_depth = 0usize;
    let mut i = 0;

    while i < content.len() {
        let ch = content[i..].chars().next().unwrap();
        let ch_len = ch.len_utf8();

        if ch == '"' {
            i = skip_string(content, i);
            continue;
        }

        if ch == '(' {
            paren_depth += 1;
        } else if ch == ')' {
            paren_depth = paren_depth.saturating_sub(1);
        } else if ch == '[' {
            bracket_depth += 1;
        } else if ch == ']' {
            bracket_depth = bracket_depth.saturating_sub(1);
        } else if paren_depth == 1
            && bracket_depth == 0
            && content[i..].starts_with("caption")
            && is_ident_boundary(content, i, "caption")
        {
            let mut j = i + "caption".len();
            j = skip_ws(content, j);
            if content[j..].starts_with(':') {
                j += 1;
                j = skip_ws(content, j);
                return bracket_body_range(content, j)
                    .or_else(|| figure_caption_body_range(content, j));
            }
        }

        i += ch_len;
    }

    None
}

fn figure_caption_body_range(content: &str, caption_value_start: usize) -> Option<TextRange> {
    let value = &content[caption_value_start..];
    if !value.starts_with("figure.caption") {
        return None;
    }

    let after_name = caption_value_start + "figure.caption".len();
    if !content[after_name..]
        .chars()
        .next()
        .is_some_and(|ch| ch == '(' || ch.is_whitespace())
    {
        return None;
    }

    let mut i = skip_ws(content, after_name);
    if !content[i..].starts_with('(') {
        return None;
    }

    i += 1;
    while i < content.len() {
        let ch = content[i..].chars().next().unwrap();
        let ch_len = ch.len_utf8();

        if ch == '\\' {
            i += ch_len;
            if i < content.len() {
                i += content[i..].chars().next().unwrap().len_utf8();
            }
            continue;
        }

        if ch == '"' {
            i = skip_string(content, i);
            continue;
        }

        if ch == '[' {
            return bracket_body_range(content, i);
        }

        if ch == '(' {
            i = skip_balanced(content, i, '(', ')')?;
            continue;
        }

        if ch == ')' {
            return None;
        }

        i += ch_len;
    }

    None
}

fn is_named_markup_call(content: &str, name: &str) -> bool {
    find_markup_call(content, name).is_some()
}

fn find_markup_call(content: &str, name: &str) -> Option<usize> {
    let needle = format!("#{name}");
    let mut search_start = 0;
    while let Some(offset) = content[search_start..].find(&needle) {
        let start = search_start + offset;
        if is_ident_boundary(content, start + 1, name) {
            return Some(start);
        }
        search_start = start + needle.len();
    }
    None
}

fn is_ident_boundary(content: &str, name_start: usize, name: &str) -> bool {
    let before_ok = content[..name_start]
        .chars()
        .next_back()
        .is_none_or(|ch| !is_ident_char(ch));
    let after = name_start + name.len();
    let after_ok = content[after..]
        .chars()
        .next()
        .is_none_or(|ch| !is_ident_char(ch));
    before_ok && after_ok
}

fn is_ident_char(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || ch == '-' || ch == '_'
}

fn skip_ws(content: &str, mut i: usize) -> usize {
    while i < content.len() {
        let ch = content[i..].chars().next().unwrap();
        if !ch.is_whitespace() {
            break;
        }
        i += ch.len_utf8();
    }
    i
}

fn bracket_body_range(content: &str, bracket_start: usize) -> Option<TextRange> {
    if !content[bracket_start..].starts_with('[') {
        return None;
    }
    let end = skip_balanced(content, bracket_start, '[', ']')?;
    Some(TextRange {
        start: bracket_start + 1,
        end: end - 1,
    })
}

fn skip_balanced(content: &str, start: usize, open: char, close: char) -> Option<usize> {
    let mut i = start;
    let mut depth = 0i32;

    while i < content.len() {
        let ch = content[i..].chars().next().unwrap();
        let ch_len = ch.len_utf8();

        if ch == '\\' {
            i += ch_len;
            if i < content.len() {
                i += content[i..].chars().next().unwrap().len_utf8();
            }
            continue;
        }

        if ch == '"' {
            i = skip_string(content, i);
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

fn skip_string(content: &str, start: usize) -> usize {
    let mut i = start + 1;
    while i < content.len() {
        let ch = content[i..].chars().next().unwrap();
        let ch_len = ch.len_utf8();
        i += ch_len;
        if ch == '\\' {
            if i < content.len() {
                i += content[i..].chars().next().unwrap().len_utf8();
            }
        } else if ch == '"' {
            break;
        }
    }
    i
}

/// A block-level element extracted from a Typst document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Block {
    Paragraph {
        source_text: String,
    },
    Heading {
        depth: usize,
        body_text: String,
    },
    ListItem {
        body_text: String,
    },
    EnumItem {
        number: Option<usize>,
        body_text: String,
    },
    TermItem {
        term: String,
        description: String,
    },
    /// Atomic: not diffed internally.
    RawBlock {
        content: String,
    },
    /// Atomic: not diffed internally.
    Equation {
        block: bool,
        content: String,
    },
    /// Atomic: not diffed internally.
    FuncCall {
        content: String,
    },
    Parbreak,
}

impl Block {
    /// Returns a signature string used for block-level alignment.
    pub fn signature(&self) -> String {
        match self {
            Block::Paragraph { source_text } => format!("P:{source_text}"),
            Block::Heading { depth, body_text } => format!("H{depth}:{body_text}"),
            Block::ListItem { body_text } => format!("LI:{body_text}"),
            Block::EnumItem { number, body_text } => {
                format!(
                    "EI{}:{body_text}",
                    number.map_or("?".into(), |n| n.to_string())
                )
            }
            Block::TermItem { term, description } => format!("TI:{term}:{description}"),
            Block::RawBlock { content } => format!("RAW:{content}"),
            Block::Equation { block, content } => format!("EQ{block}:{content}"),
            Block::FuncCall { content } => format!("FC:{content}"),
            Block::Parbreak => "PB".into(),
        }
    }

    /// Returns the `BlockKind` of this block.
    pub fn kind(&self) -> BlockKind {
        match self {
            Block::Paragraph { .. } => BlockKind::Paragraph,
            Block::Heading { depth, .. } => BlockKind::Heading { depth: *depth },
            Block::ListItem { .. } => BlockKind::ListItem,
            Block::EnumItem { number, .. } => BlockKind::EnumItem { number: *number },
            Block::TermItem { .. } => BlockKind::TermItem,
            Block::FuncCall { content } if is_trackable_func_call(content) => BlockKind::FuncCall,
            Block::RawBlock { .. } | Block::Equation { .. } | Block::FuncCall { .. } => {
                BlockKind::Atomic
            }
            Block::Parbreak => BlockKind::Parbreak,
        }
    }

    /// Returns the text content used for word-level diffing.
    pub fn diff_text(&self) -> Option<String> {
        match self {
            Block::Paragraph { source_text } => Some(source_text.clone()),
            Block::Heading { body_text, .. } => Some(body_text.clone()),
            Block::ListItem { body_text } => Some(body_text.clone()),
            Block::EnumItem { body_text, .. } => Some(body_text.clone()),
            Block::TermItem { term, description } => Some(format!("{term}: {description}")),
            Block::FuncCall { content } if is_trackable_func_call(content) => Some(content.clone()),
            _ => None,
        }
    }

    /// Returns true if this block should be treated as atomic (no word-level diff).
    pub fn is_atomic(&self) -> bool {
        matches!(
            self,
            Block::Paragraph { source_text } if TypstLabel::is_only(source_text)
        ) || match self {
            Block::RawBlock { .. } | Block::Equation { .. } | Block::Parbreak => true,
            Block::FuncCall { content } => !is_trackable_func_call(content),
            _ => false,
        }
    }
}

/// The kind of block, used to determine if two blocks can be merged into a Modified result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BlockKind {
    Paragraph,
    Heading { depth: usize },
    ListItem,
    EnumItem { number: Option<usize> },
    TermItem,
    FuncCall,
    Atomic,
    Parbreak,
}

/// Result of diffing two documents at the block level.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiffResult {
    Unchanged(Block),
    Added(Block),
    Deleted(Block),
    Modified {
        kind: BlockKind,
        spans: Vec<DiffSpan>,
    },
}

/// A span within a modified block, representing equal, deleted, or inserted text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffSpan {
    pub tag: SpanTag,
    pub text: String,
}

/// Tag for a diff span.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpanTag {
    Equal,
    Deleted,
    Inserted,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_figure_caption_range_supports_figure_caption_call() {
        let source = r#"#figure(
  [body],
  caption: figure.caption(
    position: top,
    [Caption body#footnote[details]; suffix],
  ),
)"#;

        let range = figure_caption_range(source).expect("expected caption range");
        assert_eq!(
            &source[range.start..range.end],
            "Caption body#footnote[details]; suffix"
        );
    }
}
