//! What the ids say: the platform's own handle of an element, and the automation id its app gave.

use super::*;

#[test]
fn an_id_that_several_elements_have_names_none_of_them() {
    let twice = "
1 Window Files
 2 Button Open
 2 Button Restore
 3 Text Bin";
    let then = read(twice);
    assert_eq!(chosen(&then, 2).witnesses(), None);
    assert_eq!(chosen(&then, 2).find(&tree(twice)), Ok(2), "by its words");
    let changed = twice.replace("Restore", "Empty");
    assert_eq!(chosen(&then, 2).find(&tree(&changed)).unwrap_err().why, Stale::Gone);
    // The first with it is no more it than the others are.
    let same = twice.replace("Restore", "Open");
    assert_eq!(chosen(&read(&same), 1).find(&tree(&same)).unwrap_err().why, Stale::Alike);
    let mut unnamed = tree(FILES);
    unnamed.nodes.iter_mut().for_each(|node| node.handle.runtime_id.clear());
    let then = Read::new(Arc::new(unnamed.clone()), ObservedSource::Tree, MonoTime(0));
    assert_eq!(chosen(&then, 4).find(&unnamed), Ok(4));
    assert_eq!(chosen(&then, 4).witnesses(), None);
    // The names beside an element need none, not even in a read that was cut short.
    let mut cut = tree("1 Window Chat\n 2 Text Ana\n 3 Edit Message");
    cut.nodes[1].handle.runtime_id.clear();
    cut.truncated = true;
    let then = Read::new(Arc::new(cut.clone()), ObservedSource::Tree, MonoTime(0));
    assert_eq!(chosen(&then, 2).find(&cut), Ok(2));
}

#[test]
fn a_field_that_hides_what_is_typed_or_has_another_id_is_another_one() {
    let form = "\n1 Window Sign in\n 5 Pane\n  2 Edit Code\n  3 Button Next";
    let with = |at: usize, edit: &dyn Fn(&mut ElementInfo)| {
        let mut tree = tree(form);
        edit(&mut tree.nodes[at].info);
        tree
    };
    let is_same = |then: &ElementTree, now: &ElementTree| {
        let then = Read::new(Arc::new(then.clone()), ObservedSource::Tree, MonoTime(0));
        let chosen = chosen(&then, 2);
        let few = chosen.witnesses().unwrap();
        let (few, whole) = (chosen.is_unchanged(&again(&few, now)), chosen.find(now));
        assert_eq!(few, whole.is_ok());
        whole.map_err(|refused| refused.why)
    };
    let id = |id: &str| Some(Untrusted::new(id.to_owned()));
    let hidden = with(2, &|info| info.is_password = true);
    assert_eq!(is_same(&tree(form), &hidden), Err(Stale::Changed));
    // The field's pane has another one, and then the field itself.
    for (at, refused) in [(1, Stale::Changed), (2, Stale::Gone)] {
        // A number at the end of an id can be all that tells the next one.
        for (one, other) in [("a-41", "a-42"), ("70041", "70042")] {
            let one = with(at, &|info| info.automation_id = id(one));
            let other = with(at, &|info| info.automation_id = id(other));
            assert_eq!(is_same(&one, &one), Ok(2));
            assert_eq!(is_same(&one, &other), Err(Stale::Changed));
            assert_eq!(is_same(&one, &tree(form)), Err(Stale::Changed));
        }
        // One that the app makes up does not outlast the element, and an app's own does.
        for (was, now, expected) in
            [("70000", "80000", Ok(2)), ("code", "pin", Err(refused)), ("code", "code", Ok(2))]
        {
            let mut anew = with(at, &|info| info.automation_id = id(now));
            anew.nodes[at].handle.runtime_id = vec![42, 90];
            let then = with(at, &|info| info.automation_id = id(was));
            let then = Read::new(Arc::new(then), ObservedSource::Tree, MonoTime(0));
            let found = chosen(&then, 2).find(&anew).map_err(|refused| refused.why);
            assert_eq!(found, expected, "{was} to {now}");
        }
    }
    let moved = with(2, &|info| info.window.pid = 71);
    assert!(
        !chosen(&read(form), 2)
            .is_unchanged(&again(&chosen(&read(form), 2).witnesses().unwrap(), &moved))
    );
}

#[test]
fn an_id_with_a_number_does_not_outlast_an_element_of_a_page() {
    for holder in ["2 Document Shop", "2 Document Shop\n  5 Pane"] {
        let form = |id: i32, own: &str| {
            let mut tree = tree(&format!("1 Window Shop\n {holder}\n   {id} Button Next"));
            let own = Some(Untrusted::new(own.to_owned()));
            tree.nodes.last_mut().unwrap().info.automation_id = own;
            tree
        };
        let then = Read::new(Arc::new(form(3, "row-41")), ObservedSource::Tree, MonoTime(0));
        let now = form(4, "row-42");
        let index = at(&now, 4);
        assert_eq!(chosen(&then, at(&then.tree, 3)).find(&now), Ok(index), "{holder}");
    }
    let form = |id: i32, own: &str| {
        let mut tree = tree(&format!("1 Window Shop\n {id} Button Next"));
        tree.nodes[1].info.automation_id = Some(Untrusted::new(own.to_owned()));
        tree
    };
    let then = Read::new(Arc::new(form(3, "row-a")), ObservedSource::Tree, MonoTime(0));
    assert_eq!(chosen(&then, 1).find(&form(4, "row-b")).unwrap_err().why, Stale::Gone);
}
