//! What is open at a place in a text: all that a step knows about the text
//! before it.

/// What the text at a place is in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Open {
    #[default]
    Nothing,
    /// `/* */` or `<!-- -->`.
    Comment,
    /// A comment that the line ends.
    LineComment,
    /// A string that its quote ends.
    Text,
    /// A string over several lines: a raw one of Rust, or one of TOML that three
    /// quotes end.
    LongText,
    /// A block of code in Markdown.
    Fence,
    /// A title in Markdown.
    Title,
}

const ALL: [Open; 7] = [
    Open::Nothing,
    Open::Comment,
    Open::LineComment,
    Open::Text,
    Open::LongText,
    Open::Fence,
    Open::Title,
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct State {
    pub open: Open,
    /// How many comments are open, or how many `#` or marks of a fence end what
    /// is open.
    pub count: u32,
    /// The quote, or the character of a fence, that ends what is open.
    pub quote: u8,
    /// How many arrays and tables are open.
    pub depth: u32,
    /// The place is not at the beginning of a line, for TOML and Markdown.
    pub in_line: bool,
}

impl State {
    /// The state for a mark.
    pub fn write(self) -> String {
        let Self {
            open,
            count,
            quote,
            depth,
            in_line,
        } = self;
        let open = open as u8;
        let in_line = u8::from(in_line);
        format!("{open} {count} {quote} {depth} {in_line}")
    }

    /// The state of a mark that this plugin wrote.
    pub fn read(text: &str) -> Option<Self> {
        let mut numbers = text.split(' ').map(|number| number.parse::<u32>().ok());
        let mut next = || numbers.next().flatten();
        let open = ALL.get(usize::try_from(next()?).ok()?)?;
        Some(Self {
            open: *open,
            count: next()?,
            quote: u8::try_from(next()?).ok()?,
            depth: next()?,
            in_line: next()? == 1,
        })
    }

    /// The same with nothing open.
    pub fn closed(self) -> Self {
        Self {
            open: Open::Nothing,
            count: 0,
            quote: 0,
            ..self
        }
    }
}
