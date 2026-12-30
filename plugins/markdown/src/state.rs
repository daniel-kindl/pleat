//! What goes on where a document is cut (`docs/abi/v1.md`, section 11.15).
//!
//! A part is read as a text of its own, behind some lines that open what goes on in
//! it. So the parser reads each line of a part as it reads it in the document.

use std::fmt::{self, Write as _};

/// The most quotes and items that are open at a cut. A deeper block is not cut.
pub const MOST_LEVELS: usize = 8;

/// How each kind of a block of HTML begins, in the order of its number. The last one
/// ends at an empty line.
pub const HTML: [&str; 9] = [
    "<pre>",
    "<script>",
    "<style>",
    "<textarea>",
    "<!--",
    "<?",
    "<!A",
    "<![CDATA[",
    "<p>",
];

/// What ends each kind of them, but the last one.
pub const HTML_ENDS: [&str; 8] = [
    "</pre>",
    "</script>",
    "</style>",
    "</textarea>",
    "-->",
    "?>",
    ">",
    "]]>",
];

/// The most marks of a fence, columns of a table and spaces before a fence that go on. More
/// of them are longer than a part, or than the first line of a table.
const MOST_MARKS: usize = 32 * 1024;
const MOST_COLUMNS: usize = 4_096;
const MOST_INDENT: usize = 3;
/// The highest number of an item: one has at most nine digits, and each item adds one.
const MOST_NUMBER: u64 = u32::MAX as u64;

/// A block with blocks in it that goes on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Level {
    Quote,
    /// An item of a list: with the character of its mark, how far its text is from
    /// the left, and the number of the item after it.
    Item {
        mark: u8,
        width: usize,
        next: u64,
    },
}

impl Level {
    /// Whether [`item`] can write it.
    pub fn is_valid(&self) -> bool {
        let Self::Item { mark, width, next } = self else {
            return true;
        };
        // Up to three spaces before the mark, and one to four after it.
        let widths = match mark {
            b'-' | b'+' | b'*' => 2..=8,
            b'.' | b')' => 3..=17,
            _ => return false,
        };
        widths.contains(width) && *next <= MOST_NUMBER
    }
}

/// What goes on inside the levels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Leaf {
    /// Nothing: a block begins, and maybe it `is_after` another one.
    Closed { is_after: bool },
    /// A list, whose next item begins and has this number.
    List(u64),
    /// A fenced block of code.
    Fence {
        mark: u8,
        count: usize,
        indent: usize,
    },
    /// An indented block of code.
    Code,
    /// A block of HTML of this kind.
    Html(usize),
    /// A table with so many columns, whose next row begins.
    Table(usize),
    /// A long paragraph. The part begins at a line of it or inside one.
    Words { is_line: bool },
}

impl Leaf {
    /// Whether it is one that a document can have in a part.
    pub fn is_valid(self) -> bool {
        match self {
            Self::List(next) => next <= MOST_NUMBER,
            Self::Fence {
                mark,
                count,
                indent,
            } => {
                matches!(mark, b'`' | b'~')
                    && (3..=MOST_MARKS).contains(&count)
                    && indent <= MOST_INDENT
            }
            Self::Html(kind) => kind < HTML.len(),
            Self::Table(columns) => (1..=MOST_COLUMNS).contains(&columns),
            Self::Closed { .. } | Self::Code | Self::Words { .. } => true,
        }
    }
}

/// Where a part begins in a line of code or HTML that is too long for one part.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Within {
    /// At the beginning of a line.
    Nothing,
    /// Inside a line of its text.
    Line,
    /// In the line that opens a fenced block, behind the fence.
    Opening,
    /// Behind what ends the block, on the same line.
    End,
}

/// What goes on at the beginning of a part.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct State {
    pub levels: Vec<Level>,
    pub leaf: Leaf,
    pub within: Within,
}

/// The beginning of a document.
impl Default for State {
    fn default() -> Self {
        Self {
            levels: Vec::new(),
            leaf: Leaf::Closed { is_after: false },
            within: Within::Nothing,
        }
    }
}

impl State {
    /// Whether a part can begin with it: what it opens has only some lines.
    fn is_valid(&self) -> bool {
        self.levels.len() <= MOST_LEVELS
            && self.levels.iter().all(Level::is_valid)
            && self.leaf.is_valid()
    }

    /// Reads what [`text`](Self::text) wrote. Any other text can come too, so nothing is made
    /// of its numbers before they are looked at.
    pub fn read(text: Option<&str>) -> Option<Self> {
        let mut state = Self::default();
        for word in text.unwrap_or_default().split_ascii_whitespace() {
            let kind = word.as_bytes().first()?;
            let rest = word.get(1..)?;
            let numbers = |text: &str| -> Option<(usize, u64)> {
                let (first, second) = text.split_once(':')?;
                Some((first.parse().ok()?, second.parse().ok()?))
            };
            let mark = rest.as_bytes().first().copied();
            state.leaf = match kind {
                b'q' => {
                    state.levels.push(Level::Quote);
                    continue;
                }
                b'i' => {
                    let (width, next) = numbers(rest.get(1..)?)?;
                    let mark = mark?;
                    state.levels.push(Level::Item { mark, width, next });
                    continue;
                }
                b'b' => Leaf::Closed { is_after: true },
                b'n' => Leaf::List(rest.parse().ok()?),
                b'f' => {
                    let (count, indent) = numbers(rest.get(1..)?)?;
                    let (mark, indent) = (mark?, usize::try_from(indent).ok()?);
                    Leaf::Fence {
                        mark,
                        count,
                        indent,
                    }
                }
                b'c' => Leaf::Code,
                b'h' => Leaf::Html(rest.parse().ok()?),
                b't' => Leaf::Table(rest.parse().ok()?),
                b'l' => Leaf::Words { is_line: true },
                b'w' => Leaf::Words { is_line: false },
                b'm' => {
                    state.within = Within::Line;
                    continue;
                }
                b'o' => {
                    state.within = Within::Opening;
                    continue;
                }
                b'e' => {
                    state.within = Within::End;
                    continue;
                }
                _ => return None,
            };
        }
        state.is_valid().then_some(state)
    }

    /// The text that Pleat keeps, or nothing at the beginning of a document.
    pub fn text(&self) -> Option<String> {
        let mut words: Vec<String> = Vec::new();
        words.extend(self.levels.iter().map(ToString::to_string));
        match self.leaf {
            Leaf::Closed { is_after: false } => {}
            Leaf::Closed { is_after: true } => words.push("b".to_owned()),
            Leaf::List(next) => words.push(format!("n{next}")),
            Leaf::Fence {
                mark,
                count,
                indent,
            } => words.push(format!("f{}{count}:{indent}", char::from(mark))),
            Leaf::Code => words.push("c".to_owned()),
            Leaf::Html(kind) => words.push(format!("h{kind}")),
            Leaf::Table(columns) => words.push(format!("t{columns}")),
            Leaf::Words { is_line: true } => words.push("l".to_owned()),
            Leaf::Words { is_line: false } => words.push("w".to_owned()),
        }
        match self.within {
            Within::Nothing => {}
            Within::Line => words.push("m".to_owned()),
            Within::Opening => words.push("o".to_owned()),
            Within::End => words.push("e".to_owned()),
        }
        (!words.is_empty()).then(|| words.join(" "))
    }

    /// Whether the part begins behind a block that the parts before it show.
    pub fn is_after(&self) -> bool {
        let is_fence = matches!(self.leaf, Leaf::Fence { .. });
        self.leaf == Leaf::Closed { is_after: true } || is_fence && self.within == Within::End
    }

    /// What ends the block of code or HTML.
    pub fn end(&self) -> String {
        match self.leaf {
            Leaf::Fence { mark, count, .. } => char::from(mark).to_string().repeat(count),
            Leaf::Html(kind) => HTML_ENDS.get(kind).copied().unwrap_or_default().to_owned(),
            _ => String::new(),
        }
    }

    /// The text that opens what goes on. An empty heading shows nothing and ends with
    /// its line, so what comes after it begins as the first block does.
    pub fn opening(&self) -> String {
        let mut text = String::new();
        // What each line has that belongs to the levels before.
        let mut before = String::new();
        for level in &self.levels {
            text.push_str(&before);
            match level {
                Level::Quote => {
                    text.push_str("> #\n");
                    before.push_str("> ");
                }
                Level::Item { mark, width, .. } => {
                    text.push_str(&item(*mark, *width));
                    text.push_str("#\n");
                    before.extend(std::iter::repeat_n(' ', *width));
                }
            }
        }
        match self.leaf {
            Leaf::Closed { .. } | Leaf::List(_) | Leaf::Code => {}
            Leaf::Fence {
                mark,
                count,
                indent,
            } => {
                text.push_str(&before);
                text.extend(std::iter::repeat_n(' ', indent));
                text.extend(std::iter::repeat_n(char::from(mark), count));
                // Its language, which the view does not show, goes on.
                text.push(if self.within == Within::Opening {
                    'a'
                } else {
                    '\n'
                });
            }
            Leaf::Html(kind) => {
                text.push_str(&before);
                text.push_str(HTML.get(kind).copied().unwrap_or("<p>"));
                text.push('\n');
            }
            Leaf::Table(columns) => {
                for cell in ["|a", "|-"] {
                    text.push_str(&before);
                    text.push_str(&cell.repeat(columns));
                    text.push_str("|\n");
                }
            }
            Leaf::Words { is_line } => {
                text.push_str(&before);
                text.push('a');
                text.push(if is_line { '\n' } else { ' ' });
            }
        }
        match self.within {
            Within::Nothing | Within::Opening => {}
            Within::Line => {
                text.push_str(&before);
                if self.leaf == Leaf::Code {
                    text.push_str("    ");
                }
                // The view does not show it. With it, the rest of the line neither ends the
                // block nor loses its spaces.
                text.push('a');
            }
            Within::End => {
                text.push_str(&before);
                text.push_str(&self.end());
            }
        }
        text
    }
}

impl fmt::Display for Level {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Quote => formatter.write_char('q'),
            Self::Item { mark, width, next } => {
                write!(formatter, "i{}{width}:{next}", char::from(*mark))
            }
        }
    }
}

/// A mark whose text is `width` columns from the left: at most three spaces before it
/// and one to four after it.
fn item(mark: u8, width: usize) -> String {
    let is_number = matches!(mark, b'.' | b')');
    // An item with a number has at most nine digits.
    let digits = if is_number {
        width.saturating_sub(8).clamp(1, 9)
    } else {
        0
    };
    let room = width.saturating_sub(digits + 1);
    let after = room.clamp(1, 4);
    let before = room.saturating_sub(after);
    let (space, zero) = (" ", "0");
    let mark = char::from(mark);
    format!(
        "{}{}{mark}{}",
        space.repeat(before),
        zero.repeat(digits),
        space.repeat(after)
    )
}
