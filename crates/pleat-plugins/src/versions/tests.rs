use std::path::PathBuf;

use pleat_plugin_api::{ABI_VERSION, Status, request};

use super::{API, Api, Date, Deprecation, keep_the_promise};
use crate::call::Call;
use crate::manifest_section::{blob, with_section};
use crate::tests::{ACTIVATE, MANIFEST, RUN, abc, module_text, sample_grants};
use crate::{
    Diagnostic, Digest, Limits, Mode, PluginError, PluginFile, PluginHost, Policy, Problem,
    Quarantine, Settings,
};

const MATRIX: &str = include_str!("../../../../docs/plugin-compatibility.md");
const NOTICE: Date = (2030, 8, 31);

/// `text_read`, which the sample uses, deprecated by API 1.2.
const TEXT_READ: Deprecation = Deprecation {
    request: request::TEXT_READ,
    name: "text_read",
    instead: "text_view",
    since: (1, 2),
    notice: NOTICE,
    removed: None,
};

/// A host for `api` with the sample plugin made for API `plugin`.
fn host(api: &'static Api, plugin: &str) -> PluginHost {
    let manifest = MANIFEST.replace(r#""api": "0.4""#, &format!(r#""api": "{plugin}""#));
    let sample = wat::parse_str(include_str!("../../samples/uppercase.wat"))
        .unwrap_or_else(|error| panic!("{error}"));
    with_plugin(with_section(sample, &blob(&manifest)), Mode::Lazy, api)
}

/// A host for `api` with one trusted plugin.
fn with_plugin(file: Vec<u8>, mode: Mode, api: &'static Api) -> PluginHost {
    let digest = Some(Digest::of(&file));
    let file = PluginFile {
        name: "sample.wasm".to_owned(),
        path: PathBuf::new(),
        bytes: file,
        signature: None,
    };
    PluginHost::with_api(
        vec![file],
        &Policy::Digest,
        &Quarantine::default(),
        |_| Settings {
            mode,
            digest,
            native_trusted: false,
            limits: Limits::default(),
            grants: sample_grants(),
        },
        api,
    )
}

#[test]
fn a_plugin_loads_only_with_a_compatible_api() {
    static BEFORE_1: Api = Api {
        version: (0, 3),
        deprecations: &[],
    };
    static FROM_1: Api = Api {
        version: (2, 3),
        deprecations: &[],
    };
    for (api, plugin, runs) in [
        (&BEFORE_1, "0.3", true),
        (&BEFORE_1, "0.2", false),
        (&BEFORE_1, "0.4", false),
        (&BEFORE_1, "1.3", false),
        (&FROM_1, "2.3", true),
        (&FROM_1, "2.0", true),
        (&FROM_1, "2.4", false),
        (&FROM_1, "1.3", false),
        (&FROM_1, "3.0", false),
        (&FROM_1, "0.3", false),
    ] {
        let mut host = host(api, plugin);
        assert_eq!(host.run_command(RUN, &mut abc()).is_ok(), runs, "{plugin}");
        if runs {
            assert_eq!(host.diagnostics(), [], "{plugin}");
            continue;
        }
        // It failed before any of its code loaded.
        assert_eq!(host.engines_created(), 0, "{plugin}");
        let (major, minor) = api.version;
        assert_eq!(
            host.diagnostics()[0].to_string(),
            format!(
                "sample.wasm: the plugin was refused: it needs plugin API {plugin}, \
                 but this Pleat has {major}.{minor}"
            )
        );
    }
}

#[test]
fn a_deprecated_request_may_go_only_after_both_conditions() {
    // Six months after 31 August is after the last day of February.
    let early = (2031, 2, 28);
    let late = (2031, 3, 1);
    for (version, day, may_go) in [
        ((1, 2), NOTICE, false),
        // Only the time has passed, also a long time.
        ((1, 9), (2040, 1, 1), false),
        // Only the version is the next major one.
        ((2, 0), NOTICE, false),
        ((2, 0), early, false),
        ((2, 0), late, true),
        ((3, 1), late, true),
    ] {
        assert_eq!(
            TEXT_READ.may_go(version, day),
            may_go,
            "{version:?} {day:?}"
        );
    }
    let spring = Deprecation {
        notice: (2030, 3, 15),
        ..TEXT_READ
    };
    assert!(!spring.may_go((2, 0), (2030, 9, 14)));
    assert!(spring.may_go((2, 0), (2030, 9, 15)));
}

#[test]
fn a_deprecated_request_works_and_is_reported_once_for_each_plugin() {
    static SAME_MAJOR: Api = Api {
        version: (1, 9),
        deprecations: &[TEXT_READ],
    };
    // The next major version came less than 6 months after the notice.
    static NEXT_MAJOR: Api = Api {
        version: (2, 0),
        deprecations: &[TEXT_READ],
    };
    for (api, plugin) in [(&SAME_MAJOR, "1.0"), (&NEXT_MAJOR, "2.0")] {
        let mut host = host(api, plugin);
        for _ in 0..2 {
            let mut buffer = abc();
            assert_eq!(host.run_command(RUN, &mut buffer), Ok(()));
            assert_eq!(buffer.text(), "ABC");
        }
        let text = "example.upper: the plugin uses `text_read`, which is deprecated since \
                    plugin API 1.2: use `text_view`";
        let shown: Vec<_> = host
            .diagnostics()
            .iter()
            .map(Diagnostic::to_string)
            .collect();
        assert_eq!(shown, [text]);
    }
}

#[test]
fn a_removed_request_fails_and_tells_the_plugin_what_to_use() {
    static REMOVED: Api = Api {
        version: (2, 0),
        deprecations: &[Deprecation {
            removed: Some(((2, 0), (2031, 3, 1))),
            ..TEXT_READ
        }],
    };
    let mut host = host(&REMOVED, "2.0");
    let mut buffer = abc();
    match host.run_command(RUN, &mut buffer) {
        Err(PluginError::Failed { status, .. }) => {
            assert_eq!(status, Status::Unsupported.code());
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(buffer.text(), "abc");
    assert_eq!(host.diagnostics(), []);
    let manifest = host.plugins[0].manifest.clone();
    let mut call = Call::new(1, manifest, Vec::new(), Vec::new(), None).with_api(&REMOVED);
    let answer = call.request(1, request::TEXT_READ, Ok(b""));
    assert_eq!(
        answer.map_err(|refusal| refusal.to_string()),
        Err("plugin API 2.0 removed `text_read`: use `text_view`".to_owned())
    );
}

#[test]
fn a_deprecated_request_is_reported_also_if_its_call_fails() {
    static REGISTER: Api = Api {
        version: (1, 0),
        deprecations: &[Deprecation {
            request: request::REGISTER,
            name: "register",
            instead: "contribute",
            since: (1, 0),
            ..TEXT_READ
        }],
    };
    let manifest = MANIFEST.replace(r#""api": "0.4""#, r#""api": "1.0""#);
    for (activate, deactivate, reported) in [
        // As it starts, also if it does not start.
        (ACTIVATE, "(i32.const 0)", 1),
        (
            &format!("(drop {ACTIVATE}) unreachable"),
            "(i32.const 0)",
            1,
        ),
        // As it stops, and then only once.
        ("(i32.const 0)", ACTIVATE, 1),
        (ACTIVATE, ACTIVATE, 1),
        ("(i32.const 0)", "(i32.const 0)", 0),
    ] {
        let module = module_text(activate, deactivate, "(i32.const 0)");
        let module = wat::parse_str(module).unwrap_or_else(|error| panic!("{error}"));
        let file = with_section(module, &blob(&manifest));
        let mut host = with_plugin(file, Mode::Eager, &REGISTER);
        host.start(&mut pleat_kernel::Buffer::default());
        host.stop();
        let deprecated =
            |diagnostic: &&Diagnostic| matches!(diagnostic.problem, Problem::Deprecated { .. });
        let count = host.diagnostics().iter().filter(deprecated).count();
        assert_eq!(count, reported, "{activate} {deactivate}");
    }
}

#[test]
fn a_deprecated_request_is_reported_also_if_its_command_traps() {
    static OLD_READ: Api = Api {
        version: (1, 2),
        deprecations: &[TEXT_READ],
    };
    let read = "(drop (call $request (local.get $call) (i32.const 0x0101)
        (i32.const 0) (i32.const 0) (i32.const 1000))) unreachable";
    let module = module_text(ACTIVATE, "(i32.const 0)", read);
    let module = wat::parse_str(module).unwrap_or_else(|error| panic!("{error}"));
    let manifest = MANIFEST.replace(r#""api": "0.4""#, r#""api": "1.2""#);
    let file = with_section(module, &blob(&manifest));
    let mut host = with_plugin(file, Mode::Lazy, &OLD_READ);
    let result = host.run_command(RUN, &mut abc());
    assert!(matches!(result, Err(PluginError::Trap(_))), "{result:?}");
    match host.diagnostics() {
        [diagnostic] => {
            assert!(matches!(diagnostic.problem, Problem::Deprecated { .. }));
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_table_with_an_early_removal_breaks_the_promise() {
    let removed = |version, day| Deprecation {
        removed: Some((version, day)),
        ..TEXT_READ
    };
    let late = (2031, 3, 1);
    for host in [(2, 0), (2, 1), (3, 0)] {
        assert!(keep_the_promise(host, &[TEXT_READ, removed((2, 0), late)]));
    }
    let after = |version| [TEXT_READ, removed(version, late)];
    assert!(!keep_the_promise((2, 0), &after((1, 3))));
    assert!(!keep_the_promise(
        (2, 0),
        &[removed((2, 0), late), removed((2, 0), NOTICE)]
    ));
    // Planned for a version that this host does not have yet.
    for (host, version) in [((1, 9), (2, 0)), ((2, 0), (2, 1)), ((2, 9), (3, 0))] {
        assert!(!keep_the_promise(host, &after(version)), "{host:?}");
    }
}

#[test]
fn the_published_matrix_has_this_version() {
    let (major, minor) = API.version;
    let version = env!("CARGO_PKG_VERSION");
    let row = format!("| {version} | {major}.{minor} | {ABI_VERSION} |");
    let rows = MATRIX.lines().filter(|line| line.starts_with(&row));
    assert_eq!(rows.count(), 1, "docs/plugin-compatibility.md needs {row}");
    for deprecation in API.deprecations {
        let name = format!("| `{}` |", deprecation.name);
        assert!(MATRIX.contains(&name), "{name}");
    }
}

#[test]
fn six_months_after_june_is_december_of_the_same_year() {
    let june = Deprecation {
        notice: (2030, 6, 30),
        ..TEXT_READ
    };
    assert!(june.may_go((2, 0), (2030, 12, 30)));
    assert!(!june.may_go((2, 0), (2030, 12, 29)));
}
