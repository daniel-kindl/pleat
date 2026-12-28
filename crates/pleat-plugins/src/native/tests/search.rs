//! The bundled plugin `search` in the sandbox, with the limits that it has there
//! (AC-032a, plan increment 13e).

use std::collections::BTreeMap;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use pleat_kernel::Buffer;

use super::{WASM_TARGET, built, cargo_plugin, host_with, written};
use crate::tests::folders::Place;
use crate::wasm::polls;
use crate::{Did, Grants, JobState, Limits, NodeKind, PluginHost, RenderReason, Showing, Tree};

const PANEL: &str = "pleat.search.results";

/// The action numbers of the panel.
const QUERY: u16 = 1;
const SCOPE: u16 = 2;
const EXPRESSION: u16 = 3;
const CASE: u16 = 4;
const PREVIOUS: u16 = 5;
const NEXT: u16 = 6;
/// From this number on, it is a result.
const FIRST: u16 = 100;

/// The most fuel between two questions of a job whether it is cancelled. It is far less
/// than what a job can use in the 100 ms that Pleat waits for it.
const MOST_SILENT: u64 = 45_000_000;

struct Window {
    host: PluginHost,
    buffer: Buffer,
    /// The most fuel that a job used, and the most that another call did.
    most: (u64, u64),
}

impl Window {
    fn new(places: &[&Place], text: &str) -> Self {
        // One build for all tests, which run at the same time.
        static PLUGIN: OnceLock<Vec<u8>> = OnceLock::new();
        let bytes = built(&PLUGIN, "search", |out| {
            let plugin = ("../../plugins/search", "pleat_search");
            cargo_plugin(plugin, Some(WASM_TARGET), out)
        });
        let grants = Grants::new([
            "document.read",
            "workspace.read",
            "ui.render",
            "jobs.spawn",
            "events.subscribe",
        ]);
        let grants = grants.unwrap_or_else(|error| panic!("{error}"));
        let name = format!("search-{:?}", std::thread::current().id());
        let mut host = host_with(written(&name, bytes), &grants);
        assert_eq!(host.start_where(|_| true).len(), 0);
        let mut buffer = Buffer::from_text(text);
        let roots = places.iter().map(|place| place.root()).collect();
        host.set_roots(roots, &mut buffer);
        let drawn = host.render_surface(PANEL, RenderReason::Open, (320, 400), &mut buffer);
        assert_eq!(drawn, Ok(()));
        let mut window = Self {
            host,
            buffer,
            most: (0, 0),
        };
        window.settle();
        window
    }

    fn fuel(&self) -> u64 {
        let metrics = self.host.metrics();
        metrics.filter_map(|(_, used)| used.fuel).sum()
    }

    /// Runs each job of the search until the last one.
    fn settle(&mut self) {
        while self.next_job() {}
    }

    /// Runs the next job, if there is one.
    fn next_job(&mut self) -> bool {
        let Some(call) = self.host.start_job(&self.buffer) else {
            return false;
        };
        let before = self.fuel();
        call.run();
        // The next job is another call, but this one has the largest part.
        self.host.finish_jobs(&mut self.buffer);
        self.most.0 = self.most.0.max(self.fuel() - before);
        assert_eq!(self.host.diagnostics(), []);
        true
    }

    fn tree(&self) -> Tree {
        let mut surfaces = self.host.surfaces().into_iter();
        let shown = surfaces.find(|surface| surface.id == PANEL);
        let tree = shown.and_then(|surface| surface.tree.clone());
        tree.unwrap_or_else(|| panic!("no tree"))
    }

    fn act(&mut self, did: Did, query: &str) {
        let tree = self.tree();
        let texts = BTreeMap::from([(QUERY, query.to_owned())]);
        let before = self.fuel();
        let host = &mut self.host;
        let acted = host.act_in_panel(PANEL, &tree, (did, &texts), true, &mut self.buffer);
        assert_eq!(acted, Ok(()));
        self.most.1 = self.most.1.max(self.fuel() - before);
    }

    /// Presses a result that the panel shows, from 0.
    fn press(&mut self, row: usize, query: &str) {
        let tree = self.tree();
        let mut results = tree.nodes.iter().filter_map(|node| match node.kind {
            NodeKind::Button(action) if action >= FIRST => Some(action),
            _ => None,
        });
        let action = results.nth(row).unwrap_or_else(|| panic!("no row {row}"));
        self.act(Did::Press(action), query);
    }

    fn search(&mut self, query: &str) {
        self.act(Did::Submit(QUERY), query);
        self.settle();
    }

    /// The texts of the tree, those of one button together.
    fn lines(&self) -> Vec<String> {
        let tree = self.tree();
        let mut lines: Vec<String> = Vec::new();
        let mut buttons = Vec::new();
        for node in &tree.nodes {
            let above = node.parent.and_then(|parent| buttons[parent]);
            let is_new = matches!(node.kind, NodeKind::Button(_));
            if is_new {
                lines.push(String::new());
            }
            let own = if is_new { Some(lines.len() - 1) } else { above };
            buttons.push(own);
            if let NodeKind::Text(_) = node.kind {
                match own {
                    Some(line) if lines[line].is_empty() => lines[line].clone_from(&node.text),
                    Some(line) => {
                        lines[line].push(' ');
                        lines[line] += &node.text;
                    }
                    None => lines.push(node.text.clone()),
                }
            }
        }
        lines
    }

    fn has(&self, action: u16) -> bool {
        let tree = self.tree();
        let mut nodes = tree.nodes.iter();
        nodes.any(|node| node.kind == NodeKind::Button(action))
    }

    /// Each result of each page, as its path and its place.
    fn results(&mut self) -> Vec<(String, String)> {
        let mut results = Vec::new();
        let mut path = String::new();
        loop {
            for line in self.lines() {
                let place = line.split(' ').next().unwrap_or_default();
                let numbers = place.split_once(':');
                let is_number = |text: &str| text.parse::<u32>().is_ok();
                if numbers.is_some_and(|(line, column)| is_number(line) && is_number(column)) {
                    results.push((path.clone(), place.to_owned()));
                } else {
                    path = line;
                }
            }
            if !self.has(NEXT) {
                return results;
            }
            self.act(Did::Press(NEXT), "");
            self.settle();
        }
    }
}

/// Text without the word `needle`, made from a number.
fn hay(seed: usize, bytes: usize) -> String {
    const WORDS: [&str; 8] = [
        "fold",
        "window",
        "na\u{ef}ve",
        "nee",
        "Dle",
        "x = 1;",
        "\u{1f600}",
        "text",
    ];
    let mut text = String::new();
    let mut state = seed;
    while text.len() < bytes {
        state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345) % (1 << 31);
        text += WORDS[state / 65_536 % 8];
        text += if state.is_multiple_of(11) { "\n" } else { " " };
    }
    text
}

/// 10,000 files with 100 MB in two folders. The results are those that a search
/// without the plugin's code finds: each path sorted by its bytes, and each line.
#[test]
fn a_workspace_gives_each_result_in_its_order() {
    const FILES: usize = 10_000;
    const BYTES: usize = 10_000;
    let places = [Place::new("search-b"), Place::new("search-a")];
    let mut expected = Vec::new();
    for place in &places {
        let mut files = Vec::new();
        for index in 0..FILES / 2 {
            // Names whose order as paths is not the one of their folders.
            let folder = ["", "a/", "a/b/", "a.b/", "a-b/c/", "\u{e9}/"][index % 6];
            let mut text = hay(index, BYTES);
            if index % 7 == 0 {
                let space = text.find(' ').unwrap_or_default();
                text.insert_str(space, "\nna\u{ef}ve needle and needles\r\n");
            }
            files.push((format!("{folder}{index}.txt"), text));
        }
        files.sort_unstable();
        for (path, text) in files {
            let file = place.path().join(&path);
            let folder = file.parent().unwrap_or_else(|| panic!("no folder"));
            std::fs::create_dir_all(folder).unwrap_or_else(|error| panic!("{error}"));
            std::fs::write(&file, &text).unwrap_or_else(|error| panic!("{error}"));
            for (line, text) in text.split('\n').enumerate() {
                for (start, _) in text.match_indices("needle") {
                    let column = text[..start].encode_utf16().count() + 1;
                    let place_in_file = format!("{}:{column}", line + 1);
                    expected.push((format!("{}/{path}", place.name()), place_in_file));
                }
            }
        }
    }
    let wrong = places[0].path().join("wrong.bin");
    std::fs::write(&wrong, b"needle\n\xff").unwrap_or_else(|error| panic!("{error}"));
    let mut window = Window::new(&[&places[0], &places[1]], "");
    let begin = Instant::now();
    window.search("needle");
    let time = begin.elapsed();
    let results = window.results();
    assert_eq!(results.len(), expected.len());
    assert!(results == expected, "another order");
    let last = window.lines().pop();
    let problem = format!("{}/wrong.bin: not UTF-8", places[0].name());
    assert_eq!(last, Some(problem));
    // Far below the time that a slow computer takes, to notice a search that grew slow.
    assert!(time < Duration::from_secs(60), "{time:?} {:?}", window.most);

    // The user stops it in the middle, and the results so far stay. The same with an
    // expression that needs much work.
    window.act(Did::Press(EXPRESSION), "");
    window.settle();
    for query in ["e", r"(e|f).{60}e", r"(\w+\s+){1,12}[a-f]"] {
        window.act(Did::Submit(QUERY), query);
        for _ in 0..4 {
            window.next_job();
        }
        let call = window.host.start_job(&window.buffer);
        let call = call.unwrap_or_else(|| panic!("no job"));
        let has_begun = call.has_begun();
        let worker = std::thread::spawn(|| call.run());
        while !has_begun() {
            std::thread::yield_now();
        }
        std::thread::sleep(Duration::from_millis(20));
        let begin = Instant::now();
        window.host.stop_jobs(PANEL, &mut window.buffer);
        let time = begin.elapsed();
        assert!(time < Duration::from_millis(250), "{time:?}");
        assert!(worker.join().is_ok());
        assert_eq!(window.host.diagnostics(), []);
        let stopped = window.lines();
        let state = stopped.iter().find(|line| line.starts_with("Stopped: "));
        let state = state.unwrap_or_else(|| panic!("{stopped:?}"));
        assert_ne!(state, "Stopped: 0 results", "{query}");
        // Another job reads the lines of the results that this one found.
        window.settle();
        assert_eq!(window.host.job_state(PANEL), JobState::None);
        // It was the plugin that ended, and not its instance.
        assert_eq!(window.host.stores_created(), 1);
        assert_ne!(window.results().len(), 0);
    }
}

/// What changes while a search goes on: the folders, a file that is gone, one that
/// cannot be read, and one that grew.
#[test]
fn a_search_goes_on_when_the_disk_changes() {
    let place = Place::new("search-changes");
    let large = format!("{}\nneedle\n", hay(1, 9_000_000));
    for name in ["a.txt", "b.txt", "c.txt", "d.txt", "e.txt"] {
        place.add(name, "needle\n");
    }
    place.add("a.txt", &large);
    let mut window = Window::new(&[&place], "");
    window.act(Did::Submit(QUERY), "needle");
    // The names are read, and the first file in part.
    for _ in 0..3 {
        window.next_job();
    }
    let lines = window.lines();
    let mut texts = lines.iter();
    assert!(texts.any(|line| line.starts_with("Searching")), "{lines:?}");
    let path = |name: &str| place.path().join(name);
    let removed = std::fs::remove_file(path("b.txt"));
    removed.unwrap_or_else(|error| panic!("{error}"));
    let grown = std::fs::write(path("c.txt"), "x\n".repeat(200_000) + "needle\n");
    grown.unwrap_or_else(|error| panic!("{error}"));
    #[cfg(unix)]
    let is_refused = {
        use std::os::unix::fs::PermissionsExt;
        let none = std::fs::Permissions::from_mode(0o0);
        let set = std::fs::set_permissions(path("d.txt"), none);
        set.unwrap_or_else(|error| panic!("{error}"));
        // Root can read it.
        std::fs::read(path("d.txt")).is_err()
    };
    #[cfg(not(unix))]
    let is_refused = false;
    window.settle();
    let lines = window.lines();
    let has = |text: &str| lines.iter().any(|line| line.starts_with(text));
    assert!(has("b.txt: "), "{lines:?}");
    assert_eq!(has("d.txt: "), is_refused, "{lines:?}");
    let count = if is_refused { 3 } else { 4 };
    assert!(
        has(&format!("{count} results in {count} files")),
        "{lines:?}"
    );
    assert!(has("200001:1 needle"), "{lines:?}");

    // Another folder in the middle, also when the job that draws has just ended.
    for is_done in [false, true] {
        window
            .host
            .set_roots(vec![place.root()], &mut window.buffer);
        window.settle();
        window.act(Did::Submit(QUERY), "needle");
        window.next_job();
        let call = window.host.start_job(&window.buffer);
        let call = call.unwrap_or_else(|| panic!("no job"));
        if is_done {
            call.run();
            window.host.set_roots(Vec::new(), &mut window.buffer);
        } else {
            let worker = std::thread::spawn(|| call.run());
            std::thread::sleep(Duration::from_millis(20));
            window.host.set_roots(Vec::new(), &mut window.buffer);
            assert!(worker.join().is_ok());
        }
        window.host.finish_jobs(&mut window.buffer);
        window.settle();
        let lines = window.lines();
        assert!(
            lines
                .iter()
                .any(|line| line.ends_with("The folders have changed: search again")),
            "{lines:?}"
        );
    }
}

/// A press goes to the result that the panel shows, also when the user has just asked
/// for the next page.
#[test]
fn a_press_opens_the_result_that_is_shown() {
    let mut window = Window::new(&[], &"fold\n".repeat(500));
    window.search("fold");
    window.act(Did::Press(NEXT), "fold");
    // The page is not drawn yet.
    for line in [0, 200] {
        window.press(0, "fold");
        let showing = window.host.take_showing();
        let start = line * 5;
        assert!(
            matches!(&showing, Some(Showing::Range(range)) if *range == (start..start + 4)),
            "{showing:?}"
        );
        window.settle();
    }
    // Those of the search before say nothing about the next one.
    window.act(Did::Submit(QUERY), "old");
    window.press(0, "old");
    assert!(window.host.take_showing().is_none());
    // After the last page there is none, also for a user who presses fast.
    window.search("fold");
    for _ in 0..4 {
        window.act(Did::Press(NEXT), "fold");
    }
    window.settle();
    let lines = window.lines();
    assert!(
        lines.iter().any(|line| line == "401\u{2013}500 of 500"),
        "{:?}",
        &lines[..8]
    );
    // More pages than there are numbers for.
    for _ in 0..310 {
        window.act(Did::Press(PREVIOUS), "fold");
        window.settle();
        window.act(Did::Press(NEXT), "fold");
        window.settle();
    }
    window.press(3, "fold");
    let showing = window.host.take_showing();
    let start = 403 * 5;
    assert!(
        matches!(&showing, Some(Showing::Range(range)) if *range == (start..start + 4)),
        "{showing:?}"
    );
}

/// The tree of a job counts only once Pleat has it, and the user can press before.
#[test]
fn a_press_opens_what_was_shown_when_a_drawing_is_dropped() {
    let mut window = Window::new(&[], &"fold\n".repeat(500));
    for did in [Did::Press(NEXT), Did::Submit(QUERY)] {
        let is_same = matches!(did, Did::Press(_));
        window.search("fold");
        window.act(did, "fold");
        for _ in 0..2 {
            // The job has drawn, and its end is not known yet.
            let Some(call) = window.host.start_job(&window.buffer) else {
                break;
            };
            call.run();
            window.press(1, "fold");
            let showing = window.host.take_showing();
            assert_eq!(
                matches!(&showing, Some(Showing::Range(range)) if *range == (5..9)),
                is_same,
                "{showing:?}"
            );
            if is_same {
                break;
            }
        }
        window.settle();
    }
}

/// The lines of the results that a stopped job found come after it.
#[test]
fn the_first_job_that_stops_leaves_whole_results() {
    let text = "a needle in the hay\n".to_owned() + &hay(1, 15_000_000);
    let mut window = Window::new(&[], &text);
    let mut has_found = false;
    // When the job finds it depends on the computer.
    for time in [5, 10, 20, 40, 80, 160, 320, 640] {
        window.act(Did::Submit(QUERY), "needle");
        // It only makes the engines.
        window.next_job();
        let call = window.host.start_job(&window.buffer);
        let call = call.unwrap_or_else(|| panic!("no job"));
        let worker = std::thread::spawn(|| call.run());
        std::thread::sleep(Duration::from_millis(time));
        window.host.stop_jobs(PANEL, &mut window.buffer);
        assert!(worker.join().is_ok());
        window.settle();
        assert_eq!(window.host.job_state(PANEL), JobState::None);
        assert_eq!(window.host.stores_created(), 1);
        let lines = window.lines();
        if lines[3..] == ["Stopped: 0 results"] {
            continue;
        }
        let expected = ["Stopped: 1 result", "1:3 a needle in the hay"];
        assert_eq!(lines[3..], expected, "{time}");
        has_found = true;
        break;
    }
    assert!(has_found);
}

/// The names of a large folder: a job reads a part of them, and asks often whether it
/// is cancelled.
#[test]
fn a_large_folder_has_enough_fuel() {
    let place = Place::new("search-names");
    for index in 0..20_000 {
        place.add(
            &format!("a file with a name of some length {index}.txt"),
            "",
        );
    }
    place.add("last.txt", "needle\n");
    let mut window = Window::new(&[&place], "");
    polls::take_most();
    window.search("needle");
    let silent = polls::take_most();
    assert!(silent <= MOST_SILENT, "{silent}");
    let most = Limits::default().background_fuel / 4 * 3;
    assert!(window.most.0 <= most, "{:?}", window.most);
    let lines = window.lines();
    assert!(
        lines.iter().any(|line| line == "1 result in 1 file"),
        "{lines:?}"
    );
}

#[test]
fn a_document_gives_its_results_and_selects_one() {
    let text = "\u{1f600} Fold\nfold fold\n";
    let mut window = Window::new(&[], text);
    window.search("fold");
    let start = [
        "In: this document",
        "\u{25a1} Regular expression",
        "\u{25a1} Match case",
    ];
    let lines = window.lines();
    assert_eq!(lines[..3], start);
    let results = [
        "3 results",
        "1:4 \u{1f600} Fold",
        "2:1 fold fold",
        "2:6 fold fold",
    ];
    assert_eq!(lines[3..], results);
    window.press(0, "fold");
    let showing = window.host.take_showing();
    assert!(
        matches!(&showing, Some(Showing::Range(range)) if *range == (5..9)),
        "{showing:?}"
    );
    window.act(Did::Press(CASE), "fold");
    window.settle();
    assert_eq!(window.lines()[2..4], ["\u{25a0} Match case", "2 results"]);
    window.act(Did::Press(EXPRESSION), "(fo");
    window.settle();
    assert_eq!(window.lines()[3..], ["unclosed group"]);
    window.search("^f.*d$");
    assert_eq!(window.lines()[3..], ["1 result", "2:1 fold fold"]);
    // The text is another one: the first press searches again.
    let edited = window.buffer.replace(0..0, "fold\n");
    assert!(edited.is_ok());
    window.press(0, "^f.*d$");
    assert!(window.host.take_showing().is_none());
    window.settle();
    assert_eq!(
        window.lines()[3..],
        ["2 results", "1:1 fold", "3:1 fold fold"]
    );
    window.act(Did::Press(SCOPE), "fold");
    window.settle();
    assert_eq!(
        window.lines()[3..],
        ["No folder is open"],
        "{:?}",
        window.lines()
    );
}

/// The slowest searches stay within three quarters of the fuel of a job, and drawing within
/// that of a call which the user waits for.
#[test]
fn the_search_has_enough_fuel() {
    let text = hay(1, 9_000_000);
    let long: String = text
        .chars()
        .filter(|c| *c != '\n')
        .take(3_000_000)
        .collect();
    let mut over = Vec::new();
    let limits = Limits::default();
    for text in [&text, &long] {
        let mut window = Window::new(&[], text);
        window.act(Did::Press(EXPRESSION), "");
        window.settle();
        for query in [
            "e",
            ".",
            "nothing",
            r"\w+\s\w+",
            r"[^ ]{20,50}x",
            r"(\w+ ){5}q",
            ".*q",
            r"(?i)(fold|window|text|dle|nee)+\b",
            r"(\bna\w+\b ?)+q",
            r"\Aq|q\z",
            r"(a|b|c|d|e|f|x|t|w|n)*?(=|;)[a-z]{3,9}Q",
        ] {
            window.most = (0, 0);
            polls::take_most();
            window.search(query);
            let (job, call) = window.most;
            let silent = polls::take_most();
            if silent > MOST_SILENT
                || job > limits.background_fuel / 4 * 3
                || call > limits.fuel / 5 * 4
            {
                over.push((query, window.most, silent));
            }
        }
    }
    assert!(over.is_empty(), "{over:#?}");
}

/// Expressions with so many states that the filter gives up, or that look at the ends of
/// words that are not ASCII. The first jobs of each are enough to see it, and each of
/// them asks often whether it is cancelled.
#[test]
fn a_slow_expression_has_enough_fuel() {
    let short = "na\u{ef}ve text fold \u{e9}\n".repeat(8_000);
    let long = "\u{e9}a word fee and more of it ".repeat(100) + "\n";
    let long = long.repeat(60);
    let ascii = long.replace('\u{e9}', "");
    let line = long.replace('\n', " ").repeat(10);
    let most = Limits::default().background_fuel / 4 * 3;
    let mut over = Vec::new();
    for text in [&hay(1, 300_000), &short, &long, &ascii, &line] {
        let mut window = Window::new(&[], text);
        window.act(Did::Press(EXPRESSION), "");
        window.settle();
        for query in [
            r"q\b",
            "q*",
            r"(\bna\w+\b ?)+q",
            r"(?:[a-z ]{1,60}){1,12}Q",
            r"(e|f).{200}Q",
            r"\b.*.*.*.*.*.*.*.*Q",
            r"\b(\w+\s*){1,12}Q",
            r"\b[a-z ]{1,300}Q",
            r"\b(.?){100}Q",
            r"(\w{1,8} ?){1,3}Q",
        ] {
            window.act(Did::Submit(QUERY), query);
            // The first job only makes the engines.
            window.most = (0, 0);
            window.next_job();
            polls::take_most();
            for _ in 0..7 {
                window.next_job();
            }
            let silent = polls::take_most();
            if window.most.0 > most || silent > MOST_SILENT {
                over.push((query, window.most.0, silent));
            }
        }
    }
    assert!(over.is_empty(), "{over:#?}");
}

/// The longest line that is searched, and expressions that go through all of a long one.
#[test]
fn a_long_line_has_enough_fuel() {
    let most = Limits::default().background_fuel / 4 * 3;
    let mut over = Vec::new();
    for (length, queries) in [
        (15_999_999, &["b", "c", r"\bb"][..]),
        (999_999, &["a*b", "[^x]*b$", "a+", "a.*?b", "a{20}"]),
    ] {
        let line = "a".repeat(length) + "b\n";
        let mut window = Window::new(&[], &line);
        window.act(Did::Press(EXPRESSION), "");
        window.settle();
        for query in queries {
            window.most = (0, 0);
            polls::take_most();
            window.search(query);
            let silent = polls::take_most();
            if window.most.0 > most || silent > MOST_SILENT {
                over.push((query, window.most, silent));
            }
            let lines = window.lines();
            assert!(lines[3].contains("result"), "{query}: {lines:?}");
        }
    }
    assert!(over.is_empty(), "{over:#?}");
}

/// The memory of the plugin holds the most results and the longest line together.
#[test]
fn the_most_results_and_the_longest_line_fit() {
    let place = Place::new("search-large");
    place.add("a.txt", &"b\n".repeat(999_990));
    place.add("b.txt", &("a".repeat(15_999_999) + "b\n"));
    place.add("c.txt", &"b\n".repeat(20));
    let mut window = Window::new(&[&place], "");
    window.search("b");
    let lines = window.lines();
    let full = "Stopped: there are more than 1,000,000 results";
    assert!(lines.iter().any(|line| line == full), "{:?}", &lines[..6]);
    assert_eq!(window.host.stores_created(), 1);
}
