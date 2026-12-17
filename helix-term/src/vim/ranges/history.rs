//! Target sets a session was asked to save, to open a session on again.
//! A set is of one version of one document: its offsets are never moved
//! through a change and never applied to other text.
use helix_core::Selection;
use helix_view::{editor::SavedRanges, Editor};

/// How many sets are kept: the oldest goes first.
const CAPACITY: usize = 30;

/// What the Refine prompt is asked that is no refinement of the targets.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Request {
    /// Keep the targets as they are, and save them on Enter.
    Save,
    /// The saved set of that number, the newest being 1.
    Saved(usize),
}

impl Request {
    /// `None` where `input` names a refinement, or nothing known here.
    pub(super) fn parse(input: &str) -> Option<Result<Self, String>> {
        let mut words = input.split_whitespace();
        let name = words.next()?;
        let number = words.next();
        if words.next().is_some() {
            return None;
        }
        match (name, number) {
            ("save", None) => Some(Ok(Self::Save)),
            ("saved", None) => Some(Ok(Self::Saved(1))),
            ("saved", Some(number)) => Some(match number.parse() {
                Ok(number) if number > 0 => Ok(Self::Saved(number)),
                _ => Err("saved takes the number of a saved set: 1 is the newest".into()),
            }),
            _ => None,
        }
    }
}

/// Saves `targets` as the newest set of the current document, and says so.
/// Sets that can never be had again are dropped: those of text their
/// document no longer has, as no version comes back, and those of
/// documents that are closed. The set that is the newest already is not
/// saved twice.
pub(super) fn save(editor: &mut Editor, targets: &Selection) -> String {
    let doc = helix_view::doc!(editor);
    let (document, version) = (doc.id(), doc.version());
    let (history, open) = (&mut editor.range_history, &editor.documents);
    history.retain(|set| {
        open.get(&set.document)
            .is_some_and(|doc| doc.version() == set.version)
    });
    let newest = history.iter().rfind(|set| set.document == document);
    if newest.is_none_or(|set| set.targets != *targets) {
        history.push(SavedRanges {
            document,
            version,
            targets: targets.clone(),
        });
        if history.len() > CAPACITY {
            history.remove(0);
        }
    }
    let count = targets.len();
    format!("Saved {count} target{}", if count == 1 { "" } else { "s" })
}

/// The saved set of the current document that is the `number`-th newest,
/// or why its targets cannot be had: there is none, or the text changed
/// since. A set of another document is never offered here.
pub(super) fn saved(editor: &Editor, number: usize) -> Result<Selection, String> {
    let doc = helix_view::doc!(editor);
    let mut sets = editor
        .range_history
        .iter()
        .rev()
        .filter(|set| set.document == doc.id());
    let Some(set) = sets.nth(number.saturating_sub(1)) else {
        return Err(if editor.range_history.is_empty() {
            "No saved ranges".into()
        } else if number > 1 {
            format!("No saved ranges {number} of this document")
        } else {
            "Saved ranges are of another document".into()
        });
    };
    if set.version != doc.version() {
        return Err("Saved ranges expired: document changed".into());
    }
    Ok(set.targets.clone())
}
