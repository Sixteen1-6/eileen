//! What a model reads when a call came to nothing.

use super::*;
use crate::agents::{NO_AGENT, NO_ROUTE, NOT_OPEN, WAITING};
use crate::node::BUSY;
use crate::tools::fit::room;
use crate::tools::trouble::{Of, Trouble};

fn said(error: MeshError, of: Of) -> String {
    Trouble::Asked { machine: "Desk".to_owned(), of, error }.to_string()
}

#[test]
fn a_model_reads_what_was_done_and_what_to_do_next() {
    let refused = |code: &str| {
        let refusal = Refusal { code: code.to_owned(), text: "so it is".to_owned() };
        said(MeshError::Refused(refusal), Of::Tell)
    };
    let away = said(MeshError::Away("it sleeps".to_owned()), Of::Start);
    assert_eq!(away, "\"Desk\" cannot be reached now (it sleeps). Nothing was asked of it.");
    assert_eq!(refused(BUSY), "\"Desk\" refused: so it is. Try again a little later.");
    for (code, next) in [
        (NO_AGENT, "An agent ends with the Eileen that ran it"),
        (WAITING, "mesh_answer answers it"),
        (NOT_OPEN, "mesh_recap shows what the agent asks now"),
        (NO_ROUTE, "mesh_list shows what it can start"),
    ] {
        let words = refused(code);
        assert!(
            words.starts_with("\"Desk\" refused: so it is. ") && words.contains(next),
            "{words}"
        );
    }
    assert_eq!(refused("of a later release").trim_end(), "\"Desk\" refused: so it is.");
}

#[test]
fn another_computer_cannot_fill_an_error_with_its_words() {
    let words = "x".repeat(9_000);
    let refusal = Refusal { code: BUSY.to_owned(), text: words.clone() };
    for error in [MeshError::Refused(refusal), MeshError::Away(words)] {
        let words = said(error, Of::Order);
        assert!((400..500).contains(&room(&words)), "{words}");
    }
}
