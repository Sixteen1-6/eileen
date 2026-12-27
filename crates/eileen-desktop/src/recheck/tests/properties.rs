//! What holds for the second look whatever happens to a window.

use proptest::prelude::*;

use super::*;

/// The names of the items a list shows. Some differ only by a number or a time, and one is not
/// loaded yet.
const ITEMS: [&str; 8] =
    ["Report", "Budget", "Track 1", "Track 2", "At 10:00", "At 10:05", "Notes", ""];

/// How an app builds the rows of a list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Shape {
    Items,
    Groups,
    Flat,
}

/// Which elements an app gives an item when the list changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ids {
    /// Its own, wherever it goes.
    Item,
    /// Those of its place.
    Place,
    /// New ones.
    New,
}

/// How an app shows a list.
#[derive(Debug, Clone, Copy)]
struct App {
    shape: Shape,
    ids: Ids,
    /// Whether each row starts with a text that they all have.
    leads: bool,
    /// How many more lines they all have.
    lines: usize,
    button: &'static str,
}

impl App {
    /// A window with a heading, a clock and a row for each of `items`, and the index and the row
    /// of each button. A row that is `done` has none.
    fn show(
        self,
        items: &[usize],
        (heading, clock, done): (&str, usize, u8),
    ) -> (ElementTree, Vec<(u32, usize)>) {
        let mut lines = vec![
            "1 Window Files".to_owned(),
            format!(" 4 Text {heading}"),
            format!(" 2 Text 0:4{clock}"),
            " 3 List".to_owned(),
        ];
        let is_done = |place: usize| done & (1 << place) != 0;
        for (place, item) in items.iter().enumerate() {
            let twin = items[..place].iter().filter(|other| *other == item).count();
            let own = match self.ids {
                Ids::Item => 1_000 * (1 + item) + 100 * twin,
                Ids::Place => 1_000 * (1 + place),
                Ids::New => 1_000 * (1 + place) + 100_000 * (1 + clock),
            };
            match self.shape {
                Shape::Items => lines.push(format!("  {own} ListItem")),
                Shape::Groups => lines.push(format!("  {own} Group")),
                Shape::Flat => {}
            }
            let more = (0..self.lines).map(|line| format!("Line {line}"));
            let texts = self.leads.then(|| "New".to_owned()).into_iter();
            for (at, text) in (1..).zip(texts.chain([ITEMS[*item].to_owned()]).chain(more)) {
                lines.push(format!("   {} Text {text}", own + at));
            }
            if is_done(place) {
                lines.push(format!("   {} Text Done", own + 98));
            } else {
                lines.push(format!("   {} Button {}", own + 99, self.button));
            }
        }
        let tree = tree(&lines.join("\n"));
        let is_button = |index: &u32| {
            tree.nodes[usize::try_from(*index).unwrap()].info.control_type == "Button"
        };
        let count = u32::try_from(tree.nodes.len()).unwrap();
        let rows = (0..items.len()).filter(|place| !is_done(*place));
        let buttons = (0..count).filter(is_button).zip(rows).collect();
        (tree, buttons)
    }
}

fn apps() -> impl Strategy<Value = App> {
    let shape = prop::sample::select(vec![Shape::Items, Shape::Groups, Shape::Flat]);
    let ids = prop::sample::select(vec![Ids::Item, Ids::Place, Ids::New]);
    let button = prop::sample::select(vec!["Open", "Delete"]);
    let lines = prop::sample::select(vec![0, 2, NAMES + 4]);
    (shape, ids, any::<bool>(), lines, button).prop_map(|(shape, ids, leads, lines, button)| App {
        shape,
        ids,
        leads,
        lines,
        button,
    })
}

/// The items of a list, and those after a few changes to it.
fn lists() -> impl Strategy<Value = (Vec<usize>, Vec<usize>)> {
    let edit = (0..4_usize, any::<prop::sample::Index>(), 0..ITEMS.len());
    let edits = prop::collection::vec(edit, 0..4);
    (prop::collection::vec(0..ITEMS.len(), 1..6), edits).prop_map(|(items, edits)| {
        let mut later = items.clone();
        for (edit, at, item) in edits {
            let place = at.index(later.len().max(1));
            match edit {
                0 => later.insert(place, item),
                1 if !later.is_empty() => drop(later.remove(place)),
                2 if !later.is_empty() => later[place] = item,
                _ => later.reverse(),
            }
        }
        (items, later)
    })
}

/// An element of any tree: its type, its name, what holds it, its runtime id and its own, and
/// what can be done with it.
type Any = (usize, usize, Option<u32>, i32, usize, usize);

fn any_tree() -> impl Strategy<Value = Vec<Any>> {
    let held = (prop::option::of(0..14_u32), 0..9_i32);
    let node = (0..8_usize, 0..6_usize, held, 0..3_usize, 0..3_usize);
    let node =
        node.prop_map(|(kind, name, (held, handle), id, can)| (kind, name, held, handle, id, can));
    prop::collection::vec(node, 0..14)
}

fn build(nodes: &[Any]) -> ElementTree {
    let mut tree = tree("1 Window Files");
    let one = tree.nodes.remove(0);
    let kinds = ["Window", "ListItem", "TreeItem", "DataItem", "Group", "Text", "Button", "Edit"];
    for (kind, name, parent, handle, id, can) in nodes {
        let mut node = one.clone();
        node.parent = *parent;
        node.handle.runtime_id = if *handle == 0 { Vec::new() } else { vec![42, *handle] };
        kinds[*kind].clone_into(&mut node.info.control_type);
        let name = ["", "A 1", "B 2", "43%", "0:41", "Delete"][*name];
        node.info.name = Untrusted::new(name.to_owned());
        let can = [None, Some("Invoke"), Some("SelectionItem")][*can];
        node.info.patterns = can.into_iter().map(str::to_owned).collect();
        let id = [None, Some("x"), Some("row-1")][*id];
        node.info.automation_id = id.map(|id| Untrusted::new(id.to_owned()));
        tree.nodes.push(node);
    }
    tree
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1_000))]

    /// Whatever happens to a list, a button is only ever taken for that of an item with the same
    /// name under the same heading, and it is found again when nothing happened.
    ///
    /// Two names tell nothing. One had not been read yet. And where a list has one row, and that
    /// is no item, nothing says that it is a row. So a name that is not near counts there only as
    /// what heads the list, unless the button deletes, for which a clock beside it counts too. A
    /// third tells less: numbers that the caller has seen change.
    #[test]
    fn a_button_never_acts_on_another_item(
        (items, later) in lists(),
        app in apps(),
        row in any::<prop::sample::Index>(),
        has_seen_all_change in any::<bool>(),
        heading in prop::sample::select(vec!["Work", "Work", "Work", "Home"]),
        clock in 0..2_usize,
        done in prop::sample::select(vec![0_u8, 0, 1, 2, 5]),
    ) {
        let (then, buttons) = app.show(&items, ("Work", 0, 0));
        let (now, now_buttons) = app.show(&later, (heading, clock, done));
        let row = row.index(items.len());
        let (index, _) = buttons[row];
        let mut then = Read::new(Arc::new(then), ObservedSource::Tree, MonoTime(0));
        if has_seen_all_change {
            then.moving.changed = then.tree.nodes.iter().map(|node| node.handle.clone()).collect();
        }
        // The caller that has seen the numbers change knows no more than the rest.
        let told = |item: usize| {
            let name = ITEMS[item];
            if has_seen_all_change && (app.leads || name.contains(':')) {
                name.trim_end_matches(char::is_numeric)
            } else {
                name
            }
        };
        let chosen = chosen(&then, index);
        let found = chosen.find(&now).map_err(|refused| refused.why);
        if let Ok(found) = found {
            let (_, place) = *now_buttons.iter().find(|(button, _)| *button == found).unwrap();
            prop_assert_eq!(heading, "Work");
            let is_row = app.shape == Shape::Items || items.len() > 1 || app.button == "Delete";
            let heads_all = !app.leads && done == 0;
            let is_known = is_row || app.lines < NAMES || heads_all;
            // A name that was not there yet tells nothing.
            if is_known && !ITEMS[items[row]].is_empty() {
                prop_assert_eq!(told(later[place]), told(items[row]));
            }
        }
        // Where a row shows no text, the clock is what stands beside its button.
        let is_beside = ITEMS[items[row]].is_empty() && !app.leads && app.lines == 0;
        let is_alone = app.shape != Shape::Items && items.len() == 1;
        let counts =
            app.button == "Delete" && (is_beside || is_alone) && !has_seen_all_change;
        let is_the_same = items == later && heading == "Work" && done == 0;
        if is_the_same && (clock == 0 || (app.ids != Ids::New && !counts)) {
            prop_assert_eq!(found, Ok(index));
        }
        if let Some(few) = chosen.witnesses() && chosen.is_unchanged(&again(&few, &now)) {
            let handle = |tree: &ElementTree, index: u32| {
                tree.nodes[usize::try_from(index).unwrap()].handle.clone()
            };
            let found = found.map(|found| handle(&now, found));
            prop_assert_eq!(found, Ok(handle(&then.tree, index)));
        }
    }

    /// Any two reads can be compared, circles and several roots in them included. When each
    /// element has a handle of its own, one is found in the same read, and wherever nothing that
    /// counts has changed.
    #[test]
    fn any_two_reads_can_be_compared(
        nodes in any_tree(),
        later in any_tree(),
        index in 0..15_u32,
        change in any::<prop::sample::Index>(),
        has_handles in any::<bool>(),
    ) {
        let (mut nodes, mut later) = (nodes, later);
        for nodes in [&mut nodes, &mut later] {
            let handles = nodes.iter_mut().zip(1..).filter(|_| has_handles);
            handles.for_each(|(node, handle)| node.3 = handle);
        }
        let mut then = Read::new(Arc::new(build(&nodes)), ObservedSource::Tree, MonoTime(0));
        let first = then.tree.nodes.iter().take(3).map(|node| node.handle.clone());
        then.moving.changed = first.collect();
        let Ok(chosen) = Chosen::new(&then, index, &WORDS, WAITED) else {
            prop_assert!(usize::try_from(index).unwrap() >= nodes.len());
            return Ok(());
        };
        if has_handles {
            prop_assert_eq!(chosen.find(&then.tree), Ok(index));
        }
        // One element says something else, and then all of them.
        let mut nearly = nodes.clone();
        if let Some(node) = nearly.get_mut(change.index(nodes.len())) {
            node.1 = (node.1 + 1) % 6;
        }
        for now in [build(&nearly), build(&later)] {
            let found = chosen.find(&now);
            if let Some(few) = chosen.witnesses()
                && chosen.is_unchanged(&again(&few, &now))
                && has_handles
            {
                prop_assert_eq!(found.clone(), Ok(index));
            }
            match found {
                Ok(found) => prop_assert!(usize::try_from(found).unwrap() < now.nodes.len()),
                Err(Refused { why, around, .. }) => {
                    prop_assert!(look_again(SnapshotId(1), &now, &why, around).is_ok());
                }
            }
        }
    }
}
