//! Why the library of a native plugin cannot load.

texts! {
    no_entry(symbol) = "the library does not export `{symbol}`";
    entry_failed(symbol, status) = "`{symbol}` returned error {status}";
    CANNOT_COPY = "cannot copy the library";
    CANNOT_READ = "cannot read the library";
    CANNOT_LOAD = "the library cannot load";
    CHANGED_AFTER_CHECK =
        "the library changed on disk after Pleat checked it: restart Pleat";
    NO_NATIVE_PLUGINS = "native plugins need Linux or Windows";
    table(problem) = "the plugin table {problem}";
    NULL_POINTER = "is a null pointer";
    WRONG_MAGIC_NUMBER = "has a wrong magic number";
    OTHER_VERSION = "has another ABI version";
    RESERVED_FIELD = "has a reserved field that is not 0";
    TOO_SMALL = "is too small";
    NULL_FUNCTION = "has a function that is null";
}
