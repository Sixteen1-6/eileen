//! Which computer a name means.

use super::*;
use crate::tools::find::Machines;

fn machine(id: Option<&str>, label: &str) -> Machine {
    let id = id.map(|id| MachineId::parse(id).unwrap());
    let reach = Reach::Up { since: WallTime(0), release: Untrusted::new("0.1.0".to_owned()) };
    Machine { id, label: label.to_owned(), reach }
}

#[test]
fn no_computer_goes_by_the_name_of_another_because_it_drew_that_as_its_id() {
    let machines = Machines(vec![machine(Some("desk"), "Laptop"), machine(Some("a-1"), "Desk")]);
    let called = |asked: &str| machines.called(asked).unwrap().label.clone();
    assert_eq!(["Desk", "desk", " DESK"].map(called), ["Desk"; 3]);
    assert_eq!((called("a-1"), called("laptop")), ("Desk".to_owned(), "Laptop".to_owned()));
}

#[test]
fn of_several_with_one_name_the_ids_are_given_as_far_as_there_are_any() {
    let one = machine(Some("a-1"), "Desk");
    let several =
        |machines: Vec<Machine>| Machines(machines).called("desk").unwrap_err().to_string();
    assert_eq!(
        several(vec![one, machine(Some("b-2"), "DESK"), machine(None, "desk ")]),
        "Several computers are called \"desk\". Give the id of one: \"a-1\", \"b-2\"."
    );
    assert_eq!(
        several(vec![machine(None, "Desk"), machine(None, "DESK")]),
        "Several computers are called \"desk\". None of them was reached since it was paired, so \
         nothing can be asked of them yet."
    );
}
