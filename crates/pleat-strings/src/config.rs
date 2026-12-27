//! What is wrong with a settings file, a theme or a flag, and the names of the
//! keys in a shortcut.

texts! {
    problem(line, reason) = "line {line}: {reason}";
    is_not(name, expected) = "`{name}` is not {expected}";
    unknown_key(name) = "unknown key `{name}`";
    there_twice(name) = "`{name}` is there twice";
    not_a_flag(flag) = "`{flag}` is not `<key>=<value>`";
    NOT_UTF_8 = "not UTF-8";
    NO_APPEARANCE = "there is no `appearance`, `\"dark\"` or `\"light\"`";
}

// What a value has to be.
texts! {
    TRUE_OR_FALSE = "`true` or `false`";
    RELOAD = "`\"auto\"` or `\"prompt\"`";
    THEME = "the name of a theme: small letters and digits, with `.`, `_` or `-` between them";
    POLICY = "`\"digest\"` or `\"signed\"`";
    PUBLISHERS = "a list of public keys of minisign";
    MODE = "`\"disabled\"`, `\"eager\"` or `\"lazy\"`";
    DIGEST = "a SHA-256 of 64 hexadecimal digits";
    CAPABILITIES = "a list of capabilities";
    no_such_capability(expected, name) = "{expected}: there is no {name}";
    COMMAND = "the identifier of a command, or `\"\"` for none";
    TABLE = "a table";
    whole_number(unit, last) = "a whole number of {unit} from 1 to {last}";
    SECONDS = "seconds";
    DAYS = "days";
    MEGABYTES = "MB";
    ELEMENTS = "elements";
    UNITS = "units";
    APPEARANCE = "`\"dark\"` or `\"light\"`";
    TOKEN = "a token: small letters and digits, with `.`, `_` or `-` between them";
    COLOR = "a color such as `\"#e0a458\"` or, half transparent, `\"#e0a45880\"`";
    KEY_WITHOUT_NUL = "a key without U+0000";
    TEXT_WITHOUT_NUL = "a text without U+0000";
    WHOLE_NUMBER_OF_64_BITS = "a whole number of 64 bits";
    FINITE_NUMBER = "a finite number";
    nested_at_most(levels) = "nested in at most {levels} levels";
    SHORTCUT = "a shortcut such as `ctrl+shift+u`, `alt+up` or `f5`";
    SHORTCUT_WITH_SHIFT =
        "a shortcut: without `shift`, write the character that it gives, such as `ctrl+!`";
}

/// The keys, as a window shows them.
pub mod key {
    texts! {
        CTRL = "Ctrl";
        ALT = "Alt";
        SHIFT = "Shift";
        BACKSPACE = "Backspace";
        DELETE = "Delete";
        DOWN = "Down";
        END = "End";
        ENTER = "Enter";
        ESCAPE = "Esc";
        HOME = "Home";
        INSERT = "Insert";
        LEFT = "Left";
        PAGE_DOWN = "Page Down";
        PAGE_UP = "Page Up";
        RIGHT = "Right";
        SPACE = "Space";
        TAB = "Tab";
        UP = "Up";
    }
}
