//! Selector identity and evidence-based re-finding (BUILD.md section 2.10, rule 8,
//! "Self-healing selectors").
//!
//! One promise holds this module together: once a recorded element is gone, nothing that stood
//! beside it is taken for it, unless that has come to read just as the element did. A press on
//! the wrong control may not be undone, while a hand-off costs one model turn, so whatever is
//! unsure is handed off.
//!
//! [`selector_for`] records an element by identity: the process, the window class, and the
//! control type, name and automation id of the element and of each ancestor. It refuses an
//! element that this does not single out in its own tree, a look-alike whose label is only
//! written another way included.
//!
//! What an app's next start, document or layout changes by itself is neither recorded nor
//! compared, so one step recorded in two runs gives one selector:
//!
//! - the part of a window class that its toolkit makes up (`lasting_class`), and an automation
//!   id that a script, a list or Windows made up (`lasts`);
//! - the document in the title of a window or page: of `notes.txt - Notepad` only `Notepad` is
//!   kept (`Read::app_part`), without its version. A dialog keeps all of its title but the paths
//!   in it. Which document or page is open is for the step's postcondition and, for a page, its
//!   host;
//! - a pane, a group, a custom container or a cell with neither name nor automation id, which
//!   only lays out what it holds.
//!
//! Where a name would not tell an element from the next one, the text in it does:
//!
//! - a row, a button or a link without a name is known by its text, and so is a row that has
//!   only its type's name (`Studio.Clip`);
//! - a window that only asks something is known by its question as well as its title, because so
//!   many questions are titled with the app's name or `Confirm`.
//!
//! With no text either, or more of it than is kept, only its place is left. That is another's
//! once the list changes or the next question is asked, so it is not recorded.
//!
//! [`resolve`] finds the element again in a fresh tree. The only node whose own fields and
//! ancestors all equal the selector's is the element; a field the selector leaves out matches
//! anything. With no such node, as after an app update, the server picks from evidence gathered
//! before acting, and needs all of it to agree: the control types, each label the same but for
//! how it is written (`written_alike`), every other name equal, and every automation id that was
//! recorded still there. Several nodes, a label with another word, number or sign, a selector
//! without a name and a tree cut short all hand off: `Subscribed` undoes `Subscribe`, and
//! `Track 2` is not `Track 1`. Telling a new label from another control takes judgement, so it is
//! left to the worker the step hands off to. The index a step last saw decides nothing.
//!
//! The caller reads the window whole, past `TreeLimits::default` where it must; acts once on a
//! healed pick, and hands off if the step's postcondition then fails. A healed element is a new
//! target: an approval bound to the recorded one does not cover it, and the tier of the action
//! is decided from the element found ([`crate::tiers`]). The names, texts and automation ids
//! compared are untrusted and never raise or lower a tier here. A selector written by hand
//! leaves out what its writer is not sure of, such as the window's name.
//!
//! The platform's `Automation::find` searches a live window; this module judges the nodes of a
//! tree already read, so the same rules hold in tests and in replays.

use std::iter;

use eileen_contracts::desktop::{ElementInfo, Selector, SelectorStep};
use eileen_contracts::ids::Untrusted;
use eileen_platform::chord::Chord;
use eileen_platform::{ElementNode, ElementTree};

use crate::categories::{drop_decorations, process_key, segments};
use crate::send_like::{is_ignored, tokens};

/// The most ancestors a selector records, nearest first, not counting those that only lay out
/// what they hold.
const MAX_ANCESTORS: usize = 32;

/// The most bytes of the text in an element that are kept as its identity.
const MAX_TEXT: usize = 1_000;

/// The most buttons of a window that only asks something: `Yes`, `Yes to all`, `No`, `No to
/// all`, `Cancel` and `Help`, or three answers beside a title bar the app draws itself.
const MAX_ANSWERS: usize = 6;

/// The control types of the containers that, without a name or an automation id, only lay out
/// what they hold.
const LAYOUT: [&str; 3] = ["Pane", "Group", CUSTOM];

/// The control types of the items a list, a tree, a table, a tab strip or a menu holds.
pub(crate) const ITEMS: [&str; 6] =
    ["ListItem", CELL, "TreeItem", "HeaderItem", "TabItem", "MenuItem"];

/// The control types, items aside, of what is there to be pressed.
pub(crate) const PRESSED: [&str; 6] =
    [BUTTON, "CheckBox", "Hyperlink", "Image", "RadioButton", "SplitButton"];

/// The control types whose names are the text a window shows.
pub(crate) const SHOWN: [&str; 3] = ["Text", "Hyperlink", "Image"];

/// The control types whose names are what a user or a site wrote (`foo_bar.py`), where another
/// spelling is another thing. An app's own labels may be spelled anew by an update.
const WRITTEN: [&str; 7] = ["ListItem", CELL, "TreeItem", "TabItem", "Text", "Hyperlink", "Image"];

/// The control types a window that only asks something does without.
const WORKSPACE: [&str; 6] = ["MenuBar", "Menu", "ToolBar", "StatusBar", "Tab", "Tree"];

/// The control types that make a window more than a question that cannot be read.
const FIELDS: [&str; 6] = ["Edit", "ComboBox", "Slider", "List", "Table", "DataGrid"];

const BUTTON: &str = "Button";

/// The control type of a control its toolkit has no other for, such as a cell in a WPF grid.
const CUSTOM: &str = "Custom";

/// The control type of a table's row and of a cell in it.
pub(crate) const CELL: &str = "DataItem";

/// The control type of a page or a document, whose name is its title.
pub(crate) const DOCUMENT: &str = "Document";

/// The control type of a window, whose name is its title. Chromium calls its own a pane, so the
/// first node of a tree counts as one whatever its type.
pub(crate) const WINDOW: &str = "Window";

/// Win32's window class for dialogs.
const DIALOG: &str = "#32770";

/// What the window classes of Windows Forms start with.
const WINDOWS_FORMS: &str = "WindowsForms";

/// Why an element was not recorded.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Unrecorded {
    /// The index is not in the tree.
    #[error("the tree has no element with this index")]
    NoElement,
    /// The tree was cut short, so an unread element may look the same.
    #[error("the window was not read whole, so an unread element may look the same")]
    Truncated,
    /// Only its place tells the element, or a row or question it is in, from the next one.
    #[error("only its place tells the element from the next one")]
    ByPlace,
    /// These elements look the same, the one asked for among them.
    #[error("several elements look the same: {0:?}")]
    Alike(Vec<u32>),
}

/// How a selector was found again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Resolution {
    /// The only node that has every field of the selector.
    Exact(u32),
    /// No node has every field, and the evidence agrees on this one alone. The caller acts once
    /// and hands off if the step's postcondition fails.
    Healed(u32),
    /// The worker has to decide.
    HandOff(HandOff),
}

/// Why a selector was not found again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HandOff {
    /// The window belongs to another process or class than the selector's.
    OtherWindow,
    /// The tree was cut short, so a node cannot be shown to be the only one.
    Truncated,
    /// No node fits.
    NotFound,
    /// Several nodes fit.
    Several(Vec<u32>),
}

/// The window a tree was read from: its process name and class.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TreeWindow<'a> {
    /// The process name, for example `Resolve.exe`.
    pub process: &'a str,
    /// The window class.
    pub class: &'a str,
}

/// How closely a node must fit a selector.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Fit {
    /// Every name and automation id equal.
    Exact,
    /// Every label the same but for how it is written, and an automation id that the selector
    /// does not have passed over where there is a name.
    Loose,
}

/// The identity of the node at `index` in `tree`, read whole from `window`: what a recorded step
/// stores.
pub fn selector_for(
    tree: &ElementTree,
    index: u32,
    window: TreeWindow<'_>,
) -> Result<Selector, Unrecorded> {
    let read = Read::new(tree, window);
    let own = read.known(index).ok_or(Unrecorded::NoElement)?;
    if tree.truncated {
        return Err(Unrecorded::Truncated);
    }
    let holders: Vec<&Known<'_>> = read.ancestors(index).filter(|above| !above.layout).collect();
    if iter::once(&own).chain(&holders).any(|known| known.by_place) {
        return Err(Unrecorded::ByPlace);
    }
    let SelectorStep { control_type, name, automation_id } = own.step();
    let selector = Selector {
        process: window.process.to_owned(),
        window_class: Some(lasting_class(window.class)),
        automation_id,
        control_type,
        name,
        ancestors: holders.iter().take(MAX_ANCESTORS).map(|above| above.step()).collect(),
    };
    match read.fitting(&selector, Fit::Loose) {
        alike if alike == [index] => Ok(selector),
        alike => Err(Unrecorded::Alike(alike)),
    }
}

/// Finds `selector` again in `tree`, read whole from `window`.
#[must_use]
pub fn resolve(tree: &ElementTree, window: TreeWindow<'_>, selector: &Selector) -> Resolution {
    if !same_window(selector, window) {
        return Resolution::HandOff(HandOff::OtherWindow);
    }
    if tree.truncated {
        return Resolution::HandOff(HandOff::Truncated);
    }
    let read = Read::new(tree, window);
    let mut found = read.fitting(selector, Fit::Exact);
    let heals =
        found.is_empty() && selector.control_type.is_some() && is_named(selector.name.as_ref());
    if heals {
        found = read.fitting(selector, Fit::Loose);
    }
    match found.as_slice() {
        [] => Resolution::HandOff(HandOff::NotFound),
        [only] if heals => Resolution::Healed(*only),
        [only] => Resolution::Exact(*only),
        _ => Resolution::HandOff(HandOff::Several(found)),
    }
}

/// Every node of `tree`, read from `window`, that `selector` fits exactly, in tree order. `None`
/// when the selector names another process or window class. A tree that a limit cut short may
/// hold more of them.
#[must_use]
pub fn exact_matches(
    tree: &ElementTree,
    window: TreeWindow<'_>,
    selector: &Selector,
) -> Option<Vec<u32>> {
    same_window(selector, window).then(|| Read::new(tree, window).fitting(selector, Fit::Exact))
}

/// What one element of a tree is known by.
struct Known<'t> {
    index: u32,
    kind: &'t str,
    name: String,
    /// The whole title, when the name is only a part of it.
    title: Option<&'t str>,
    /// Whether the name is a label of the app's own.
    label: bool,
    /// The automation id, empty when there is none or it does not last.
    id: &'t str,
    /// The automation id as the app gives it.
    own_id: &'t str,
    /// Whether it only lays out what it holds.
    layout: bool,
    /// Whether only its place tells it from the next one of its kind.
    by_place: bool,
}

impl Known<'_> {
    /// What a selector records of the element. A name or an automation id it does not have is
    /// recorded as empty, so it matches only an element that has none either.
    fn step(&self) -> SelectorStep {
        SelectorStep {
            control_type: Some(self.kind.to_owned()),
            name: Some(Untrusted::new(self.name.clone())),
            automation_id: Some(Untrusted::new(self.id.to_owned())),
        }
    }

    /// Whether the element has what a selector records of it. A field left out matches anything.
    fn fits(&self, step: &SelectorStep, fit: Fit) -> bool {
        let loose = fit == Fit::Loose && is_named(step.name.as_ref());
        let same_id = |id: &Untrusted<String>| {
            let id = id.get().as_str();
            id == self.id || id == self.own_id || (loose && id.is_empty())
        };
        step.control_type.as_ref().is_none_or(|kind| kind == self.kind)
            && step.name.as_ref().is_none_or(|name| self.is_called(name.get(), loose))
            && step.automation_id.as_ref().is_none_or(same_id)
    }

    /// Whether the element has the name `wanted`, or the title of the same kind of window or page.
    fn is_called(&self, wanted: &str, loose: bool) -> bool {
        wanted == self.name
            || (loose && self.label && written_alike(wanted, &self.name))
            || self.title.is_some_and(|title| parts(wanted) == parts(title))
    }
}

/// A tree with what its elements are known by in the window it was read from.
struct Read<'t> {
    tree: &'t ElementTree,
    class: &'t str,
    /// The words of the process's name.
    app: Vec<String>,
    known: Vec<Known<'t>>,
}

impl<'t> Read<'t> {
    fn new(tree: &'t ElementTree, window: TreeWindow<'t>) -> Self {
        let mut app = tokens(&process_key(window.process));
        app.retain(|word| word.chars().any(char::is_alphabetic));
        let mut read = Self { tree, class: window.class, app, known: Vec::new() };
        for (index, content) in (0_u32..).zip(contents(tree)) {
            let known = node(tree, index).map(|node| read.know(index, node, &content));
            read.known.extend(known);
        }
        read
    }

    fn known(&self, index: u32) -> Option<&Known<'t>> {
        self.known.get(usize::try_from(index).ok()?)
    }

    /// The ancestors of the node at `index`, nearest first.
    fn ancestors(&self, index: u32) -> impl Iterator<Item = &Known<'t>> {
        ancestors(self.tree, index).filter_map(|above| self.known(above))
    }

    /// What a node is known by, once its ancestors are.
    fn know(&self, index: u32, node: &'t ElementNode, content: &Content) -> Known<'t> {
        let (kind, name) = (node.info.control_type.as_str(), node.info.name.get().trim());
        let own_id = node.info.automation_id.as_ref().map_or("", |id| id.get().as_str());
        let within =
            |kinds: &[&str]| self.ancestors(index).any(|above| kinds.contains(&above.kind));
        let id = if lasts(own_id, kind, within(&[DOCUMENT])) { own_id } else { "" };
        let window = index == 0 || kind == WINDOW;
        let pressed = ITEMS.contains(&kind) || PRESSED.contains(&kind);
        let cell = [CELL, CUSTOM].contains(&kind)
            && self.ancestors(index).next().is_some_and(|above| ITEMS.contains(&above.kind));
        let (name, title) = if window {
            match content.text().filter(|_| content.asks()) {
                Some(question) => {
                    let title = Some(dialog_title(name)).filter(|title| !title.is_empty());
                    let title = title.map(|title| title + ": ").unwrap_or_default();
                    (title + question, None)
                }
                None if index > 0 || self.class == DIALOG => (dialog_title(name), Some(name)),
                None => (self.app_part(name, false), Some(name)),
            }
        } else if kind == DOCUMENT {
            (self.app_part(name, true), Some(name))
        } else if pressed {
            (shown_name(name, content.text().unwrap_or_default()), None)
        } else if cell && !content.text.contains(name) {
            // WPF calls a cell without a text by the number of its column.
            (String::new(), None)
        } else {
            (name.to_owned(), None)
        };
        let unnamed = name.is_empty() && id.is_empty();
        let layout = index > 0 && unnamed && (cell || LAYOUT.contains(&kind));
        // Windows Forms names the rows, cells and row headers of its grid by their numbers.
        let numbered = self.class.starts_with(WINDOWS_FORMS) && within(&["DataGrid", "Table"]);
        Known {
            index,
            kind,
            name,
            title,
            label: !window && kind != DOCUMENT && !WRITTEN.contains(&kind),
            id,
            own_id,
            layout,
            by_place: layout
                || numbered
                || (pressed && unnamed)
                || (window && content.asks_unread()),
        }
    }

    /// The nodes that fit the selector, in tree order.
    fn fitting(&self, selector: &Selector, fit: Fit) -> Vec<u32> {
        let own = SelectorStep {
            control_type: selector.control_type.clone(),
            name: selector.name.clone(),
            automation_id: selector.automation_id.clone(),
        };
        self.known
            .iter()
            .filter(|known| {
                known.fits(&own, fit) && self.same_place(known, &selector.ancestors, fit)
            })
            .map(|known| known.index)
            .collect()
    }

    /// Whether an element's ancestors fit the recorded ones, nearest first, passing over those
    /// that only lay out what they hold. A `Window` that ends the recorded ones is the whole one
    /// the tree was read from, never a dialog in it that has the same title, unless the limit on
    /// ancestors ended them.
    fn same_place(&self, known: &Known<'t>, steps: &[SelectorStep], fit: Fit) -> bool {
        let mut above = self.ancestors(known.index);
        let window = steps.len() < MAX_ANCESTORS
            && steps.last().is_some_and(|step| step.control_type.as_deref() == Some(WINDOW));
        steps.iter().all(|step| {
            above
                .by_ref()
                .find_map(|above| match above.fits(step, fit) {
                    false if above.layout => None,
                    fits => Some(fits),
                })
                .unwrap_or(false)
        }) && !(window && above.next().is_some())
    }

    /// The part of a window's or a page's title that names the app or the site: the last that
    /// shares a word with the process's name (`OBS 31.0 - Profile: Live`), without the version,
    /// and otherwise the last. A file in a window's title comes behind any other part, though not
    /// in a page's, whose `Shop.com` may be the site.
    fn app_part(&self, title: &str, page: bool) -> String {
        let names_app =
            |part: &str| tokens(&part.to_lowercase()).iter().any(|word| self.app.contains(word));
        // The last of those that rank alike.
        let part =
            parts(title).into_iter().max_by_key(|part| (names_app(part), page || !is_file(part)));
        let part = part.unwrap_or_default();
        if names_app(part) { without_version(part) } else { part.to_owned() }
    }
}

/// What stands inside an element, a window's title bar aside.
#[derive(Default)]
struct Content {
    /// What its texts, links and pictures say, in tree order, or a little more than is kept.
    text: String,
    buttons: usize,
    /// Whether it holds a control that a question does without.
    workspace: bool,
    fields: bool,
}

impl Content {
    fn add(&mut self, info: &ElementInfo, with_text: bool) {
        let (kind, name) = (info.control_type.as_str(), info.name.get().trim());
        self.buttons += usize::from(kind == BUTTON);
        self.workspace |= WORKSPACE.contains(&kind);
        self.fields |= FIELDS.contains(&kind);
        if with_text && SHOWN.contains(&kind) && !name.is_empty() && self.text.len() <= MAX_TEXT {
            if !self.text.is_empty() {
                self.text.push(' ');
            }
            self.text.extend(name.chars().take(MAX_TEXT + 1));
        }
    }

    /// The text, unless there is none or more of it than is kept.
    fn text(&self) -> Option<&str> {
        (1..=MAX_TEXT).contains(&self.text.len()).then_some(self.text.as_str())
    }

    /// Whether a window with this in it only asks something: it has a few buttons and nothing to
    /// work in.
    fn asks(&self) -> bool {
        (1..=MAX_ANSWERS).contains(&self.buttons) && !self.workspace
    }

    /// Whether a window with this in it asks something that cannot be told: there is too much of
    /// it, or nothing but the answers.
    fn asks_unread(&self) -> bool {
        self.asks() && self.text().is_none() && !(self.text.is_empty() && self.fields)
    }
}

/// What stands inside each node of a tree. The rows of a list a question shows are not part of
/// the question.
fn contents(tree: &ElementTree) -> Vec<Content> {
    let mut contents: Vec<Content> = tree.nodes.iter().map(|_| Content::default()).collect();
    for (index, inside) in (0_u32..).zip(&tree.nodes) {
        let mut in_item = false;
        for above in ancestors(tree, index) {
            let kind = node(tree, above).map_or("", |above| above.info.control_type.as_str());
            if kind == "TitleBar" {
                break;
            }
            let window = above == 0 || kind == WINDOW;
            let content = usize::try_from(above).ok().and_then(|above| contents.get_mut(above));
            if let Some(content) = content {
                content.add(&inside.info, !(window && in_item));
            }
            in_item |= ITEMS.contains(&kind);
        }
    }
    contents
}

pub(crate) fn node(tree: &ElementTree, index: u32) -> Option<&ElementNode> {
    tree.nodes.get(usize::try_from(index).ok()?)
}

/// The indexes of a node's ancestors, nearest first. A parent comes before its children, so a
/// malformed tree's chain ends too.
pub(crate) fn ancestors(tree: &ElementTree, index: u32) -> impl Iterator<Item = u32> {
    let parent = |index: &u32| node(tree, *index)?.parent.filter(|parent| parent < index);
    iter::successors(parent(&index), parent)
}

/// The name of an item or of something to press, or the text in it when it has none. WPF calls
/// one its app did not name by its type (`Studio.Clip`): one word with a point in it, which the
/// element does not show, so its text is added.
fn shown_name(name: &str, text: &str) -> String {
    if name.is_empty() {
        text.to_owned()
    } else if is_file(name) && !text.is_empty() && !text.contains(name) {
        format!("{name} {text}")
    } else {
        name.to_owned()
    }
}

/// Whether a window is one of the app and kind the selector names.
fn same_window(selector: &Selector, window: TreeWindow<'_>) -> bool {
    process_key(&selector.process) == process_key(window.process)
        && selector
            .window_class
            .as_ref()
            .is_none_or(|class| lasting_class(class) == lasting_class(window.class))
}

/// The part of a window class that the app's next start keeps. What each toolkit makes up:
///
/// - a GUID for each window: WPF (`HwndWrapper[app;thread;guid]`), Avalonia (`Avalonia-guid`);
/// - Windows Forms: `WindowsForms10.Window.8.app.0.141b42a_r3_ad1`, a hash of the app domain;
/// - addresses, handles, times and counts in digits, often hexadecimal: `Afx:` (MFC), `ATL:`
///   (ATL, unless the name of a class it took over follows), `JUCE_` (JUCE) and
///   `GlassWndClass-GlassWindowClass-2` (`JavaFX`);
/// - Qt: its own version (`Qt683QWindowIcon`), with a GUID when two versions share a process.
fn lasting_class(class: &str) -> String {
    let class = guid(class).and_then(|at| class.get(..at)).unwrap_or(class);
    if class.starts_with(WINDOWS_FORMS) {
        return class.split(".app.").next().unwrap_or(class).to_owned();
    }
    for (family, mark) in [("Afx:", ":"), ("ATL:", ":"), ("JUCE_", "_"), ("GlassWndClass-", "-")] {
        if class.starts_with(family) {
            let digits = |part: &&str| part.chars().all(|c| c.is_ascii_hexdigit());
            return class
                .split(mark)
                .take_while(|part| !digits(part))
                .collect::<Vec<_>>()
                .join(mark);
        }
    }
    if let Some(versioned) = class.strip_prefix("Qt")
        && versioned.starts_with(|c: char| c.is_ascii_digit())
    {
        let kind = versioned.trim_start_matches(|c: char| c.is_ascii_digit());
        return format!("Qt{}", kind.trim_end_matches('{'));
    }
    class.to_owned()
}

/// Whether the app's next start, or the page's next load, keeps the automation id of an element
/// of the control type `kind`.
///
/// - A page's scripts count ids up (`:r1a:`, `_r_a_`, `ember123`), while its authors write them
///   in words, so one with a digit, another sign or a single letter in it does not last.
/// - An item's id that ends in a digit is its place in the list (`ListViewItem-3`).
/// - A Win32 control's own id fits 16 bits, since a message carries it in a word; a larger
///   number is a window handle, which Windows Forms gives a control its app did not name.
pub(crate) fn lasts(id: &str, kind: &str, in_page: bool) -> bool {
    if in_page {
        let word = |part: &str| {
            part.is_empty() || (part.len() > 1 && part.chars().all(char::is_alphabetic))
        };
        return id.split(['-', '_', '.']).all(word);
    }
    let place = ITEMS.contains(&kind) && id.ends_with(|c: char| c.is_ascii_digit());
    let handle = id.parse::<u64>().is_ok_and(|number| number > u64::from(u16::MAX));
    !place && !handle && !id.trim().is_empty() && guid(id).is_none()
}

/// Where the first GUID in `text` starts, if there is one.
fn guid(text: &str) -> Option<usize> {
    text.as_bytes().windows(36).position(|run| {
        run.iter().enumerate().all(|(at, byte)| match at {
            8 | 13 | 18 | 23 => *byte == b'-',
            _ => byte.is_ascii_hexdigit(),
        })
    })
}

/// A dialog's title without the paths in it, unless it says nothing else
/// (`C:\code - Commit - TortoiseGit`). A name without its path stays, because an account or a
/// computer (`Shut down - 10.0.0.5`) reads like a file's.
fn dialog_title(title: &str) -> String {
    let mut kept = parts(title);
    if !kept.iter().all(|part| is_path(part)) {
        kept.retain(|part| !is_path(part));
    }
    kept.join(" - ")
}

/// A title's parts, each without an unread count or a mark for unsaved work. A part that is only
/// a count (`Anna - (5)`) is none.
pub(crate) fn parts(title: &str) -> Vec<&str> {
    segments(title).into_iter().map(drop_decorations).filter(|part| !part.is_empty()).collect()
}

fn is_path(part: &str) -> bool {
    part.starts_with(['\\', '/', '~'])
        || part.get(1..3).is_some_and(|drive| drive == ":\\" || drive == ":/")
}

/// Whether a part of a title is a path, or one word with a point inside it like a file's name.
fn is_file(part: &str) -> bool {
    is_path(part) || (part.trim_matches('.').contains('.') && !part.contains(char::is_whitespace))
}

/// An app's name in its title without the words that only say its version (`2026`, `v8.6`).
fn without_version(name: &str) -> String {
    let is_version = |word: &str| {
        let number = word.strip_prefix(['v', 'V']).unwrap_or(word);
        number.starts_with(|c: char| c.is_ascii_digit())
            && number.chars().all(|c| c.is_ascii_digit() || c == '.')
    };
    let words: Vec<&str> = name.split_whitespace().filter(|word| !is_version(word)).collect();
    if words.is_empty() { name.to_owned() } else { words.join(" ") }
}

/// Whether a name says anything once it is folded.
fn is_named(name: Option<&Untrusted<String>>) -> bool {
    name.is_some_and(|name| !fold(shortcut(name.get()).0).is_empty())
}

/// Whether two names are one, written two ways: they fold to the same text, and no more than one
/// of them has a shortcut, or both have the same.
fn written_alike(one: &str, other: &str) -> bool {
    let ((one, keys), (other, others)) = (shortcut(one), shortcut(other));
    fold(one) == fold(other) && (keys == others || keys.is_none() || others.is_none())
}

/// A name, and the shortcut some apps write after it (`Explorer (Ctrl+Shift+E)`). A key alone
/// belongs to the name, since `Sort (Up)` is not `Sort (Down)`.
fn shortcut(name: &str) -> (&str, Option<Chord>) {
    name.strip_suffix(')')
        .and_then(|name| name.rsplit_once('('))
        .and_then(|(label, keys)| Some((label, Chord::parse(keys).ok()?)))
        .filter(|(_, chord)| !chord.modifiers().is_empty())
        .map_or((name, None), |(label, chord)| (label, Some(chord)))
}

/// A name without what two spellings of it differ in: case, spaces, the accelerator `&`, an
/// ellipsis, apostrophes, a hyphen between letters and marks that end words. Every other sign
/// stays (`Volume +`, `C#`, `-3`), because it can be all that tells two names apart, and so does
/// a point, a comma or a colon before a digit (`1.5`, `4:3`). Where something between two digits
/// goes, a space is left, so that `1, 2` is not `12`.
pub(crate) fn fold(name: &str) -> String {
    let chars: Vec<char> = name.chars().collect();
    let mut folded = String::with_capacity(name.len());
    let mut gap = false;
    for (at, c) in chars.iter().copied().enumerate() {
        let before = |kind: fn(char) -> bool| {
            at.checked_sub(1).and_then(|at| chars.get(at)).is_some_and(|c| kind(*c))
        };
        let after = |kind: fn(char) -> bool| chars.get(at + 1).is_some_and(|c| kind(*c));
        let kept = match c {
            '\u{2026}' | '\'' | '\u{2019}' => false,
            '-' | '_' | '\u{2010}' | '\u{2011}' => {
                !(before(char::is_alphabetic) && after(char::is_alphabetic))
            }
            '.' | ',' | ':' => after(char::is_numeric),
            c => !c.is_whitespace() && !is_ignored(c),
        };
        if kept {
            if gap && c.is_numeric() && folded.ends_with(char::is_numeric) {
                folded.push(' ');
            }
            folded.extend(c.to_lowercase());
        }
        gap = !kept;
    }
    folded
}

#[cfg(test)]
mod tests;
