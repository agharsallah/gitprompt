//! Possible leaks in one turn: secrets and personal data in what you sent, in the answer, and in
//! what the tools read and returned, plus the sensitive files the agent read. Pure, and the clear
//! value never leaves this module: a [`Finding`] holds the value masked, and two keys derived
//! from it ([`Finding::id`], [`Finding::value_key`]) so a state set on a finding still applies after
//! a reindex, and a value you dismissed stays dismissed wherever it shows up again.
//!
//! Detection is [`gitprompt_core::secrets::find_leaks`], [`gitprompt_core::personal`] and the words
//! of your own list ([`gitprompt_core::personal::find_terms`], the `private_terms` preference); this
//! module decides where to look and how many to keep.

mod board;
mod key;
mod redact;
mod spot;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use gitprompt_core::Json;
use gitprompt_core::leak::{Found, Mask, Scope, masked};
use gitprompt_core::personal::{find_personal, find_terms, sensitive_file};
use gitprompt_core::secrets::find_leaks;
use gitprompt_store::EventRow;

use crate::derivations::Derived;

pub use board::{Checked, LeakDecision, LeakOut, Leaks, board};
pub use key::{KINDS_CHECKED, allow_keys, value_key};
pub use redact::{Redactor, redactor};
pub use spot::{Spot, spot};

/// Characters of one text scanned at most (a long tool output is read from its start).
pub const SCAN_CHARS: usize = 256 * 1024;
/// Findings kept per turn at most (a dump of addresses is one problem, not a thousand).
pub const PER_TURN: usize = 20;

/// Where in a turn a finding sits.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(rename = "LeakPlace")]
pub enum Place {
    /// What you sent.
    Prompt,
    /// The agent's answer.
    Answer,
    /// What a tool was asked (a command, a file path).
    ToolInput,
    /// What a tool returned (a file's contents, a command's output).
    ToolOutput,
}

impl Place {
    pub const fn as_str(self) -> &'static str {
        match self {
            Place::Prompt => "prompt",
            Place::Answer => "answer",
            Place::ToolInput => "tool_input",
            Place::ToolOutput => "tool_output",
        }
    }

    pub fn parse(name: &str) -> Option<Place> {
        [Place::Prompt, Place::Answer, Place::ToolInput, Place::ToolOutput].into_iter().find(|p| p.as_str() == name)
    }
}

/// One possible leak of one turn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finding {
    /// Stable: the kind, the turn, the place and the value.
    pub id: String,
    /// The kind and the value only: the same value wherever it appears.
    pub value_key: String,
    pub kind: String,
    pub masked: String,
    pub place: Place,
}

/// Your own words as they are looked for: trimmed, lower-cased (matching ignores case), without
/// blanks, sorted and each once, so the same list in another order or case is the same rules.
pub fn private_terms(terms: &[String]) -> Vec<String> {
    let mut out: Vec<String> = terms.iter().map(|t| t.trim().to_lowercase()).filter(|t| !t.is_empty()).collect();
    out.sort_unstable();
    out.dedup();
    out
}

/// The possible leaks of the turn of `derived`, whose events are `events`, with the words of your
/// own list (`terms`); at most [`PER_TURN`], each id once, in the order of the places above.
pub fn findings(derived: &Derived, events: &[EventRow], terms: &[String]) -> Vec<Finding> {
    let turn = derived.prompt.row.id;
    let mut out: Vec<Finding> = Vec::new();
    for (place, found) in found(derived, events, terms) {
        let finding = finding(turn, place, found);
        if out.len() >= PER_TURN {
            break;
        }
        if !out.iter().any(|f| f.id == finding.id) {
            out.push(finding);
        }
    }
    out
}

/// Every look-alike of the turn with where it sits, in the order of [`Place`].
pub(crate) fn found<'a>(derived: &'a Derived, events: &'a [EventRow], terms: &[String]) -> Vec<(Place, Found<'a>)> {
    let scan = |text: &'a str| scan(text, terms);
    let mut out: Vec<(Place, Found<'a>)> = Vec::new();
    let prompt = derived.prompt.row.prompt.as_deref().map(scan).unwrap_or_default();
    out.extend(prompt.into_iter().map(|f| (Place::Prompt, f)));
    let answer = derived.summary.response.iter().flat_map(strings).flat_map(scan);
    out.extend(answer.map(|f| (Place::Answer, f)));
    let files = derived.summary.files_read.iter().filter_map(|path| sensitive(path));
    out.extend(files.map(|f| (Place::ToolInput, f)));
    for (place, key) in TOOL_PLACES {
        let tool = events.iter().filter_map(|e| e.raw.get(key)).flat_map(strings).flat_map(scan);
        out.extend(tool.filter(|f| counts_in(place, f)).map(|f| (place, f)));
    }
    out
}

/// The places of a tool event's payload, by key.
const TOOL_PLACES: [(Place, &str); 2] = [(Place::ToolInput, "tool_input"), (Place::ToolOutput, "tool_response")];

/// Whether a look-alike counts where it was found: what a tool read back counts only for the
/// kinds that are leaks wherever they are ([`Scope::Anywhere`]).
fn counts_in(place: Place, found: &Found<'_>) -> bool {
    place != Place::ToolOutput || found.scope == Scope::Anywhere
}

/// A sensitive file named by `path` (an `.env`, a key file), found by its name.
fn sensitive(path: &str) -> Option<Found<'_>> {
    Some(Found { kind: sensitive_file(path)?, value: file_name(path), mask: Mask::Plain, scope: Scope::Anywhere })
}

/// Secrets, then personal data, then your own words, in the start of `text`.
fn scan<'t>(text: &'t str, terms: &[String]) -> Vec<Found<'t>> {
    let text = match text.char_indices().nth(SCAN_CHARS) {
        Some((end, _)) => text.get(..end).unwrap_or(text),
        None => text,
    };
    let mut found = find_leaks(text);
    found.extend(find_personal(text));
    if !terms.is_empty() {
        found.extend(find_terms(text, terms));
    }
    found
}

/// Every string in a JSON value.
fn strings(value: &Json) -> Vec<&str> {
    match value {
        Json::String(text) => vec![text.as_str()],
        Json::Array(items) => items.iter().flat_map(strings).collect(),
        Json::Object(map) => map.values().flat_map(strings).collect(),
        _ => Vec::new(),
    }
}

/// The last part of a path: where a secret is, without the folders (and the user name) above it.
fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

fn finding(turn: i64, place: Place, found: Found<'_>) -> Finding {
    let value_key = key::value_key(found.kind, found.value);
    let id = key::finding_id(found.kind, turn, place, &value_key);
    Finding { id, value_key, kind: found.kind.to_owned(), masked: masked(found.mask, found.value), place }
}
