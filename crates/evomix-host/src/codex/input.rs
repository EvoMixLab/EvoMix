use serde::Serialize;

use crate::Part;

/// What Codex takes as the input of a turn.
#[derive(Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Item<'a> {
    LocalImage { path: &'a str },
    Text { text: String },
}

/// The paths of files stand in the text, each on a line of its own.
pub fn items(input: &[Part]) -> Vec<Item<'_>> {
    let mut items: Vec<Item> = Vec::new();
    let mut last = None;
    for part in input {
        let piece = match part {
            Part::Picture(path) => {
                items.push(Item::LocalImage { path });
                last = Some(part);
                continue;
            }
            Part::File(piece) | Part::Text(piece) => piece,
        };
        if let Some(Item::Text { text }) = items.last_mut() {
            // Files behind a text belong to the next message.
            let is_next = matches!((last, part), (Some(Part::Text(_)), Part::File(_)));
            text.push_str(if is_next { "\n\n" } else { "\n" });
            text.push_str(piece);
        } else {
            let text = piece.clone();
            items.push(Item::Text { text });
        }
        last = Some(part);
    }
    items
}
