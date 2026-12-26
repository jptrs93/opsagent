//! What a primary serves to an agent that holds an agent link: an index,
//! the guides, a Python module, and a page for each operation and type.
//!
//! The pages are information for a reader. No code of the primary reads a
//! description, and the crate depends on no other crate of the workspace.
mod reference;
mod zip;

use reference::{OPERATIONS, TYPES};
use std::{borrow::Cow, sync::OnceLock};

/// The description of one type of the data model.
#[derive(Debug)]
pub(crate) struct Type {
    name: &'static str,
    /// The entity type number, for a type that is an entity.
    entity: Option<u32>,
    /// Whether the page of another names the type and does not describe it.
    linked: bool,
    /// Whether the payload of the entity is two partitions.
    split: bool,
    text: &'static str,
    /// The types its fields name.
    holds: &'static [&'static str],
}

/// The description of one operation of the client protocol.
#[derive(Debug)]
pub(crate) struct Operation {
    name: &'static str,
    number: u32,
    text: &'static str,
    /// The types its messages name.
    holds: &'static [&'static str],
}

#[derive(Debug)]
pub struct Page {
    pub media: &'static str,
    pub body: Cow<'static, [u8]>,
}

const INDEX: &str = "agent-instructions.txt";
const ARCHIVE: &str = "agent/all.zip";

/// The files written by hand, each with the line the index gives it.
const FILES: &[(&str, &str, &str)] = &[
    (
        "agent/opendeploy.py",
        "the Python module",
        include_str!("../pages/opendeploy.py"),
    ),
    (
        "agent/schema.json",
        "every type, operation, path and law name, for a program",
        include_str!("../pages/schema.json"),
    ),
    (
        "agent/guide/session.txt",
        "request, collect and resume a session",
        include_str!("../pages/guide/session.txt"),
    ),
    (
        "agent/guide/state.txt",
        "read the state once or follow it",
        include_str!("../pages/guide/state.txt"),
    ),
    (
        "agent/guide/write.txt",
        "change an entity; refusals and laws",
        include_str!("../pages/guide/write.txt"),
    ),
    (
        "agent/guide/deployments.txt",
        "start, stop, restart, set a version, watch the result",
        include_str!("../pages/guide/deployments.txt"),
    ),
    (
        "agent/guide/nodes.txt",
        "releases and the upgrade of a node",
        include_str!("../pages/guide/nodes.txt"),
    ),
    (
        "agent/guide/transfers.txt",
        "download an asset over /transfer",
        include_str!("../pages/guide/transfers.txt"),
    ),
    (
        "agent/guide/encoding.txt",
        "the bytes, for a client of your own",
        include_str!("../pages/guide/encoding.txt"),
    ),
];

/// The page the primary serves at a path, such as `/agent/type/Deployment.txt`.
pub fn page(path: &str) -> Option<Page> {
    let name = path.strip_prefix('/')?;
    let body = if name == ARCHIVE {
        static HELD: OnceLock<Vec<u8>> = OnceLock::new();
        Cow::Borrowed(HELD.get_or_init(archive).as_slice())
    } else {
        match text(name)? {
            Cow::Borrowed(text) => Cow::Borrowed(text.as_bytes()),
            Cow::Owned(text) => Cow::Owned(text.into_bytes()),
        }
    };
    let media = match name.rsplit_once('.')?.1 {
        "json" => "application/json",
        "zip" => "application/zip",
        _ => "text/plain; charset=utf-8",
    };
    Some(Page { media, body })
}

fn text(name: &str) -> Option<Cow<'static, str>> {
    if name == INDEX {
        return Some(index().into());
    }
    if let Some(file) = FILES.iter().find(|file| file.0 == name) {
        return Some(file.2.into());
    }
    let (kind, name) = name
        .strip_prefix("agent/")?
        .strip_suffix(".txt")?
        .split_once('/')?;
    let number = name.parse().ok();
    match kind {
        "operation" => OPERATIONS
            .iter()
            .find(|op| op.name == name || Some(op.number) == number)
            .map(|op| operation(op).into()),
        "type" => TYPES
            .iter()
            .find(|ty| ty.name == name || (number.is_some() && ty.entity == number))
            .map(|ty| described(ty).into()),
        _ => None,
    }
}

fn archive() -> Vec<u8> {
    let mut names = vec![INDEX.to_owned()];
    names.extend(FILES.iter().map(|file| file.0.to_owned()));
    names.extend(
        OPERATIONS
            .iter()
            .map(|op| format!("agent/operation/{}.txt", op.name)),
    );
    names.extend(TYPES.iter().map(|ty| format!("agent/type/{}.txt", ty.name)));
    let files: Vec<_> = names
        .into_iter()
        .map(|name| {
            let text = text(&name).unwrap().into_owned().into_bytes();
            (name, text)
        })
        .collect();
    zip::archive(&files)
}

fn index() -> String {
    let mut out = include_str!("../pages/index.txt").to_owned();
    out += "\nGuides and files\n\n";
    for (name, line, _) in FILES {
        out += &format!("    /{name:<30} {line}\n");
    }
    out += "\n";
    out += reference::INDEX;
    out += "\nEvery other type has a page too, by the name a page gives it, such as\n";
    out += "/agent/type/Deployment.Scheduling.txt.\n";
    out
}

/// The descriptions of the types named from a page, each once. A linked
/// type is listed and not entered: it has a page of its own.
fn held(names: &[&'static str], seen: &mut Vec<&'static Type>, linked: &mut Vec<&'static str>) {
    for name in names {
        let ty = TYPES.iter().find(|ty| ty.name == *name).unwrap();
        if seen.iter().any(|seen| seen.name == ty.name) {
            continue;
        }
        if ty.linked {
            if !linked.contains(&ty.name) {
                linked.push(ty.name);
            }
            continue;
        }
        seen.push(ty);
        held(ty.holds, seen, linked);
    }
}

fn types(seen: &[&'static Type], linked: &[&'static str]) -> String {
    let mut out = String::new();
    for ty in seen {
        out += "\n";
        out += ty.text;
    }
    if !linked.is_empty() {
        out += "\nNamed above, each with a page of its own\n\n";
        for name in linked {
            out += &format!("    /agent/type/{name}.txt\n");
        }
    }
    out
}

fn described(ty: &'static Type) -> String {
    let (mut seen, mut linked) = (vec![ty], Vec::new());
    held(ty.holds, &mut seen, &mut linked);
    let mut out = match ty.entity {
        Some(number) => format!("{}: entity type {number}\n", ty.name),
        None => format!("{}\n", ty.name),
    };
    if ty.split {
        out += "Its payload is two partitions: B(2, redacted) then B(3, unredacted). See\n";
        out += "/agent/guide/encoding.txt.\n";
    }
    out += "@N is the tag of a field.\n";
    out + &types(&seen, &linked)
}

fn operation(op: &'static Operation) -> String {
    let (mut seen, mut linked) = (Vec::new(), Vec::new());
    held(op.holds, &mut seen, &mut linked);
    format!(
        "{}\nTypes. @N is the tag of a field.\n{}",
        op.text,
        types(&seen, &linked)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_name_of_the_archive_is_a_page() {
        let archive = page("/agent/all.zip").unwrap().body;
        assert!(archive.starts_with(b"PK\x03\x04"));
        for ty in TYPES {
            assert!(page(&format!("/agent/type/{}.txt", ty.name)).is_some());
        }
        for op in OPERATIONS {
            assert!(page(&format!("/agent/operation/{}.txt", op.name)).is_some());
            assert_eq!(
                page(&format!("/agent/operation/{}.txt", op.number))
                    .unwrap()
                    .body,
                page(&format!("/agent/operation/{}.txt", op.name))
                    .unwrap()
                    .body
            );
        }
    }

    #[test]
    fn a_page_names_a_linked_type_and_does_not_describe_it() {
        let page = |path| String::from_utf8(page(path).unwrap().body.into_owned()).unwrap();
        let deployment = page("/agent/type/Deployment.txt");
        assert!(deployment.starts_with("Deployment: entity type "));
        assert!(deployment.contains("\ntype Deployment.Scheduling {"));
        assert_eq!(deployment, page("/agent/type/1.txt"));
        let writes = page("/agent/operation/EntityWrites.txt");
        assert!(writes.contains("\ntype ProposedWrite {"));
        assert!(writes.contains("\ntype ProposalHeader {"));
        assert!(writes.contains("    /agent/type/BlockFrame.txt\n"));
        assert!(!writes.contains("\ntype BlockFrame {"));
        let frame = page("/agent/type/BlockFrame.txt");
        assert!(frame.contains("    /agent/type/Deployment.txt\n"));
        assert!(!frame.contains("\ntype Deployment {"));
    }

    #[test]
    fn the_index_lists_every_page_kind() {
        let index =
            String::from_utf8(page("/agent-instructions.txt").unwrap().body.into_owned()).unwrap();
        for line in [
            "/agent/guide/session.txt",
            " 28  EntityWrites",
            " 1 Deployment  ",
        ] {
            assert!(index.contains(line), "{line}");
        }
        assert!(page("/agent/guide/missing.txt").is_none());
        assert!(page("/index.html").is_none());
    }
}
