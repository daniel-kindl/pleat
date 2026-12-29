//! The panel of the bundled plugin that searches, and what went wrong with a
//! search.

// The panel.
texts! {
    TITLE = "Search";
    IN_FOLDERS = "In: folders of the window";
    IN_DOCUMENT = "In: this document";
    regular_expression(mark) = "{mark} Regular expression";
    match_case(mark) = "{mark} Match case";
    PREVIOUS_PAGE = "Previous page";
    NEXT_PAGE = "Next page";
    page(first, last, count) = "{first}\u{2013}{last} of {count}";
}

// What a search found and how far it is.
texts! {
    RESULT = "result";
    RESULTS = "results";
    FILE = "file";
    FILES = "files";
    searching(count) = "Searching\u{2026} {count}";
    NO_RESULTS = "No results";
    count_in_files(count, files) = "{count} in {files}";
    stopped_over(count) = "Stopped: there are more than {count}";
    stopped_files(count) = "Stopped: too many files, {count}";
    stopped(count) = "Stopped: {count}";
    TEXT_CHANGED = "The text has changed: search again";
    folders_changed(count) = "{count}. The folders have changed: search again";
}

// What could not be searched.
texts! {
    NO_FOLDER = "No folder is open";
    READ_ONLY = "The document is read-only";
    failed(status) = "The search failed: {status}";
    EXPRESSION_TOO_LARGE = "the expression is too large";
    not_searched(count) = "{count} more were not searched";
    folder_missing(name) = "{name}: the folder is missing";
    names_not_utf_8(folder, count) = "{folder}: {count} names that are not UTF-8";
    THE_DOCUMENT = "The document";
    line_too_long(place, line) = "{place}: line {line} is longer than 16 MB";
    file_not_utf_8(path) = "{path}: not UTF-8";
    file_too_large(path) = "{path}: larger than 4 GB";
}
