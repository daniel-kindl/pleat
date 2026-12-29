//! Why a record of a plugin is refused. `pleat-plugin-api` builds this file in,
//! as it may have no dependency.

// The records: a reason follows the name of its record.
texts! {
    THE_BATCH = "the batch";
    THE_EDIT = "the edit";
    THE_RANGE = "the range";
    THE_HIGHLIGHT = "the highlight";
    THE_TEXT_CHUNK = "the text chunk";
    THE_EDIT_RESULT = "the edit result";
    THE_COMMAND = "the command";
    THE_TRANSFORM = "the transform";
    THE_HIGHLIGHT_REQUEST = "the highlight request";
    THE_TREE = "the tree";
    item(index, reason) = "item {index}: {reason}";
}

// What is wrong with any record.
texts! {
    BAD_SIZE = "has a bad size";
    BAD_MAGIC = "has a wrong magic number";
    OTHER_ABI = "has another ABI version";
    RESERVED_FIELD = "has a reserved field that is not 0";
    more_entries(limit) = "has more than {limit} entries";
    TEXT_OUTSIDE = "names text outside its data";
    BOM_OR_ZERO = "holds text with a byte order mark or a U+0000";
    NO_IDENTIFIER = "has no identifier";
    REVISION_0 = "has revision 0";
    STARTS_AFTER_END = "starts after it ends";
    NOT_UTF_8 = "holds text that is not UTF-8";
    NOT_ITS_TEXT = "does not end where its text does";
    AFTER_DOCUMENT = "ends after its document";
    DOCUMENT_OR_REVISION = "names a document or a revision without the other";
    SELECTION_WITHOUT_DOCUMENT = "has a selection without a document";
}

// A batch.
texts! {
    NO_ITEMS = "has no items";
    OTHER_TYPE = "holds another type of record than this request takes";
    ENDS_IN_ITEM = "ends inside an item";
    BAD_PADDING = "has padding that is not 0";
}

// An edit and a highlight.
texts! {
    ENDS_IN_ENTRIES = "ends inside its entries";
    NO_ENTRIES = "has no entries";
    BASE_REVISION_0 = "has base revision 0";
    entry_starts_after_end(index) = "has entry {index} that starts after it ends";
    entry_overlaps(index) = "has entry {index} that starts before the previous one ends";
    OTHER_SPAN_COUNT = "does not hold as many spans as it says";
    span(index, problem) = "has span {index} that {problem}";
    EMPTY_SPAN = "is empty or starts after it ends";
    OVERLAPS = "starts before the previous one ends";
}

// A tree.
texts! {
    ENDS_IN_NODES = "ends inside its nodes";
    NO_NODES = "has no nodes";
    node(index, problem) = "has node {index} that {problem}";
    EMPTY_PARAGRAPH = "a paragraph without a text";
    EMPTY_BUTTON = "a button that shows nothing";
    node_is(index, what) = "has node {index} that is {what}";
    IN_BUTTON = "is a button or an input line inside a button";
    SAME_ACTION = "has the action number of another node";
    TOO_MANY_INPUT_LINES = "is an input line too many";
    TOO_MANY_CELLS = "is a cell more than its table has columns";
    BAD_VALUE = "has a value that its kind does not allow";
    BAD_FLAG = "has a flag that its kind does not have";
    UNKNOWN_KIND = "has a kind that is unknown";
    BAD_IMAGE_PATH = "has a path that is not one of an image in its folder";
    BAD_INPUT_TEXT = "has a text that an input line cannot have";
    TEXT_NOT_ALLOWED = "has a text, which its kind does not allow";
    NOT_AFTER_PARENT = "does not come after its parent";
    WRONG_PLACE = "cannot be where it is";
}
