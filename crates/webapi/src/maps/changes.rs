//! The change list as things a person can review, and back.
//!
//! The worker writes lines for the game; a payload route or an added mesh with
//! materials takes several. An item is what gets ticked on or off, known by its
//! first line, so a choice survives uploading the map again.

use serde::Serialize;

/// The item a payload project can't be built without.
pub const PAYLOAD: &str = "payload";

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct Item {
    pub id: String,
    pub kind: &'static str,
    pub name: String,
    pub detail: String,
    #[serde(skip)]
    lines: usize,
}

fn describe(line: &str) -> Option<Item> {
    let words: Vec<&str> = line.split(' ').collect();
    let whole = |i: usize| {
        words
            .get(i)
            .and_then(|w| w.parse::<f64>().ok())
            .map_or_else(String::new, |v| format!("{v:.0}"))
    };
    let at = |i: usize| format!("{}, {}, {}", whole(i), whole(i + 1), whole(i + 2));
    let subject = (*words.get(1)?).to_string();
    let short = subject.rsplit('.').next().unwrap_or("").to_string();
    let (kind, name, detail) = match words[0] {
        "mesh" => ("added", short, format!("at {}", at(2))),
        "move" => ("moved", subject, format!("to {}", at(2))),
        "scale" => (
            "resized",
            subject,
            format!(
                "to {} x {} x {}",
                words.get(2)?,
                words.get(3)?,
                words.get(4)?
            ),
        ),
        "delete" => ("deleted", subject, String::new()),
        "from" => (
            PAYLOAD,
            "Payload".to_string(),
            "replaces the capture points".to_string(),
        ),
        "route" => (
            "route",
            "Payload route".to_string(),
            "new path or timing".to_string(),
        ),
        _ => return None,
    };
    Some(Item {
        id: line.to_string(),
        kind,
        name,
        detail,
        lines: 1,
    })
}

pub fn items(changes: &str) -> Vec<Item> {
    let mut out: Vec<Item> = Vec::new();
    for line in changes.lines() {
        // A payload taken from another map brings its own route.
        let own_route = line.starts_with("route ") && out.last().is_some_and(|i| i.kind == PAYLOAD);
        if let Some(item) = describe(line).filter(|_| !own_route) {
            out.push(item);
        } else if let Some(last) = out.last_mut() {
            last.lines += 1;
        }
    }
    out
}

/// The lines to build: everything except the excluded items.
pub fn without(changes: &str, excluded: &[String]) -> Vec<String> {
    let mut lines = changes.lines();
    let mut out = Vec::new();
    for item in items(changes) {
        let own: Vec<String> = lines
            .by_ref()
            .take(item.lines)
            .map(str::to_string)
            .collect();
        if !excluded.contains(&item.id) {
            out.extend(own);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIST: &str = "delete Rock_1\nmove Start_2 1.0000 -2.6000 3.0000 0 8 0\nroute A.B\nframe world\nkey 0 1\nkey 1 2\n\
                        mesh Pack.Geo.Crate 1.0000 2.0000 3.0000 0 0 0 1.0000 1.0000 1.0000\nmat 0 Pack.Mat\n";

    #[test]
    fn items_group_the_lines_that_belong_together() {
        let all = items(LIST);
        let seen: Vec<_> = all
            .iter()
            .map(|i| (i.kind, i.name.as_str(), i.lines))
            .collect();
        assert_eq!(
            seen,
            [
                ("deleted", "Rock_1", 1),
                ("moved", "Start_2", 1),
                ("route", "Payload route", 4),
                ("added", "Crate", 2)
            ]
        );
        assert_eq!(all[1].detail, "to 1, -3, 3");
    }

    #[test]
    fn a_payload_is_one_item() {
        let list = "delete Rock_1\nfrom Ravine\ntake A B 1.0000\nscript C D\nreplace E F\nroute A.B\nframe world\nkey 0 1\n";
        let seen: Vec<_> = items(list).iter().map(|i| (i.kind, i.lines)).collect();
        assert_eq!(seen, [("deleted", 1), (PAYLOAD, 7)]);
        assert_eq!(without(list, &["delete Rock_1".to_string()]).len(), 7);
    }

    #[test]
    fn leaving_out_an_item_leaves_out_all_its_lines() {
        assert_eq!(without(LIST, &[]).join("\n") + "\n", LIST);
        let left = without(
            LIST,
            &["route A.B".to_string(), "delete Rock_1".to_string()],
        );
        assert_eq!(left.len(), 3);
        assert!(
            left[0].starts_with("move ")
                && left[1].starts_with("mesh ")
                && left[2].starts_with("mat ")
        );
    }
}
