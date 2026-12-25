use super::*;

/// A file as this build writes it. Never change it once a release wrote such files: what is added
/// gets a sample of its own beside this one.
const FORMAT_1: &str = include_str!("format-1.json");
/// Format 1 before it said who gives orders and where a computer is dialled.
const FORMAT_1_FIRST: &str = include_str!("format-1-first.json");

fn roster() -> Roster {
    Roster::new([1; 16], [1; KEY_BYTES]).unwrap()
}

fn key(seed: u8) -> PublicKey {
    MachineKeys::from_secret([seed; KEY_BYTES]).unwrap().public()
}

fn machine(seed: u8) -> MachineId {
    MachineId::from_random([seed; 16])
}

/// The sample with one change.
fn changed(from: &str, to: &str) -> Result<Roster, RosterError> {
    assert_eq!(FORMAT_1.matches(from).count(), 1, "{from} is there once");
    Roster::read(FORMAT_1.replace(from, to).as_bytes())
}

#[test]
fn format_1_reads_and_is_written_as_it_always_was() {
    let mut written = roster();
    written.pair(key(2), "Desk PC", None).unwrap();
    written.met(key(2), &machine(2)).unwrap();
    written.pair(key(3), "Laptop", Some("laptop.local:4848")).unwrap();
    assert_eq!(String::from_utf8(written.write()).unwrap(), FORMAT_1);

    let read = Roster::read(FORMAT_1.as_bytes()).unwrap();
    assert_eq!((read.machine(), read.keys().public()), (&machine(1), key(1)));
    assert_eq!(read.paired(), written.paired());
    assert_eq!(read.pinned(), [key(2), key(3)]);
    let desk = read.find(key(2)).unwrap();
    assert_eq!(
        (desk.label(), desk.machine(), desk.key()),
        ("Desk PC", Some(&machine(2)), Some(key(2)))
    );
    let laptop = read.find(key(3)).unwrap();
    assert_eq!(laptop.machine(), None, "it has not greeted yet");
    assert!(laptop.home() && !desk.home());
    assert_eq!((laptop.reach(), desk.reach()), (&["laptop.local:4848".to_owned()][..], &[][..]));
    assert_eq!(read.find(key(4)), None);
}

#[test]
fn an_older_file_reads_as_one_that_gives_nobody_orders_or_a_place() {
    let (old, new) = [FORMAT_1_FIRST, FORMAT_1].map(|file| Roster::read(file.as_bytes())).into();
    let (old, new) = (old.unwrap(), new.unwrap());
    assert_eq!((old.machine(), old.pinned()), (new.machine(), new.pinned()));
    for (old, new) in old.paired().iter().zip(new.paired()) {
        assert_eq!((old.label(), old.machine()), (new.label(), new.machine()));
        assert!(!old.home() && old.reach().is_empty(), "{}", old.label());
    }
}

#[test]
fn an_id_is_held_to_the_key_that_first_greeted_with_it() {
    let mut roster = roster();
    roster.pair(key(2), "two", None).unwrap();
    roster.pair(key(3), "three", None).unwrap();
    assert_eq!(roster.met(key(2), &machine(1)), Err(RosterError::WrongMachine), "this one's id");
    assert_eq!(roster.met(key(2), &machine(2)), Ok(true), "new, so write it");
    assert_eq!(roster.met(key(2), &machine(2)), Ok(false), "nothing to write");
    assert_eq!(roster.met(key(2), &machine(9)), Err(RosterError::WrongMachine), "it changed");
    assert_eq!(roster.met(key(3), &machine(2)), Err(RosterError::WrongMachine), "another's");
    assert_eq!(roster.met(key(4), &machine(4)), Err(RosterError::Unknown));
    assert_eq!(roster.find(key(3)).unwrap().machine(), None, "a refused id is not kept");
}

#[test]
fn pairing_again_keeps_the_computer_and_forgetting_removes_it() {
    let mut roster = roster();
    assert_eq!(roster.pair(key(1), "me", None), Err(RosterError::Itself));
    roster.pair(key(2), "old name", None).unwrap();
    roster.met(key(2), &machine(2)).unwrap();
    roster.pair(key(2), "new\nname", None).unwrap();
    assert_eq!(roster.paired().len(), 1);
    let peer = roster.find(key(2)).unwrap();
    assert_eq!((peer.label(), peer.machine()), ("newname", Some(&machine(2))));
    assert_eq!(roster.forget(key(2)).unwrap().label(), "newname");
    assert_eq!(roster.forget(key(2)), Err(RosterError::Unknown));
    assert!(roster.pinned().is_empty(), "a listener no longer answers it");
}

#[test]
fn no_more_computers_pair_than_a_listener_tries() {
    let mut roster = roster();
    for seed in (2_u8..).take(MAX_PEERS) {
        assert!(!roster.is_full());
        roster.pair(key(seed), &"é".repeat(MAX_LABEL_BYTES), None).unwrap();
    }
    assert!(roster.is_full());
    assert_eq!(roster.pair(key(99), "one more", None), Err(RosterError::Full));
    assert_eq!(roster.pair(key(2), "there already", None), Ok(()));
    assert_eq!(roster.paired()[1].label().len(), MAX_LABEL_BYTES, "whole characters");
    let bytes = roster.write();
    assert!(bytes.len() < MAX_FILE_BYTES, "a full roster reads back");
    assert_eq!(Roster::read(&bytes).unwrap().paired(), roster.paired());
}

#[test]
fn a_key_type_of_a_later_release_is_kept_and_not_used() {
    let mut file: Value = serde_json::from_str(FORMAT_1).unwrap();
    let own = file["keys"][0].clone();
    file["keys"] = json!([{"type": "ml-kem", "secret": "own later"}, own]);
    file["paired"][1]["colour"] = json!(3);
    file["paired"][1]["keys"][0] = json!({"type": "ml-kem", "public": "their later"});
    let mut roster = Roster::read(file.to_string().as_bytes()).unwrap();
    assert_eq!(roster.keys().public(), key(1), "its own key of a known type is found");
    assert_eq!(roster.paired()[1].key(), None, "nothing to dial with");
    assert_eq!(roster.pinned(), [key(2)], "nor to answer to");
    roster.pair(key(5), "five", None).unwrap();
    let written: Value = serde_json::from_slice(&roster.write()).unwrap();
    assert_eq!(written["keys"][1], json!({"type": "ml-kem", "secret": "own later"}));
    assert_eq!(written["paired"][1]["keys"], json!([{"type": "ml-kem", "public": "their later"}]));
}

#[test]
fn a_file_that_does_not_read_whole_is_refused() {
    let later = changed("\"format\": 1", "\"format\": 2").unwrap_err();
    assert_eq!(later, RosterError::Later(2), "a newer Eileen's");
    let (own, two) = ("01".repeat(16), "02".repeat(16));
    let secret = "01".repeat(KEY_BYTES);
    let three = hex(key(3).as_bytes());
    let mut twice: Value = serde_json::from_str(FORMAT_1).unwrap();
    let own_key = twice["keys"][0].clone();
    twice["keys"] = json!([own_key, own_key]);
    let cases = [
        ("no format", changed("\"format\": 1", "\"form\": 1")),
        ("format 0", changed("\"format\": 1", "\"format\": 0")),
        ("no list", changed("\"paired\"", "\"pared\"")),
        ("no own id", changed(&format!("\"{own}\""), "null")),
        ("an id that is none", changed(&format!("\"{two}\""), "\"../x\"")),
        ("an id twice", changed(&two, &own)),
        ("a secret cut short", changed(&secret, &secret.replacen("01", "", 1))),
        ("a secret with a wrong digit", changed(&secret, &secret.replacen('0', "g", 1))),
        ("a pin cut short", changed(&three, &three.replacen("5d", "", 1))),
        ("a pin twice", changed(&three, &hex(key(2).as_bytes()))),
        ("its own key pinned", changed(&three, &hex(key(1).as_bytes()))),
        ("cut in the middle", Roster::read(&FORMAT_1.as_bytes()[..FORMAT_1.len() / 2])),
        ("empty", Roster::read(b"")),
        ("huge", Roster::read((FORMAT_1.to_owned() + &" ".repeat(MAX_FILE_BYTES)).as_bytes())),
        ("two keys of its own", Roster::read(twice.to_string().as_bytes())),
    ];
    for (name, read) in cases {
        assert!(matches!(read, Err(RosterError::Damaged(_))), "{name}: {read:?}");
    }
}

#[test]
fn printing_a_roster_shows_no_secret() {
    let shown = format!("{:?}", Roster::read(FORMAT_1.as_bytes()).unwrap());
    assert!(!shown.contains(&"01".repeat(KEY_BYTES)), "{shown}");
    assert!(!shown.contains("1, 1, 1"), "{shown}");
}

#[test]
fn orders_are_taken_only_where_the_file_plainly_says_so() {
    let home = |to: &str| changed("\"home\": true", to).unwrap().paired()[1].home();
    assert!(home("\"home\": true"));
    for other in ["\"home\": \"true\"", "\"home\": 1", "\"house\": true"] {
        assert!(!home(other), "{other}");
    }
    // Pairing again the other way round takes the right away.
    let mut roster = Roster::read(FORMAT_1.as_bytes()).unwrap();
    roster.pair(key(3), "Laptop", None).unwrap();
    let laptop = roster.find(key(3)).unwrap();
    assert!(!laptop.home() && laptop.reach().is_empty());
}

#[test]
fn a_place_to_dial_is_a_host_and_a_port() {
    let long = format!("{}:1", "x".repeat(MAX_REACH_BYTES));
    for bad in ["", "mac", "mac:", ":4848", "mac:0", "mac:99999", "a b:1", &long] {
        assert_eq!(roster().pair(key(2), "x", Some(bad)), Err(RosterError::NoPlace), "{bad}");
        let read = changed("laptop.local:4848", bad).unwrap();
        assert!(read.paired()[1].reach().is_empty(), "{bad}");
    }
    for good in ["mac:4848", "10.0.0.2:1", "[fe80::1]:65535"] {
        assert_eq!(roster().pair(key(2), "x", Some(good)), Ok(()), "{good}");
    }
    let many: Vec<_> = (1..=MAX_REACH + 1).map(|port| format!("mac:{port}")).collect();
    let read = changed("\"laptop.local:4848\"", &format!("\"{}\"", many.join("\", \""))).unwrap();
    assert_eq!(read.paired()[1].reach(), &many[..MAX_REACH], "the first few");
}
