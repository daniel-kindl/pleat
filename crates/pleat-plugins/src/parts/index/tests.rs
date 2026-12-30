use std::collections::HashMap;

use pleat_kernel::{Buffer, TextChange};

use super::{MAX_PARTS, Part, Parts};
use crate::parts::{Outline, PartIndex};

/// Where a language of a few lines can be cut: after an empty line, or after each
/// line of a block between two lines `~`. A line `=ab` gives the name `a` the
/// value `b`, and `?a` looks it up.
fn outline(text: &str, asked: &Outline, most: usize) -> Vec<Part> {
    let mut parts = Vec::new();
    let mut start = asked.start.offset;
    let mut state = asked.start.state.clone();
    while parts.len() < most {
        let part = part(text, start, state.as_deref(), asked);
        start += part.length;
        state.clone_from(&part.state);
        let is_known = asked
            .ends
            .iter()
            .any(|end| end.offset == start && end.state == state);
        parts.push(part);
        if is_known || start == text.len() {
            break;
        }
    }
    parts
}

fn part(text: &str, start: usize, state: Option<&str>, asked: &Outline) -> Part {
    let rest = &text[start..];
    let mut is_open = state.is_some();
    let mut at = 0;
    // The last place that is right, and what goes on there.
    let mut cut = None;
    for line in rest.split_inclusive('\n') {
        if cut.is_some() && at + line.len() > asked.bytes {
            break;
        }
        at += line.len();
        if line == "~\n" {
            is_open = !is_open;
        }
        if line == "\n" || is_open {
            cut = Some((at, is_open));
            if asked.ends.iter().any(|end| end.offset == start + at) {
                break;
            }
        }
    }
    let is_end = at == rest.len();
    let (length, is_open) = cut.unwrap_or((at, is_open));
    // It looked at the line that it did not take.
    let next = rest[at..].split_inclusive('\n').next().map_or(0, str::len);
    let names = |mark: char| {
        let lines = rest[..length].split('\n');
        lines.filter_map(move |line| line.strip_prefix(mark))
    };
    let mut defines: Vec<(String, String)> = Vec::new();
    for line in names('=').filter(|line| line.len() == 2 && line.is_ascii()) {
        let (name, value) = line.split_at(1);
        if defines.iter().all(|(known, _)| known != name) {
            defines.push((name.to_owned(), value.to_owned()));
        }
    }
    Part {
        length,
        seen: if is_end { rest.len() + 1 } else { at + next },
        state: is_open.then(|| "~".to_owned()),
        defines,
        uses: names('?').map(str::to_owned).collect(),
    }
}

fn all(parts: &Parts) -> Vec<PartIndex> {
    std::iter::successors(Some(parts.at(0)), |index| parts.after(*index)).collect()
}

/// Asks until nothing is wrong. Returns how many parts the answers had.
fn settle(parts: &mut Parts, text: &str, most: usize) -> usize {
    let mut count = 0;
    while let Some(asked) = parts.question(24, 4) {
        let answer = outline(text, &asked, most);
        count += answer.len();
        assert!(count < 2 * text.len() + 100, "it does not end");
        parts.answer(answer);
    }
    count
}

/// The state of the text at `offset`, read from its beginning.
fn state_at(text: &str, offset: usize) -> Option<String> {
    let marks = text[..offset].split_inclusive('\n');
    (marks.filter(|line| *line == "~\n").count() % 2 == 1).then(|| "~".to_owned())
}

/// What is known is as a reader of the whole text finds it.
fn check(parts: &mut Parts, text: &str, drawn: &mut HashMap<u64, (String, Option<String>)>) {
    let mut start = 0;
    let mut values: HashMap<String, String> = HashMap::new();
    let places = all(parts);
    for index in &places {
        let known = parts.get(*index);
        assert_eq!(known.start, start);
        assert!(known.is_right && !known.is_changed, "{known:?}");
        assert!(known.length > 0 || text.is_empty(), "{known:?}");
        start += known.length;
        for line in text[known.start..start].split('\n') {
            if let Some(line) = line
                .strip_prefix('=')
                .filter(|line| line.len() == 2 && line.is_ascii())
            {
                let (name, value) = line.split_at(1);
                values
                    .entry(name.to_owned())
                    .or_insert_with(|| value.to_owned());
            }
        }
    }
    assert_eq!(start, text.len());
    for index in places {
        let known = parts.get(index);
        let own = &text[known.start..known.start + known.length];
        let render = parts.render(index);
        assert_eq!(
            (render.start.offset, render.length),
            (known.start, known.length)
        );
        assert_eq!(render.start.state, state_at(text, known.start), "{own:?}");
        // What was drawn under a number shows the same text still.
        let shown = (own.to_owned(), render.start.state);
        let before = drawn.entry(known.id).or_insert_with(|| shown.clone());
        assert_eq!(*before, shown);
        for name in own.split('\n').filter_map(|line| line.strip_prefix('?')) {
            let found = render.names.iter().find(|(known, _)| known == name);
            assert_eq!(found.map(|(_, value)| value), values.get(name), "{name}");
        }
        assert_eq!(parts.at(known.start).start, known.start);
    }
}

#[test]
fn random_edits_leave_the_parts_of_the_new_text() {
    let pieces = [
        "a",
        "b\n",
        "\n",
        "\n\n",
        "~\n",
        "~",
        "=ab\n",
        "=ac\n",
        "=b1\n",
        "?a\n",
        "?b\n",
        "\u{e9}",
        "cc\n\ndd\n\n",
        "",
    ];
    for seed in 0..60 {
        let mut random: u64 = seed;
        let mut below = |limit: usize| {
            // The generator of Knuth's MMIX; its high bits are the good ones.
            random = random.wrapping_mul(6_364_136_223_846_793_005);
            random = random.wrapping_add(1_442_695_040_888_963_407);
            usize::try_from(random >> 33).unwrap_or(0) % limit
        };
        let text: String = (0..below(80))
            .map(|_| pieces[below(pieces.len())])
            .collect();
        let mut buffer = Buffer::from_text(&text);
        buffer.take_changes();
        let mut parts = Parts::new(buffer.len());
        let mut drawn = HashMap::new();
        for _ in 0..60 {
            // Sometimes several edits before the renderer answers, or only a part of
            // the answers.
            for _ in 0..below(4) {
                let mut place = || {
                    let mut offset = below(buffer.len() + 1);
                    while !buffer.text().is_char_boundary(offset) {
                        offset -= 1;
                    }
                    offset
                };
                let (from, to) = (place(), place());
                let range = from.min(to)..from.max(to).min(from.min(to) + 12);
                let range = if buffer.text().is_char_boundary(range.end) {
                    range
                } else {
                    range.start..range.start
                };
                let result = match below(8) {
                    0 => {
                        buffer.undo();
                        Ok(())
                    }
                    1 => {
                        buffer.redo();
                        Ok(())
                    }
                    2 => buffer.replace(0..buffer.len(), pieces[below(pieces.len())]),
                    3 => {
                        let last = buffer.len()..buffer.len();
                        let edits = [last, range, 0..0];
                        buffer.replace_all(edits.map(|range| (range, "z\n\n".to_owned())))
                    }
                    _ => buffer.replace(range, pieces[below(pieces.len())]),
                };
                result.unwrap_or_else(|error| panic!("{error}"));
            }
            for change in buffer.take_changes().unwrap_or_default() {
                parts.change(change);
            }
            let text = buffer.text();
            if below(3) == 0 {
                if let Some(asked) = parts.question(24, 4) {
                    parts.answer(outline(&text, &asked, 1 + below(3)));
                }
                continue;
            }
            settle(&mut parts, &text, 1 + below(5));
            check(&mut parts, &text, &mut drawn);
        }
    }
}

/// A document of short paragraphs, all of whose parts are known.
fn paragraphs(count: usize) -> (Buffer, Parts) {
    let mut buffer = Buffer::from_text(&"aaaa\n\n".repeat(count));
    buffer.take_changes();
    let mut parts = Parts::new(buffer.len());
    settle(&mut parts, &buffer.text(), 1_000);
    (buffer, parts)
}

fn edit(buffer: &mut Buffer, parts: &mut Parts, range: std::ops::Range<usize>, text: &str) {
    let result = buffer.replace(range, text);
    result.unwrap_or_else(|error| panic!("{error}"));
    for change in buffer.take_changes().unwrap_or_default() {
        parts.change(change);
    }
}

#[test]
fn an_edit_asks_for_the_parts_around_it_alone() {
    let (mut buffer, mut parts) = paragraphs(20_000);
    let count = all(&parts).len();
    let numbers = |parts: &Parts| -> Vec<u64> {
        let places = all(parts).into_iter();
        places.map(|index| parts.get(index).id).collect()
    };
    for at in [60_002, 0, 119_998] {
        let before = numbers(&parts);
        edit(&mut buffer, &mut parts, at..at, "bb");
        let text = buffer.text();
        assert!(settle(&mut parts, &text, 1_000) <= 3, "at {at}");
        let after = numbers(&parts);
        let kept = before.iter().filter(|id| after.contains(id)).count();
        assert!(kept + 2 >= count, "{kept} of {count}");
    }
    // Two places far from each other, as after a replacement of all.
    edit(&mut buffer, &mut parts, 600..600, "b");
    edit(&mut buffer, &mut parts, 90_000..90_000, "b");
    let text = buffer.text();
    assert!(settle(&mut parts, &text, 1_000) <= 6);
}

/// What opens goes on through the document, and what closes it again does too.
#[test]
fn a_block_that_opens_changes_all_after_it() {
    let (mut buffer, mut parts) = paragraphs(500);
    edit(&mut buffer, &mut parts, 600..600, "~\n");
    // The part before the edit saw the line that is new.
    assert_eq!(parts.right_until(), Some(576));
    let text = buffer.text();
    let count = settle(&mut parts, &text, 1_000);
    assert!(count > 90, "{count}");
    check(&mut parts, &text, &mut HashMap::new());
    assert_eq!(parts.right_until(), None);
}

#[test]
fn the_first_value_of_a_name_counts() {
    let text =
        "?a\n?b\n\naaaaaaaaaaaaaaaaaaaaaaaaaa\n\n=a1\n\nbbbbbbbbbbbbbbbbbbbbbbbbbb\n\n=a2\n\n";
    let mut buffer = Buffer::from_text(text);
    buffer.take_changes();
    let mut parts = Parts::new(buffer.len());
    settle(&mut parts, text, 1);
    let names = |parts: &mut Parts| parts.render(parts.at(0)).names;
    let value = |value: &str| vec![("a".to_owned(), value.to_owned())];
    assert_eq!(names(&mut parts), value("1"));
    let version = parts.values_version();
    // The first one goes: the old value stays until the renderer has answered.
    let at = text.find("=a1").unwrap_or(0);
    edit(&mut buffer, &mut parts, at..at + 1, "x");
    assert_eq!(names(&mut parts), value("1"));
    settle(&mut parts, &buffer.text(), 1);
    assert_eq!(names(&mut parts), value("2"));
    assert_ne!(parts.values_version(), version);
    let version = parts.values_version();
    edit(&mut buffer, &mut parts, 0..0, "x\n");
    settle(&mut parts, &buffer.text(), 1);
    assert_eq!(parts.values_version(), version);
}

#[test]
fn a_new_part_stands_in_for_the_old_one_with_its_height() {
    let (mut buffer, mut parts) = paragraphs(100);
    let index = parts.at(240);
    let old = parts.get(index);
    parts.set_height(index, 50.);
    edit(&mut buffer, &mut parts, 241..241, "b");
    let changed = parts.get(parts.at(240));
    assert_eq!((changed.id, changed.height), (old.id, Some(50.)));
    assert!(changed.is_changed && !changed.is_right);
    let asked = parts.question(24, 4).unwrap_or_else(|| panic!("nothing"));
    let pairs = parts.answer(outline(&buffer.text(), &asked, 1_000));
    let new = parts.get(parts.at(240));
    assert_eq!(pairs, [(old.id, new.id)]);
    assert_eq!((new.height, new.is_right), (Some(50.), true));
    parts.forget_heights();
    assert_eq!(parts.get(parts.at(240)).height, None);
}

#[test]
fn a_document_of_too_many_parts_is_cut() {
    let text = "aaaa\n\n".repeat(1_000);
    let mut buffer = Buffer::from_text(&text);
    buffer.take_changes();
    for (count, size) in [(100, usize::MAX), (usize::MAX, 6_400)] {
        let mut parts = Parts::with_limits(buffer.len(), count, size);
        settle(&mut parts, &text, 30);
        assert!(parts.is_cut());
        let places = all(&parts);
        assert_eq!(places.len(), 100);
        // The last one is the rest of the text.
        let known = parts.get(places[99]);
        assert_eq!((known.start, known.is_right), (99 * 24, false));
        assert_eq!(known.start + known.length, text.len());
        // An edit before it is followed still, and one that makes room goes on.
        parts.change(TextChange {
            start: 0,
            removed: 6,
            inserted: 0,
        });
        settle(&mut parts, &text[6..], 30);
        assert!(parts.is_cut());
        parts.change(TextChange {
            start: 0,
            removed: 5_400,
            inserted: 0,
        });
        settle(&mut parts, &text[5_406..], 30);
        assert!(!parts.is_cut());
        assert_eq!(parts.right_until(), None);
    }
}

/// What takes the place of the parts that go has a state too, and it counts.
#[test]
fn the_rest_of_a_cut_document_has_room_for_its_state() {
    let count = 1_000;
    let part = |_| Part {
        length: 1,
        seen: 1,
        state: Some("a".repeat(256)),
        defines: Vec::new(),
        uses: Vec::new(),
    };
    for most in (10_000..10_640).step_by(8) {
        let mut parts = Parts::with_limits(count, usize::MAX, most);
        parts.answer((0..count).map(part).collect());
        assert!(parts.is_cut());
        assert!(parts.size() <= most, "{} of {most}", parts.size());
        let last = parts.at(count);
        assert_eq!(parts.state(last).map(|state| state.len()), Some(256));
    }
}

#[test]
fn the_parts_before_and_after_one_are_its_neighbors() {
    let (_, parts) = paragraphs(5_000);
    let places = all(&parts);
    assert!(places.len() > 1_000);
    let mut back = vec![parts.at(usize::MAX)];
    while let Some(index) = parts.before(back[back.len() - 1]) {
        back.push(index);
    }
    back.reverse();
    assert_eq!(back, places);
}

#[test]
fn another_instance_gives_the_parts_anew() {
    let text = "=ab\n\n~\none\ntwo\nthree\nfour\nfive\nsix\n~\n\n?a\n\n".repeat(5);
    let mut parts = Parts::new(text.len());
    let count = settle(&mut parts, &text, 4);
    let old = all(&parts).len();
    parts.doubt();
    // They keep their places, but none counts.
    assert_eq!(all(&parts).len(), old);
    assert_eq!(parts.right_until(), Some(0));
    let asked = parts
        .question(24, 4)
        .map(|asked| (asked.start.state, asked.ends));
    assert_eq!(asked, Some((None, Vec::new())));
    assert_eq!(settle(&mut parts, &text, 4), count);
    check(&mut parts, &text, &mut HashMap::new());
}

/// Each answer brings the next question, so none may look at all of a long document.
#[test]
fn a_question_does_not_look_at_each_wrong_part() {
    let count = 100_000;
    let mut parts = Parts::new(count);
    let part = |start: usize| Part {
        length: 1,
        seen: 1 + usize::from(start + 1 == count),
        state: None,
        defines: Vec::new(),
        uses: Vec::new(),
    };
    for start in (0..count).step_by(1_000) {
        parts.answer((start..start + 1_000).map(part).collect());
    }
    assert_eq!(parts.right_until(), None);
    parts.doubt();
    parts.visits.set(0);
    for start in 0..1_000 {
        let asked = parts.question(24, 4);
        assert_eq!(asked.map(|asked| asked.start.offset), Some(start));
        parts.answer(vec![part(start)]);
    }
    let most = 1_000 * (2 * super::CHUNK + parts.chunks.len());
    assert!(parts.visits.get() <= most, "{}", parts.visits.get());
}

/// Another instance gives all parts anew, and each answer can have definitions.
#[test]
fn the_old_values_stay_until_all_answers_came() {
    let text = "=ab\n\n?a\n\n=bc\n\n?b\n\n".repeat(200);
    let mut parts = Parts::new(text.len());
    settle(&mut parts, &text, 4);
    let last = parts.at(text.len());
    let names = parts.render(last).names;
    assert_ne!(names, Vec::new());
    parts.values.visits.set(0);
    parts.doubt();
    let mut answers = 0;
    while let Some(asked) = parts.question(24, 4) {
        parts.answer(outline(&text, &asked, 1));
        // The old values stay until then.
        assert_eq!(parts.render(parts.at(text.len())).names, names);
        answers += 1;
    }
    assert!(answers > 100, "{answers}");
    // Each answer looks only at what the old parts and the new ones define.
    let visits = parts.values.visits.get();
    assert!(visits <= 4 * 2 * 400, "{visits}");
    check(&mut parts, &text, &mut HashMap::new());
}

/// The renderer gives new names after each edit, and never comes to the end.
#[test]
fn names_whose_definitions_are_gone_do_not_pile_up() {
    let mut parts = Parts::with_limits(1_000, usize::MAX, 64_000);
    let mut most = 0;
    for step in 0..2_000 {
        let part = |defines| Part {
            length: 10,
            seen: 10,
            state: None,
            defines,
            uses: Vec::new(),
        };
        // The second one stays.
        let kept = vec![("kept".to_owned(), "a".to_owned())];
        let new = vec![(format!("name {step}"), "b".to_owned())];
        parts.answer(vec![part(new), part(kept)]);
        most = most.max(parts.size() + parts.values.old_size());
        assert!(parts.values.get("kept").is_some());
        parts.change(TextChange {
            start: 5,
            removed: 1,
            inserted: 1,
        });
    }
    // They stay as long as there is room for them, and no longer.
    assert!(most > 50_000 && most <= 64_000, "{most}");
}

/// A part of 10 bytes that defines these names.
fn defining(names: std::ops::Range<usize>, value: &str) -> Part {
    let names = names.map(|name| (format!("name {name}"), value.to_owned()));
    Part {
        length: 10,
        seen: 10,
        state: None,
        defines: names.collect(),
        uses: Vec::new(),
    }
}

/// An edit of a part costs what that part defines, however many definitions there are.
#[test]
fn an_edit_looks_only_at_its_own_definitions() {
    let mut parts = Parts::new(20_010);
    let all = (0..2_000).map(|part| defining(part * 50..part * 50 + 50, "a"));
    parts.answer(std::iter::once(defining(0..0, "")).chain(all).collect());
    assert_eq!(parts.right_until(), None);
    parts.values.visits.set(0);
    let change = |start| TextChange {
        start,
        removed: 1,
        inserted: 1,
    };
    for _ in 0..500 {
        parts.change(change(5));
        parts.answer(vec![defining(0..0, "")]);
        parts.values_version();
    }
    assert_eq!(parts.values.visits.get(), 0);
    // One in the middle, and the names of the last part in the first one too.
    for step in 0..100 {
        let value = ["b", "c"][step % 2];
        for (start, names) in [(10_015, 50_000..50_050), (5, 99_950..99_950 + step % 3)] {
            parts.change(change(start));
            parts.answer(vec![defining(names, value)]);
        }
        let last = if step % 3 > 0 { value } else { "a" };
        assert_eq!(parts.values.get("name 99950").as_deref(), Some(last));
        assert_eq!(parts.values.get("name 50000").as_deref(), Some(value));
        assert_eq!(parts.values.get("name 99999").as_deref(), Some("a"));
    }
    let visits = parts.values.visits.get();
    assert!(visits < 100 * 60 * 8, "{visits}");
}

/// There is always a place between two parts, also after many new ones at one place.
#[test]
fn many_new_definitions_at_one_place_keep_their_order() {
    let mut parts = Parts::new(20);
    parts.answer(vec![defining(0..2, "first"), defining(1..3, "last")]);
    for step in 0..400 {
        // A part becomes two, and the second of them goes on.
        parts.change(TextChange {
            start: 15,
            removed: 0,
            inserted: 10,
        });
        let new = if step % 2 == 0 {
            vec![defining(2..4, &step.to_string()), defining(1..3, "last")]
        } else {
            vec![defining(1..3, "last"), defining(2..4, &step.to_string())]
        };
        parts.answer(new);
        let mut known: HashMap<String, String> = HashMap::new();
        for index in all(&parts) {
            for (name, value) in parts.entry(index).defines() {
                let value = value.to_string();
                known.entry(name.to_string()).or_insert(value);
            }
        }
        for (name, value) in known {
            assert_eq!(parts.values.get(&name).as_deref(), Some(&*value), "{step}");
        }
    }
}

/// The old values count toward the same limit as the parts, whatever the plugin answers.
#[test]
fn the_old_values_have_room_in_the_limit() {
    let count = 14_000;
    let mut parts = Parts::new(count);
    let answers = |value: &str| -> Vec<Vec<Part>> {
        let part = |number: usize| Part {
            length: 1,
            seen: 1 + usize::from(number + 1 == count),
            state: None,
            defines: vec![(format!("name {number}"), value.repeat(4_096))],
            uses: Vec::new(),
        };
        let starts = (0..count).step_by(500);
        starts
            .map(|start| (start..start + 500).map(part).collect())
            .collect()
    };
    for value in ["a", "b"] {
        parts.doubt();
        for answer in answers(value) {
            parts.answer(answer);
            let size = parts.size() + parts.values.old_size();
            assert!(size <= super::MAX_SIZE, "{size}");
        }
        assert_eq!(parts.right_until(), None);
        for name in ["name 0", "name 13999"] {
            assert_eq!(parts.values.get(name), Some(value.repeat(4_096).into()));
        }
    }
    // Also if there is no room for all parts: those that go leave no old values.
    let mut parts = Parts::with_limits(count, usize::MAX, 10_000_000);
    for value in ["a", "b"] {
        parts.doubt();
        for answer in answers(value) {
            if parts.question(1, 1).is_none() {
                break;
            }
            parts.answer(answer);
            let size = parts.size() + parts.values.old_size();
            assert!(size <= 10_000_000, "{size}");
        }
        assert!(parts.is_cut());
    }
}

/// Another instance gives many small parts in place of one, always before the same
/// definition, and no answer looks at the others.
#[test]
fn definitions_before_the_same_one_do_not_move_the_others() {
    let (long, count) = (65_536, 100_000);
    let mut parts = Parts::new(long + count);
    let part = |length: usize, name: Option<String>| Part {
        length,
        seen: length,
        state: None,
        defines: name
            .map(|name| (name, "a".to_owned()))
            .into_iter()
            .collect(),
        uses: Vec::new(),
    };
    let others = (0..count).map(|number| part(1, Some(format!("old {number}"))));
    parts.answer(std::iter::once(part(long, None)).chain(others).collect());
    parts.doubt();
    for start in (0..long).step_by(MAX_PARTS) {
        parts.values.visits.set(0);
        let new = (start..start + MAX_PARTS).map(|number| part(1, Some(format!("new {number}"))));
        parts.answer(new.collect());
        let visits = parts.values.visits.get();
        assert!(visits <= 4 * MAX_PARTS, "{visits} at {start}");
    }
    // The first one of a name counts, among the new ones and the old ones.
    let first = |name: &str| part(1, Some(name.to_owned()));
    let mut again = first("old 99999");
    again.defines[0].1 = "b".to_owned();
    parts.change(TextChange {
        start: 0,
        removed: 1,
        inserted: 1,
    });
    parts.answer(vec![again]);
    parts.values.forget_old();
    assert_eq!(parts.values.get("old 99999").as_deref(), Some("b"));
    assert_eq!(parts.values.get("new 65535").as_deref(), Some("a"));
}

/// Another instance can give a few parts in place of nearly all, and that is one answer.
#[test]
fn an_answer_that_covers_many_parts_does_not_move_them() {
    let count = 100_000;
    let part = |length: usize, name: Option<String>| Part {
        length,
        seen: length,
        state: None,
        defines: name
            .map(|name| (name, "a".to_owned()))
            .into_iter()
            .collect(),
        uses: Vec::new(),
    };
    // None is left, or some before and after them. Each name is there twice.
    for (before, after) in [(0, 0), (10, 30_000)] {
        let mut parts = Parts::new(count);
        let name = |number: usize| format!("name {}", number % (count / 2));
        for start in (0..count).step_by(1_000) {
            let new = start..start + 1_000;
            parts.answer(new.map(|number| part(1, Some(name(number)))).collect());
        }
        parts.doubt();
        if before > 0 {
            let first = (0..before).map(|number| part(1, Some(name(number))));
            parts.answer(first.collect());
        }
        parts.values.visits.set(0);
        parts.moved.set(0);
        let version = parts.values_version();
        let long = (count - before - after) / 10;
        let mut new: Vec<_> = (0..10).map(|_| part(long, None)).collect();
        new[9].defines = vec![(name(70_001), "b".to_owned()), ("new".into(), "c".into())];
        parts.answer(new);
        let (moved, visits) = (parts.moved.get(), parts.values.visits.get());
        assert!(moved < 4 * super::CHUNK, "{moved}");
        assert!(visits < 100, "{visits}");
        assert_eq!(all(&parts).len(), before + 10 + after);
        let value = |parts: &Parts, number| parts.values.get(&name(number)).map(|v| v.to_string());
        if after > 0 {
            // The old values stay until the renderer has given all parts.
            assert_eq!(value(&parts, 5_000).as_deref(), Some("a"));
            assert_eq!(value(&parts, 20_001).as_deref(), Some("a"));
            assert_eq!(parts.values.get("new").as_deref(), Some("c"));
            parts.answer(
                (count - after..count)
                    .map(|number| part(1, Some(name(number))))
                    .collect(),
            );
        }
        assert_eq!(parts.right_until(), None);
        assert_ne!(parts.values_version(), version);
        // Of the names, those before and after them have a value, and the new one.
        assert_eq!(value(&parts, 5).is_some(), before > 0);
        assert_eq!(value(&parts, 15_000), None);
        assert_eq!(value(&parts, 20_001).as_deref(), Some("b"));
        let last = (after > 0).then_some("a");
        assert_eq!(value(&parts, 20_002).as_deref(), last);
        assert!(!parts.values.has_old());
    }
}

/// The first definition of a name counts, also after edits that cut and join the chunks.
#[test]
fn the_first_definition_counts_in_many_chunks() {
    let part = |number: usize| {
        let (name, value) = (format!("name {}", number % 97), number.to_string());
        Part {
            length: 10,
            seen: 10,
            state: None,
            defines: vec![(name, value)],
            uses: Vec::new(),
        }
    };
    let mut parts = Parts::new(30_000);
    for start in (0..3_000).step_by(1_000) {
        parts.answer((start..start + 1_000).map(part).collect());
    }
    let mut random: u64 = 1;
    let mut below = |limit: usize| {
        random = random.wrapping_mul(6_364_136_223_846_793_005);
        random = random.wrapping_add(1_442_695_040_888_963_407);
        usize::try_from(random >> 33).unwrap_or(0) % limit
    };
    let mut next = 3_000;
    for step in 0..300 {
        let count = parts.length / 10;
        let start = below(count);
        let removed = below(400).min(count - start);
        // Whole parts go, and others come at the beginning of the next one, or at the end.
        let inserted = 1 + below(400);
        parts.change(TextChange {
            start: start * 10,
            removed: removed * 10,
            inserted: inserted * 10,
        });
        while let Some(first) = parts.first_wrong() {
            let length = parts.entry(first).length;
            assert_eq!(length % 10, 0);
            let new = (length / 10).min(1 + below(300));
            parts.answer((next..next + new).map(part).collect());
            next += new;
        }
        let mut known: HashMap<String, String> = HashMap::new();
        for index in all(&parts) {
            for (name, value) in parts.entry(index).defines() {
                let value = value.to_string();
                known.entry(name.to_string()).or_insert(value);
            }
        }
        for (name, value) in known {
            assert_eq!(parts.values.get(&name).as_deref(), Some(&*value), "{step}");
        }
    }
    assert!(parts.chunks.len() > 5, "{}", parts.chunks.len());
}

/// Another instance gives answers that cover few old definitions or many. The old values stay
/// until the last answer, and then the first definition of each name counts.
#[test]
fn random_answers_of_another_instance_keep_the_values() {
    let mut random: u64 = 7;
    let mut below = |limit: usize| {
        random = random.wrapping_mul(6_364_136_223_846_793_005);
        random = random.wrapping_add(1_442_695_040_888_963_407);
        usize::try_from(random >> 33).unwrap_or(0) % limit
    };
    let count = 2_000;
    // There is always room for the old values, but not for many times as much.
    let most_size = 5_500_000;
    let mut parts = Parts::with_limits(count, usize::MAX, most_size);
    let values = |parts: &Parts| -> Vec<Option<String>> {
        let names = (0..1_000).map(|name| parts.values.get(&format!("name {name}")));
        names.map(|value| Some(value?.to_string())).collect()
    };
    let (mut next, mut most) = (0, 0);
    for _ in 0..40 {
        parts.doubt();
        let mut shown = values(&parts);
        let mut restarts = below(3);
        // Many definitions go at once, or in several answers.
        let kinds = [[10, 600, 3_000], [300, 900, 900]];
        let mut limits = kinds[below(2)];
        // Some names come and go.
        // With few of them, a definition often comes back with the value that it had.
        let mut names = [4, 200, 1_000, 1_000][below(4)];
        while let Some(start) = parts.right_until() {
            let limit = limits[below(3)];
            let covered = (1 + below(limit)).min(count - start);
            let length = [1, 1, covered.div_ceil(3)][below(3)];
            let mut new = Vec::new();
            let mut at = 0;
            while at < covered {
                let length = length.min(covered - at);
                at += length;
                next += 1;
                let mut value = |next: usize| {
                    let value = [next, below(3), below(3)][next % 3];
                    format!("{value:048}")
                };
                let values: Vec<_> = (0..4).map(|number| value(next + number)).collect();
                let defines = values.into_iter();
                let defines = defines.map(|value| (format!("name {}", below(names)), value));
                new.push(Part {
                    length,
                    seen: length,
                    state: None,
                    defines: defines.collect(),
                    uses: Vec::new(),
                });
            }
            most = most.max(parts.values.count());
            parts.answer(new);
            assert!(parts.size() + parts.values.old_size() < most_size);
            if parts.right_until().is_some() {
                let new = values(&parts);
                for (old, new) in shown.iter().zip(&new) {
                    assert!(old.is_none() || old == new, "{old:?} {new:?}");
                }
                // A name that is new has a value at once, and that one stays too.
                shown = new;
            }
            if restarts > 0 && parts.right_until().is_some_and(|until| until > 1_000) {
                // One more instance comes before all parts are known.
                restarts -= 1;
                names = [4, 200, 1_000, 1_000][below(4)];
                limits = kinds[below(2)];
                parts.doubt();
            }
        }
        let mut known: HashMap<String, String> = HashMap::new();
        for index in all(&parts) {
            for (name, value) in parts.entry(index).defines() {
                let value = value.to_string();
                known.entry(name.to_string()).or_insert(value);
            }
        }
        let known = (0..1_000).map(|name| known.remove(&format!("name {name}")));
        assert_eq!(values(&parts), known.collect::<Vec<_>>());
        assert!(!parts.values.has_old());
        let size = |entry: &super::Entry| -> usize {
            let defines = entry.defines().iter();
            defines
                .map(|(name, value)| super::size_of_value(name, value))
                .sum()
        };
        let sizes = all(&parts)
            .into_iter()
            .map(|index| size(parts.entry(index)));
        assert_eq!(parts.values.size(), sizes.sum::<usize>());
    }
    assert!(most > 10_000, "{most}");
}

/// The first definition of a name goes and comes back, and many others go between.
#[test]
fn an_old_value_stays_when_its_definition_comes_back() {
    let define = |name: &str, value: &str| (name.to_owned(), value.to_owned());
    let part = |length: usize, defines: Vec<(String, String)>| Part {
        length,
        seen: length,
        state: None,
        defines,
        uses: Vec::new(),
    };
    let others = || (0..5_000).map(|number| define(&format!("name {number}"), "a"));
    // With another definition of the name, and without one.
    for second in [vec![define("x", "B")], Vec::new()] {
        let mut parts = Parts::new(10_000);
        let mut new = vec![part(1, vec![define("x", "A")]), part(1, second)];
        new.extend(others().map(|other| part(1, vec![other])));
        new.push(part(10_000 - 5_002, Vec::new()));
        parts.answer(new);
        let version = parts.values_version();
        parts.doubt();
        let mut check = |new: Vec<Part>| {
            parts.answer(new);
            assert_eq!(parts.values.get("x").as_deref(), Some("A"));
            assert_eq!(parts.values_version(), version);
        };
        check(vec![part(1, Vec::new())]);
        let again = |value| {
            std::iter::once(define("x", value))
                .chain(others())
                .collect()
        };
        check(vec![part(5_001, again("A"))]);
        // They go once more, before the renderer has given all parts.
        let change = |start| TextChange {
            start,
            removed: 1,
            inserted: 1,
        };
        parts.change(change(5));
        parts.answer(vec![part(5_001, again("C"))]);
        assert_eq!(parts.values.get("x").as_deref(), Some("A"));
        assert!(parts.right_until().is_some());
        parts.answer(vec![part(10_000 - 5_002, Vec::new())]);
        assert_eq!(parts.values.get("x").as_deref(), Some("C"));
        assert_ne!(parts.values_version(), version);
    }
}

/// The names that a part uses are texts too, so many of them are not freed at once here.
#[test]
fn the_names_that_parts_use_count_when_they_are_freed() {
    let part = |length: usize, uses: usize| Part {
        length,
        seen: length,
        state: None,
        defines: Vec::new(),
        uses: (0..uses).map(|name| name.to_string()).collect(),
    };
    for (count, uses, is_much) in [(4_096, 256, true), (4_096, 0, false), (16, 256, true)] {
        let mut parts = Parts::new(count);
        for _ in (0..count).step_by(16) {
            parts.answer((0..16).map(|_| part(1, uses)).collect());
        }
        assert_eq!(parts.right_until(), None);
        parts.doubt();
        parts.answer(vec![part(count, 0)]);
        let taken = parts.taken.get();
        assert_eq!(taken, count * (1 + uses));
        assert_eq!(taken > super::values::MOST_FREED, is_much, "{taken}");
    }
}

/// What waits for the worker is bounded: more than that is freed where it is.
#[test]
fn a_worker_that_is_held_lets_little_wait() {
    use std::sync::mpsc::{Receiver, Sender, channel};
    use std::thread::{ThreadId, current};
    use std::time::Duration;

    /// Without a thread, the test fails and does not wait for ever.
    const LONGEST: Duration = Duration::from_secs(10);

    /// Says where it is freed, and waits there if it is told to.
    struct Thing {
        freed: Sender<ThreadId>,
        hold: Option<Receiver<()>>,
    }
    impl Drop for Thing {
        fn drop(&mut self) {
            let _ = self.freed.send(current().id());
            if let Some(hold) = &self.hold {
                let _ = hold.recv_timeout(LONGEST);
            }
        }
    }

    let worker = super::values::Worker::new();
    let (freed, places) = channel();
    let (release, hold) = channel();
    let thing = |hold| {
        Box::new(Thing {
            freed: freed.clone(),
            hold,
        })
    };
    worker.free(thing(Some(hold)));
    // The worker has it now, and does not come back.
    let other = places
        .recv_timeout(LONGEST)
        .unwrap_or_else(|error| panic!("{error}"));
    assert_ne!(other, current().id());
    for _ in 0..super::values::MOST_WAITING {
        worker.free(thing(None));
    }
    assert!(places.try_recv().is_err());
    worker.free(thing(None));
    assert_eq!(places.try_recv(), Ok(current().id()));
    drop(release);
    for _ in 0..super::values::MOST_WAITING {
        assert_eq!(places.recv_timeout(LONGEST), Ok(other));
    }
}

/// Two new instances come in a row, and many definitions go each time. A name that only the
/// first of them had keeps its value until all parts are known.
#[test]
fn a_value_stays_when_many_definitions_go_twice() {
    let part = |length: usize, names: Vec<(String, String)>, uses: &[&str]| Part {
        length,
        seen: length,
        state: None,
        defines: names,
        uses: uses.iter().map(ToString::to_string).collect(),
    };
    let define = |name: &str, value: &str| (name.to_owned(), value.to_owned());
    let others = |own: usize| -> Vec<_> {
        let names = own * 250..own * 250 + 250;
        names
            .map(|name| define(&format!("name {name}"), "a"))
            .collect()
    };
    // Another definition of the name in a later part, or none. It comes back, or it does not.
    for (is_twice, again) in [
        (true, None),
        (false, None),
        (true, Some("A")),
        (false, Some("C")),
    ] {
        let mut parts = Parts::new(200);
        let all = |parts: &mut Parts, first: Vec<_>, later: Vec<_>| {
            let mut new: Vec<_> = (0..17).map(|own| part(1, others(own), &[])).collect();
            new[3].defines.extend(first);
            new.push(part(1, later, &[]));
            parts.answer(new);
        };
        all(&mut parts, Vec::new(), Vec::new());
        parts.doubt();
        let later = is_twice.then(|| define("x", "B")).into_iter().collect();
        all(&mut parts, vec![define("x", "A")], later);
        let shown = |parts: &Parts| parts.values.get("x").map(|value| value.to_string());
        assert_eq!(shown(&parts).as_deref(), Some("A"));
        let version = parts.values_version();
        parts.doubt();
        parts.answer(vec![part(17, Vec::new(), &["x"])]);
        assert_eq!(shown(&parts).as_deref(), Some("A"));
        assert_eq!(parts.render(parts.at(0)).names, [define("x", "A")]);
        assert_eq!(parts.values.get("name 7").as_deref(), Some("a"));
        // A part of the rest is known, and the end is not.
        let names = again.map(|value| define("x", value)).into_iter().collect();
        parts.answer(vec![part(1, names, &[])]);
        assert!(parts.right_until().is_some());
        assert_eq!(shown(&parts).as_deref(), Some("A"));
        assert_eq!(parts.values_version(), version);
        parts.answer(vec![part(182, Vec::new(), &[])]);
        assert_eq!(parts.right_until(), None);
        assert_ne!(parts.values_version(), version);
        assert_eq!(shown(&parts).as_deref(), again);
        assert_eq!(parts.values.get("name 7"), None);
        assert!(!parts.values.has_old());
    }
}

/// The same, but in several answers, none of which takes many definitions.
#[test]
fn a_value_stays_when_definitions_go_in_several_answers() {
    let part = |length: usize, defines: Vec<(String, String)>, uses: &[&str]| Part {
        length,
        seen: length,
        state: None,
        defines,
        uses: uses.iter().map(ToString::to_string).collect(),
    };
    let define = |name: &str, value: &str| (name.to_owned(), value.to_owned());
    let mut parts = Parts::new(200);
    let all = |parts: &mut Parts, kind: &str, first: Vec<_>, later: Vec<_>| {
        let names = |own: usize| (own * 250..own * 250 + 250).map(|name| format!("{kind} {name}"));
        let own = |own| names(own).map(|name| (name, "v".repeat(48))).collect();
        let mut new: Vec<_> = (0..17).map(|number| part(1, own(number), &[])).collect();
        new[3].defines.extend(first);
        new.push(part(1, later, &[]));
        parts.answer(new);
    };
    all(&mut parts, "old", Vec::new(), Vec::new());
    parts.doubt();
    all(
        &mut parts,
        "new",
        vec![define("x", "A")],
        vec![define("x", "B")],
    );
    let version = parts.values_version();
    parts.doubt();
    for length in [10, 7] {
        parts.answer(vec![part(length, Vec::new(), &["x"])]);
        assert_eq!(parts.render(parts.at(0)).names, [define("x", "A")]);
        assert!(parts.values.get("old 4000").is_some());
        assert!(parts.values.get("new 4000").is_some());
        assert_eq!(parts.values_version(), version);
    }
    parts.answer(vec![part(1, vec![define("x", "B")], &[])]);
    assert_eq!(parts.values.get("x").as_deref(), Some("A"));
    parts.answer(vec![part(182, Vec::new(), &[])]);
    assert_eq!(parts.values.get("x").as_deref(), Some("B"));
    assert_eq!(parts.values.get("new 4000"), None);
    assert!(!parts.values.has_old());
}
