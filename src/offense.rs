/// Severity level of an offense
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    Info,
    Refactor,
    Convention,
    Warning,
    Error,
    Fatal,
}

impl Severity {
    /// RuboCop JSON formatter severity name.
    pub fn name(self) -> &'static str {
        match self {
            Severity::Info => "info",
            Severity::Refactor => "refactor",
            Severity::Convention => "convention",
            Severity::Warning => "warning",
            Severity::Error => "error",
            Severity::Fatal => "fatal",
        }
    }
}

impl std::fmt::Display for Severity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let s = match self {
            Severity::Info => "I",
            Severity::Refactor => "R",
            Severity::Convention => "C",
            Severity::Warning => "W",
            Severity::Error => "E",
            Severity::Fatal => "F",
        };
        write!(f, "{}", s)
    }
}

/// Location in source code
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Location {
    pub line: u32,
    pub column: u32,
    pub last_line: u32,
    pub last_column: u32,
    /// RuboCop range length in decoded characters, not UTF-8/source bytes.
    pub length: usize,
    /// Byte range in the source. Used for cross-iteration "is this offense a
    /// descendant of an already-flagged one?" checks (mirrors RuboCop's
    /// `IgnoredNode#part_of_ignored_node?`). Defaults to `(0, 0)` for legacy
    /// `Location::new` callers that don't have offsets handy.
    pub start_byte: usize,
    pub end_byte: usize,
}

impl Location {
    pub fn new(line: u32, column: u32, last_line: u32, last_column: u32) -> Self {
        Self {
            line,
            column,
            last_line,
            last_column,
            length: if line == last_line {
                last_column.saturating_sub(column) as usize
            } else {
                0
            },
            start_byte: 0,
            end_byte: 0,
        }
    }

    /// Create a Location from byte offsets and source code.
    ///
    /// When the range spans multiple lines, `last_column` is clamped to the end
    /// of the start line. This matches RuboCop's `expect_offense` format which
    /// only highlights a single line; our test fixtures capture `column_end` as
    /// the end of that single-line highlight.
    pub fn from_offsets(source: &str, start_offset: usize, end_offset: usize) -> Self {
        let (start_line, start_col) = offset_to_line_col(source, start_offset);
        let (end_line, end_col) = offset_to_line_col(source, end_offset);
        let last_column = if start_offset == end_offset {
            // Zero-width range: RuboCop's `expect_offense` marks a `^` which is
            // always at least 1 column wide, so report last_column = col + 1.
            start_col + 1
        } else if end_line != start_line {
            let bytes = source.as_bytes();
            let mut i = start_offset;
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            let col_at_nl = offset_to_line_col(source, i).1;
            // If the range starts AT a newline and ends past it, the newline
            // char itself counts as one display column in expect_offense output.
            if start_offset == i && end_offset > i {
                col_at_nl + 1
            } else {
                col_at_nl
            }
        } else {
            end_col
        };
        Self {
            line: start_line,
            column: start_col,
            last_line: end_line,
            last_column,
            length: source
                .get(start_offset..end_offset)
                .map(|range| range.chars().count())
                .unwrap_or_else(|| end_offset.saturating_sub(start_offset)),
            start_byte: start_offset,
            end_byte: end_offset,
        }
    }
}

/// Convert a byte offset to (line, column) - line is 1-indexed, column is 0-indexed (RuboCop convention)
fn offset_to_line_col(source: &str, offset: usize) -> (u32, u32) {
    let mut line = 1u32;
    let mut col = 0u32;

    for (i, ch) in source.char_indices() {
        if i >= offset {
            break;
        }
        if ch == '\n' {
            line += 1;
            col = 0;
        } else {
            col += 1;
        }
    }

    (line, col)
}

/// A single text edit: replace bytes [start_offset..end_offset) with replacement.
#[derive(Debug, Clone)]
pub struct Edit {
    pub start_offset: usize,
    pub end_offset: usize,
    pub replacement: String,
}

/// A correction attached to an offense.
#[derive(Debug, Clone)]
pub struct Correction {
    pub edits: Vec<Edit>,
}

impl Correction {
    /// Single replacement: replace bytes [start..end) with text.
    pub fn replace(start: usize, end: usize, text: impl Into<String>) -> Self {
        Self {
            edits: vec![Edit {
                start_offset: start,
                end_offset: end,
                replacement: text.into(),
            }],
        }
    }

    /// Zero-width insert at offset.
    pub fn insert(offset: usize, text: impl Into<String>) -> Self {
        Self {
            edits: vec![Edit {
                start_offset: offset,
                end_offset: offset,
                replacement: text.into(),
            }],
        }
    }

    /// Delete bytes [start..end).
    pub fn delete(start: usize, end: usize) -> Self {
        Self {
            edits: vec![Edit {
                start_offset: start,
                end_offset: end,
                replacement: String::new(),
            }],
        }
    }
}

/// A single offense found by a cop
#[derive(Debug, Clone)]
pub struct Offense {
    pub cop_name: String,
    pub message: String,
    pub severity: Severity,
    pub location: Location,
    pub filename: String,
    pub correction: Option<Correction>,
}

impl Offense {
    pub fn new(
        cop_name: impl Into<String>,
        message: impl Into<String>,
        severity: Severity,
        location: Location,
        filename: impl Into<String>,
    ) -> Self {
        Self {
            cop_name: cop_name.into(),
            message: message.into(),
            severity,
            location,
            filename: filename.into(),
            correction: None,
        }
    }

    /// Attach a correction to this offense.
    pub fn with_correction(mut self, correction: Correction) -> Self {
        self.correction = Some(correction);
        self
    }
}

impl std::fmt::Display for Offense {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{}:{}:{}: {}: {}: {}",
            self.filename,
            self.location.line,
            self.location.column,
            self.severity,
            self.cop_name,
            self.message
        )
    }
}
