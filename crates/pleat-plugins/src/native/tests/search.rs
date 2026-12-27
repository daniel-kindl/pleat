//! The bundled plugin `search` in the sandbox, with the limits that it has there
//! (AC-032a, plan increment 13e).

use std::collections::BTreeMap;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use pleat_kernel::Buffer;

use super::{WASM_TARGET, built, cargo_plugin, host_with, written};
use crate::tests::folders::Place;
use crate::{Did, Grants, JobState, Limits, NodeKind, PluginHost, RenderReason, Showing, Tree};

const PANEL: &str = "pleat.search.results";

/// The action numbers of the panel.
const QUERY: u16 = 1;
const SCOPE: u16 = 2;
const EXPRESSION: u16 = 3;
const CASE: u16 = 4;
const NEXT: u16 = 6;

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
        while let Some(call) = self.host.start_job(&self.buffer) {
            let before = self.fuel();
            call.run();
            // The next job is another call, but this one has the largest part.
            self.host.finish_jobs(&mut self.buffer);
            self.most.0 = self.most.0.max(self.fuel() - before);
            assert_eq!(self.host.diagnostics(), []);
        }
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

    // The user stops it in the middle, and the results so far stay.
    window.act(Did::Submit(QUERY), "e");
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
    assert_eq!(window.host.job_state(PANEL), JobState::None);
    assert!(window.host.start_job(&window.buffer).is_none());
    assert_eq!(window.host.diagnostics(), []);
    let stopped = window.lines();
    assert!(
        stopped.iter().any(|line| line.starts_with("Stopped: ")),
        "{stopped:?}"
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
    window.act(Did::Press(100), "fold");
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
    window.act(Did::Press(100), "^f.*d$");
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

/// The slowest searches stay within half of the fuel of a job, and drawing within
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
            window.search(query);
            eprintln!("zz {query} {:?}", window.most);
            let (job, call) = window.most;
            if job > limits.background_fuel / 2 || call > limits.fuel / 5 * 4 {
                over.push((query, window.most));
            }
        }
    }
    assert!(over.is_empty(), "{over:#?}");
}

/// Expressions with so many states that the fast engine gives up, or that look at the
/// ends of words that are not ASCII. The first jobs of each are enough to see it.
#[test]
fn a_slow_expression_has_enough_fuel() {
    let short = "na\u{ef}ve text fold \u{e9}\n".repeat(8_000);
    let long = "\u{e9}a word fee and more of it ".repeat(100) + "\n";
    let long = long.repeat(60);
    let ascii = long.replace('\u{e9}', "");
    let most = Limits::default().background_fuel / 4 * 3;
    let mut over = Vec::new();
    for text in [&hay(1, 300_000), &short, &long, &ascii] {
        let mut window = Window::new(&[], text);
        window.act(Did::Press(EXPRESSION), "");
        window.settle();
        for query in [
            r"q\b",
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
            let mut zz = 0;
            for _ in 0..8 {
                let before = window.fuel();
                let Some(call) = window.host.start_job(&window.buffer) else {
                    break;
                };
                call.run();
                window.host.finish_jobs(&mut window.buffer);
                assert_eq!(window.host.diagnostics(), [], "{query}");
                let used = window.fuel() - before;
                zz = zz.max(used);
                if used > most {
                    over.push((query, used));
                }
            }
            eprintln!("zz slow {query} {zz}");
        }
    }
    assert!(over.is_empty(), "{over:#?}");
}

/// The longest line that is searched, from its start to its end and back.
#[test]
fn the_longest_line_has_enough_fuel() {
    let line = "a".repeat(15_999_999) + "b\n";
    let most = Limits::default().background_fuel / 4 * 3;
    let mut over = Vec::new();
    let mut window = Window::new(&[], &line);
    window.act(Did::Press(EXPRESSION), "");
    window.settle();
    for query in ["b", "a*b", "[^x]*b$", "a+", "a{1000}", "a.*?b", "c"] {
        window.most = (0, 0);
        window.search(query);
        eprintln!("zz {query} {:?}", window.most);
        if window.most.0 > most {
            over.push((query, window.most));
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
