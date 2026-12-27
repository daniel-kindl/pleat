//! What went wrong with a plugin. The reasons for its author are not here: they
//! go back to the plugin through its API.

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
    QUARANTINED = "the plugin is disabled because it failed 3 times in 10 minutes";
    BUSY = "a background job of the plugin runs";
    wrong_output(reason) = "the plugin's output is wrong: {reason}";
    edits_not_made(reason) = "the plugin's edits could not be made: {reason}";
}

// What the user should know about one plugin.
texts! {
    does_not_load(reason) = "the plugin does not load: {reason}";
    not_configured(digest) =
        "the plugin does not run: pleat.toml has no table for it. The SHA-256 of its file is {digest}";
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
