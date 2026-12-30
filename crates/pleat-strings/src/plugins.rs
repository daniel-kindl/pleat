//! What went wrong with a plugin.

texts! {
    refused(reason) = "the plugin was refused: {reason}";
    not_loaded(reason) = "the plugin did not load: {reason}";
    missing_export(name) = "the plugin does not export `{name}` with the type of plugin ABI 1";
    trapped(reason) = "the plugin trapped: {reason}";
    over_limit(limit) = "the plugin used more than its limit of {limit}";
    returned_error(status) = "the plugin returned error {status}";
    returned_error_with(status, message) = "the plugin returned error {status}: {message}";
    required_did_not_start(id, reason) = "it requires {id}, which did not start: {reason}";
    no_command(id) = "no plugin has registered the command {id}";
    no_transform(id) = "no plugin has registered the transform {id}";
    no_highlighter(id, language) =
        "no plugin has registered the highlighter {id} for {language}";
    no_renderer(language, mode) = "no plugin shows {language} as {mode}";
    VIEW_CLOSED = "the view is closed";
    no_surface(id) = "no plugin has registered the surface {id}";
    no_workspace_provider(id) = "no plugin has registered the workspace provider {id}";
    no_workspace(reason) = "the plugin cannot get the workspace: {reason}";
    selection_too_long(bytes) =
        "the selection does not fit in the plugin's message limit of {bytes} bytes";
    action_too_long(bytes) =
        "the texts of the panel do not fit in the plugin's message limit of {bytes} bytes";
    QUARANTINED = "the plugin is disabled because it failed 3 times in 10 minutes";
    BUSY = "a background job of the plugin runs";
    wrong_output(reason) = "the plugin's output is wrong: {reason}";
    edits_not_made(reason) = "the plugin's edits could not be made: {reason}";
}

// What the user should know about one plugin.
texts! {
    does_not_load(reason) = "the plugin does not load: {reason}";
    not_configured(digest) =
        "the plugin does not run: pleat.toml has no table for it. The SHA-256 of its file is {digest}. It shows that the file did not change, not who made it";
    did_not_start(error) = "the plugin did not start: {error}";
    did_not_start_again(error) = "the plugin stopped and did not start again: {error}";
    failed_to_stop(error) = "the plugin failed as it stopped: {error}";
    failed_on_event(name, error) = "the plugin failed on the event {name}: {error}";
    failed_as_service(name, error) = "the plugin failed as the service {name}: {error}";
    job_failed(name, error) = "the job {name} of the plugin failed: {error}";
    highlighter_failed(id, error) = "the highlighter {id} failed: {error}";
    panel_failed(id, error) = "the panel {id} failed: {error}";
    renderer_failed(id, error) = "the renderer {id} failed: {error}";
    job_lost(name) =
        "Pleat lost the job {name}: it did not end when it was cancelled, or no thread ran it to its end";
    event_too_long(name) =
        "the plugin did not get the event {name}, which is longer than its messages may be";
    too_many_events(name, most) =
        "Pleat dropped the event {name} and the ones after it: more than {most} event calls followed from one action";
    file_type_not_used(id, pattern, used) =
        "Pleat does not use its file type {id} for {pattern}: {used} of another plugin is for the same files";
    renderer_not_used(id, language, mode, used) =
        "Pleat does not use its renderer {id} for {language} as {mode}: {used} of another plugin is for the same documents";
    deprecated(request, major, minor, instead) =
        "the plugin uses `{request}`, which is deprecated since plugin API {major}.{minor}: use `{instead}`";
}

// The limits.
texts! {
    bytes_of_memory(count) = "{count} bytes of memory";
    table_elements(count) = "{count} table elements";
    units_of_fuel(count) = "{count} units of fuel for one call";
    bytes_of_a_message(count) = "{count} bytes for one message";
}

// The other plugins that one needs.
texts! {
    NOT_INSTALLED = "is not installed";
    INSTALLED_TWICE = "is installed more than once";
    DISABLED = "is disabled";
    NOT_TRUSTED = "is not trusted";
    FAILED_REPEATEDLY = "is disabled because it failed repeatedly";
    other_version(found, needed) = "has version {found}, but {needed} is needed";
    CANNOT_START = "cannot start itself";
    SAME_IDENTIFIER = "the plugin does not load: another one has the same identifier";
    lacks_required(id, reason) = "the plugin does not load: it requires {id}, which {reason}";
    circle(ids) = "the plugin does not load: these plugins require each other: {ids}";
    runs_without(id, reason) = "the plugin runs without {id}, which {reason}";
    optional_circle(id) =
        "the optional dependency on {id} is part of a circle and does not count";
}

// The trust in the file of a plugin.
texts! {
    this_is_not(expected) = "this is not {expected}";
    DIGEST = "a SHA-256 of 64 hexadecimal digits";
    PUBLISHER = "an Ed25519 public key of minisign";
    NO_DIGEST = "no SHA-256 is recorded for it";
    MODIFIED = "the file is not the one that was installed: its SHA-256 differs";
    NO_SIGNATURE = "it has no signature";
    MALFORMED_SIGNATURE = "its signature is not a pre-hashed Ed25519 one of minisign";
    UNKNOWN_PUBLISHER = "its signature is from an unknown publisher";
    WRONG_SIGNATURE = "its signature does not match the file";
    NATIVE = "it is native code, which can do all that Pleat can, and it is not trusted for that";
}

// The file with the disabled plugins.
texts! {
    problem(line, reason) = "line {line}: {reason}";
    not_a_list(key) = "`{key}` is not a list";
    unknown_key(key) = "unknown key `{key}`";
    not_a_plugin(value, key) = "{value} in `{key}` is not the name of a plugin";
    disabled_plugins(table) =
        "# Plugins that Pleat disabled because they failed repeatedly.\n{table}";
}

/// Why Pleat refuses a file or an answer of a plugin. The user reads it in a
/// message about the plugin, and the plugin gets it if a request failed.
pub mod reason {
    // A file that Pleat does not load.
    texts! {
        LINUX = "Linux";
        WINDOWS = "Windows";
        ARM64 = "ARM64";
        NO_CORE_MODULE = "the file is not a WASM core module";
        NO_PLUGIN_FILE = "the file is neither a WASM core module nor a native library";
        TWO_WASM_MANIFESTS = "the file has more than one manifest section `pleat.manifest.v1`";
        NO_WASM_MANIFEST = "the file has no manifest section `pleat.manifest.v1`";
        CUT_OFF = "a section of the WASM file is cut off or has a bad length";
        manifest_blob(what) = "the manifest blob {what}";
        BAD_SIZE = "has a bad size";
        BAD_MAGIC = "has a wrong magic number";
        OTHER_ABI = "has another ABI version";
        RESERVED_FIELD = "has a reserved field that is not 0";
        TOO_LARGE = "is larger than 65536 bytes";
        JSON_OUTSIDE = "names JSON outside itself";
        JSON_NOT_UTF_8 = "holds JSON that is not UTF-8";
        BYTES_AFTER = "is followed by bytes that are not 0";
        other_system(system) =
            "the file is a program or library for {system}, which is not this system";
        other_processor(processor) = "the library is not for a 64-bit {processor} processor";
        malformed_library(error) = "the library is malformed: {error}";
        NO_LIBRARY_MANIFEST = "the library has no manifest section `.pleatmd`";
        TWO_LIBRARY_MANIFESTS = "the library has more than one manifest section `.pleatmd`";
        WRITABLE_MANIFEST = "the manifest section `.pleatmd` is not read-only data";
        NO_SHARED_LIBRARY = "the file is not a shared library";
        NO_DLL = "the file is not a DLL";
        unknown_import(module, name) =
            "it imports `{module}` `{name}`, which is no host function of plugin ABI 1";
    }

    // A manifest.
    texts! {
        THE_MANIFEST = "the manifest";
        A_DEPENDENCY = "a dependency";
        A_COMMAND = "a command";
        A_SERVICE = "a service";
        unknown_kind(kind) = "unknown kind {kind}";
        FOR_NATIVE = "the manifest is for a native plugin, but the file is WASM";
        FOR_WASM = "the manifest is for a WASM plugin, but the file is a library";
        unknown_capability(capability) = "unknown capability {capability}";
        capability_twice(capability) = "capability {capability} is listed twice";
        CONTRIBUTES_NO_OBJECT = "`contributes` is not an object";
        name_too_long(what, limit) = "`{what}` is longer than {limit} bytes";
        manifest_lacks(key) = "the manifest has no `{key}`";
        ABI_NO_INTEGER = "`abi` of the manifest is not an integer";
        needs_abi(abi, own) = "it needs plugin ABI {abi}, but this Pleat has {own}";
        API_NO_VERSION = "`api` of the manifest is not a version such as \"0.4\"";
        needs_api(api, major, minor) = "it needs plugin API {api}, but this Pleat has {major}.{minor}";
        not_an_identifier(text) = "{text} is not an identifier";
        not_its_own(id, plugin) = "{id} does not start with \"{plugin}.\"";
        not_a_version(text, error) = "{text} is not a version: {error}";
        not_a_requirement(text, error) = "{text} is not a version requirement: {error}";
        unknown_trigger(text) = "unknown activation trigger {text}";
        OPTIONAL_NO_BOOLEAN = "`optional` of a dependency is not a boolean";
    }

    // A message in JSON.
    texts! {
        lacks(object, key) = "{object} has no `{key}`";
        no_string(key, object) = "`{key}` of {object} is not a string";
        has_unknown_key(object, key) = "{object} has an unknown key {key}";
        no_array(key) = "`{key}` is not an array";
        holds_no_string(key) = "`{key}` holds a value that is not a string";
        holds_no_object(key) = "`{key}` holds a value that is not an object";
        NO_JSON_OBJECT = "the JSON is not an object";
        json_too_deep(limit) = "the JSON nests deeper than {limit} levels";
        bad_json(error) = "bad JSON: {error}";
        TOO_DEEP = "too deep";
        A_JSON_VALUE = "a JSON value";
        duplicate_key(key) = "duplicate key {key}";
        NUL_IN_STRING = "a string contains U+0000";
        no_object(key) = "`{key}` is not an object";
        nests_too_deep(key, limit) = "`{key}` nests deeper than {limit} levels";
        cannot_be_read(key) = "`{key}` cannot be read";
        value_too_long(key, limit) = "`{key}` is longer than {limit} bytes";
        too_long_or_deep(bytes, levels) =
            "it is longer than {bytes} bytes or nests deeper than {levels}";
        no_handle(text) = "{text} is not a handle";
    }

    // A call.
    texts! {
        LITTLE_FUEL = "the call has too little fuel left";
        NO_RESULT = "no request succeeded in this call";
        NO_OUTPUT = "this call has no output";
        output_too_long(limit) = "the output is longer than {limit} bytes";
        message_too_long(limit) = "the message is longer than {limit} bytes";
        READS_HANG = "other reads of files wait for the system, as for a drive that is gone";
        CALL_CANCELLED = "the call was cancelled";
        no_log_level(level) = "there is no log level {level}";
        input_too_long(limit) = "the input of a request is longer than {limit} bytes";
        removed(major, minor, name, instead) =
            "plugin API {major}.{minor} removed `{name}`: use `{instead}`";
        STOPS = "a plugin that stops can create nothing";
        no_request(kind) = "this Pleat has no request {kind}";
        not_declared(capability) = "the manifest does not declare `{capability}`";
        not_granted(capability) = "configuration does not grant `{capability}`";
        registers_too_much(limit) = "what the plugin registers needs more than {limit} bytes";
        STALE_CALL = "the call handle is not valid";
        past_the_end(offset, length) = "offset {offset} is past the end ({length} bytes)";
        TEXT_NOT_UTF_8 = "the text is not UTF-8";
        MARK_OR_NUL = "the text has a byte order mark or a U+0000";
        NO_HOST = "the call has no host";
        MESSAGE_DOES_NOT_FIT = "the message does not fit";
        NULL_POINTER = "a pointer of the request is null";
        outside_the_memory(length, at) = "{length} bytes at {at} are outside the memory";
    }

    // A document.
    texts! {
        DOCUMENT_CHANGED = "the document changed while the plugin ran";
        DOCUMENT_CHANGED_BESIDE_A_JOB = "the document changed while the job ran";
        other_revision(revision, current) = "revision {revision} is not the current one, {current}";
        STALE_DOCUMENT = "the document handle is not valid";
        no_room_for_text(limit) = "the result is longer than {limit} bytes, also without text";
        DOCUMENT_TWICE = "an earlier item edits the same document";
        unknown_span_style(index, style, count) =
            "span {index} has style {style}, but the highlighter has {count}";
        HIGHLIGHTER_EDITED = "the highlighter changed the text";
        NO_HIGHLIGHTER = "only a highlighter can ask this";
        INPUT_OF_HIGHLIGHT_RESUME = "the input of `highlight_resume`";
        INPUT_OF_HIGHLIGHT_KEEP = "the input of `highlight_keep`";
        KEEPS_TWICE = "the highlighter has kept its marks already";
        AGAIN_NO_BOOLEAN = "`again` is not true or false";
        A_MARK = "a mark";
        MARK_NO_OBJECT = "a mark is not an object";
        no_integer(key) = "`{key}` is not an integer";
        negative(key) = "`{key}` is negative";
        too_many_marks(limit) = "a highlighter can keep {limit} marks in one call";
        state_too_long(limit) = "the state of a mark is longer than {limit} bytes";
        misplaced_mark(index) = "mark {index} is not after the one before it, not on a character of the text, or it saw less than its offset";
        ANSWER_OF_OUTLINE = "the answer to `outline`";
        A_PART = "a part";
        PART_NO_OBJECT = "a part is not an object";
        STATE_NO_TEXT = "`state` is not a string or null";
        NO_PARTS = "the answer has no part";
        too_many_parts(limit) = "one answer can have {limit} parts";
        part_too_long(index, limit) = "part {index} is longer than {limit} bytes";
        part_state_too_long(index, limit) =
            "the state after part {index} is longer than {limit} bytes";
        misplaced_part(index) = "part {index} is empty, or does not end on a character of the text";
        saw_too_little(index) =
            "part {index} saw less than its own text, or reaches the end of the text and did not see it";
        goes_past_a_part(index) =
            "part {index} ends where Pleat knows the next one, but the answer goes on";
        names_no_object(index) = "`defines` of part {index} is not an object of strings";
        too_many_part_names(index, limit) =
            "part {index} defines or uses more than {limit} names";
        part_name_too_long(index, limit) =
            "a name or a value of part {index} is longer than {limit} bytes";
        GOES_NOT_ON = "the highlighter wants to go on, but it gave colors or no mark nearer to its part";
        RENDER_EDITED = "a render cannot edit the document";
    }

    // A tree of a panel or a surface.
    texts! {
        TREE_OF_A_VIEW_IN_PARTS =
            "the renderer of this view draws the document in parts, so it can show no tree of all of it";
        PARTS_NO_BOOLEAN = "`parts` is not true or false";
        OLD_TREE = "a tree is not of the text after the last edit";
        SURFACE_TWICE = "an earlier item has a tree for the same surface";
        OTHER_SURFACE = "the tree is for another surface or document than the render";
        trees_too_large(limit) = "the trees of the plugin need more than {limit} bytes";
        STALE_SURFACE = "the surface handle is not valid";
        unknown_node_style(index, style, count) =
            "node {index} has style {style}, but the surface has {count}";
        OTHER_DOCUMENT = "the tree is not of the document of the view";
        BUTTON_OUTSIDE_A_PANEL = "only the tree of a panel can have a button";
    }

    // What a plugin registers.
    texts! {
        INPUT_OF_REGISTER = "the input of `register`";
        no_extension_point(point) = "this Pleat has no extension point {point}";
        SHORTCUT_NO_STRING = "`shortcut` is not a string";
        BOUND_NO_BOOLEAN = "`document_bound` is not true or false";
        UNKNOWN_SIDE = "`side` is neither \"left\" nor \"right\"";
        too_many_languages(limit) = "there are more than {limit} languages";
        UNKNOWN_MODE = "a mode is neither \"preview\" nor \"split\"";
        TOKENS_NO_OBJECT = "`tokens` is not an object";
        UNKNOWN_APPEARANCE = "`appearance` is neither \"light\" nor \"dark\"";
        too_many_tokens(limit) = "there are more than {limit} tokens";
        color_no_string(name) = "the color of {name} is not a string";
        no_color(name) = "the color of {name} is neither `#rrggbb` nor `#rrggbbaa`";
        registered_already(id) = "{id} is registered already";
        empty_or_twice(key) = "`{key}` is empty or has a value twice";
        too_many_styles(limit) = "there are more than {limit} styles";
        NO_PATTERN = "a file type needs an extension or a name";
        too_many_patterns(limit) = "there are more than {limit} extensions or names";
        pattern_too_long(limit) = "an extension or name is longer than {limit} bytes";
        no_file_pattern(text) = "{text} is no extension or name of a file";
        dot_at_the_end(extension) = "the extension {extension} has a dot at its start or end";
    }

    // Settings, events and jobs.
    texts! {
        INPUT_OF_SETTINGS_GET = "the input of `settings_get`";
        values_too_long(limit) = "the values are longer than {limit} bytes: ask for some keys";
        KEYS_NO_STRINGS = "`keys` is not a list of strings";
        INPUT_OF_STORAGE_GET = "the input of `storage_get`";
        INPUT_OF_STORAGE_SET = "the input of `storage_set`";
        STORED_NO_OBJECT = "`values` of the input of `storage_set` is no object";
        EMPTY_STORAGE_KEY = "a key of the storage is empty";
        storage_key_too_long(limit) = "a key of the storage is longer than {limit} bytes";
        stored_too_deep(limit) = "a value of the storage has more than {limit} levels";
        storage_full(limit) = "the storage would have more than {limit} bytes";
        STORAGE_UNREADABLE = "Pleat cannot read the storage of this plugin, and leaves it as it is";
        INPUT_OF_WORKSPACE_ROOTS = "the input of `workspace_roots`";
        INPUT_OF_FOLDER_READ = "the input of `folder_read`";
        AFTER_NO_NAME = "`after` of the input of `folder_read` is neither a name nor null";
        STALE_ROOT = "the window does not have this folder any more";
        PATH_HAS_LINK = "the path has a link in it";
        WRONG_KIND_OF_ENTRY = "the path leads to another kind of entry";
        folder_missing(path) = "the folder {path} is missing";
        no_relative_path(path) = "{path} is no path inside a folder";
        INPUT_OF_DOCUMENT_OPEN = "the input of `document_open`";
        NOT_ASKED_BY_THE_USER = "only a command and a button of the user can open a document";
        SHOWS_ALREADY = "the call opens a document or selects a text already";
        INPUT_OF_FILE_READ = "the input of `file_read`";
        INPUT_OF_DOCUMENT_SELECT = "the input of `document_select`";
        RANGE_BACKWARD = "the range ends before it starts";
        OLD_SELECTION = "the selection is in an old revision of the document";
        PLACE_WITHOUT_LINE = "`column` and `length` have to be 0 without a `line`";
        roots_too_long(limit) = "the folders of the window need more than {limit} bytes";
        entry_too_long(limit) = "an entry of the folder does not fit {limit} bytes";
        INPUT_OF_EVENT_SUBSCRIBE = "the input of `event_subscribe`";
        no_event_of_pleat(name) = "no plugin can subscribe to an event {name} of Pleat";
        INPUT_OF_EVENT_PUBLISH = "the input of `event_publish`";
        event_of_pleat(name) = "{name} is the name of an event of Pleat";
        events_too_long(limit) = "the events of one call need more than {limit} bytes";
        INPUT_OF_JOB_SPAWN = "the input of `job_spawn`";
        too_many_jobs(count) = "{count} jobs of the plugin wait already";
        jobs_too_long(limit) = "the jobs that wait need more than {limit} bytes";
        INPUT_OF_JOB_CANCEL = "the input of `job_cancel`";
        CANCELS_ITSELF = "a job cannot cancel itself: it returns";
        JOB_DOES_NOT_WAIT = "the job does not wait";
        JOB_CANCELLED = "the job was cancelled";
    }

    // Services.
    texts! {
        INPUT_OF_SERVICE_FIND = "the input of `service_find`";
        INPUT_OF_SERVICE_CALL = "the input of `service_call`";
        NO_SERVICES_BESIDE = "a call beside the user cannot use services yet";
        no_provider(id) = "no plugin provides {id}";
        other_service_version(id, found, needed) = "{id} has version {found}, not {needed}";
        result_too_long(limit) = "the result is longer than {limit} bytes";
        STALE_SERVICE = "the service handle is not valid";
        PROVIDER_RUNS = "the provider, or a plugin that it requires, is running";
        NESTED_CALLS = "too many service calls are nested";
        PARAMS_TOO_LONG = "`params` is longer than the provider's messages may be";
        SERVICES_USED_TOO_MUCH = "the services that ran since the last action used too much fuel";
        SERVICE_NOT_REGISTERED = "the provider did not register the service that its manifest names";
        NOT_UTF_8 = "it is not UTF-8";
    }

    // Workspaces.
    texts! {
        OUTPUT_OF_WORKSPACE = "the output of `workspace`";
        saved_another(id) = "it saved {id}, another workspace";
        WORKSPACES_NO_ARRAY = "`workspaces` is not an array";
        too_many_workspaces(limit) = "there are more than {limit} workspaces";
        WORKSPACE_NO_OBJECT = "a workspace is not an object";
        A_WORKSPACE = "a workspace";
        workspace_twice(id) = "the workspace {id} is there twice";
        workspace_id_too_long(limit) = "the identifier of a workspace is longer than {limit} bytes";
        no_workspace_id(id) = "{id} is no identifier of a workspace";
        too_many_roots(limit) = "there are more than {limit} roots";
        no_directory(path) = "{path} is no absolute path of a directory";
        workspace_too_long(limit) =
            "the workspace does not fit in the plugin's message limit of {limit} bytes";
        NUL_IN_TITLE = "the title has a U+0000";
        name_not_utf_8(name) = "the name {name} is not valid UTF-8";
    }
}

// The signed release manifest.
texts! {
    NO_RELEASE_KEY = "this build has no release key, so nothing can be checked against it";
    NO_RELEASE_MANIFEST = "release-manifest.toml is missing or cannot be read";
    NO_RELEASE_SIGNATURE = "release-manifest.toml.minisig is missing or cannot be read";
    MALFORMED_RELEASE_SIGNATURE =
        "release-manifest.toml.minisig is no pre-hashed minisign signature";
    UNKNOWN_RELEASE_KEY = "release-manifest.toml is not signed with the release key";
    CHANGED_RELEASE_MANIFEST = "release-manifest.toml is not the file that was signed";
    unknown_release_format(format) =
        "release-manifest.toml has format {format}, which this Pleat does not know";
    MALFORMED_RELEASE_MANIFEST = "release-manifest.toml is not as Pleat writes it";
    OTHER_RELEASE_FILES =
        "release-manifest.toml is not the list of the files of Pleat for this system";
    bad_release_path(path) = "release-manifest.toml has a path that Pleat refuses: {path}";
    RELEASE_FILE_CHANGED = "is not the file of the release";
    RELEASE_FILE_MISSING = "is missing";
    RELEASE_FILE_NOT_A_FILE = "is no file";
    RELEASE_FILE_OUTSIDE = "is a link that leaves the folder of Pleat";
    release_file_unreadable(error) = "cannot be read: {error}";
    release_entry_refused(path) = "{path}: a release can hold only files and folders, with names in UTF-8";
    release_name_twice(name) = "{name}: two files of the release have this name";
    release_file_failed(path, error) = "{path}: {error}";
}
