//! Where a finding's value sits in its turn, so the dashboard can show it there: the event, the
//! string of its payload, and the value's range in that string. Like [`super::redactor`], it finds
//! the value again from the turn by the finding's id. Unlike it, it hands out where the value is,
//! never the value: the dashboard reads that from the turn it already shows.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use gitprompt_core::Json;
use gitprompt_core::leak::Found;
use gitprompt_store::EventRow;

use super::{Place, TOOL_PLACES, counts_in, finding, scan, sensitive};
use crate::derivations::Derived;

/// Where a finding's value is: in the prompt you sent (no `event`), or in one event of the turn.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(rename = "LeakSpot")]
pub struct Spot {
    pub place: Place,
    /// The event's id, as the turn's events carry it; none for the prompt's own text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub event: Option<i64>,
    /// The tool the event is about (its `tool_name`), when it names one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub tool: Option<String>,
    /// The string that holds the value, as a JSON Pointer into the event's payload
    /// (`/tool_response/stdout`); empty for the prompt's text.
    pub pointer: String,
    /// Where the value starts and ends in that string, in UTF-16 code units (how JavaScript
    /// indexes a string).
    pub start: usize,
    pub end: usize,
}

/// Where finding `id` of this turn is (`terms`: the words of your own list the turn was indexed
/// with). `None` when the turn no longer holds it, or for a finding in the answer, which is read
/// from the turn's summary rather than one payload.
pub fn spot(derived: &Derived, events: &[EventRow], id: &str, terms: &[String]) -> Option<Spot> {
    let turn = derived.prompt.row.id;
    let is_it = |place: Place, found: &Found<'_>| finding(turn, place, *found).id == id;
    if let Some(text) = derived.prompt.row.prompt.as_deref()
        && let Some(found) = scan(text, terms).iter().find(|f| is_it(Place::Prompt, f))
    {
        let (start, end) = range(text, found.value)?;
        return Some(Spot { place: Place::Prompt, event: None, tool: None, pointer: String::new(), start, end });
    }
    events.iter().find_map(|event| in_event(event, terms, &is_it))
}

/// The finding in a tool event's input or output, if it is there.
fn in_event(event: &EventRow, terms: &[String], is_it: &dyn Fn(Place, &Found<'_>) -> bool) -> Option<Spot> {
    for (place, key) in TOOL_PLACES {
        let Some(value) = event.raw.get(key) else { continue };
        for (pointer, text) in strings_at(value, &format!("/{key}")) {
            if let Some(found) = candidates(place, text, terms).iter().find(|f| is_it(place, f)) {
                let (start, end) = range(text, found.value)?;
                return Some(Spot { place, event: Some(event.id), tool: tool_name(event), pointer, start, end });
            }
        }
    }
    None
}

/// What one of a tool's strings may hold: the look-alikes that count there and, in what the tool
/// was asked, a sensitive file named by its path.
fn candidates<'t>(place: Place, text: &'t str, terms: &[String]) -> Vec<Found<'t>> {
    let mut out: Vec<Found<'t>> = scan(text, terms).into_iter().filter(|f| counts_in(place, f)).collect();
    if place == Place::ToolInput {
        out.extend(sensitive(text));
    }
    out
}

/// Every string in a JSON value, with its JSON Pointer below `at`.
fn strings_at<'a>(value: &'a Json, at: &str) -> Vec<(String, &'a str)> {
    match value {
        Json::String(text) => vec![(at.to_owned(), text.as_str())],
        Json::Array(items) => items.iter().enumerate().flat_map(|(i, v)| strings_at(v, &format!("{at}/{i}"))).collect(),
        Json::Object(map) => map.iter().flat_map(|(k, v)| strings_at(v, &format!("{at}/{}", pointer_key(k)))).collect(),
        _ => Vec::new(),
    }
}

/// A key as a JSON Pointer writes it (RFC 6901): `~` as `~0`, `/` as `~1`.
fn pointer_key(key: &str) -> String {
    key.replace('~', "~0").replace('/', "~1")
}

/// Where `value` first appears in `text`, in UTF-16 code units.
fn range(text: &str, value: &str) -> Option<(usize, usize)> {
    let at = text.find(value)?;
    let start = text.get(..at)?.encode_utf16().count();
    Some((start, start + value.encode_utf16().count()))
}

fn tool_name(event: &EventRow) -> Option<String> {
    let named = |map: Option<&Json>| map.and_then(Json::as_str).map(String::from);
    named(event.raw.get("tool_name")).or_else(|| named(event.fields.get("tool_name")))
}
