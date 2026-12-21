use std::collections::HashSet;
use std::ops::Range;

use markdown::mdast::Node;

use crate::links::is_special_link;

pub fn expand_link_shorthands(text: &str, tree: &Node) -> Option<String> {
    let mut defined = HashSet::new();
    collect_definitions(tree, &mut defined);

    let mut opaque = Vec::new();
    collect_opaque_ranges(text, tree, &defined, &mut opaque);
    opaque.sort_by_key(|r| r.start);

    let bytes = text.as_bytes();
    let mut opaque = opaque.into_iter().peekable();
    let mut out = String::new();
    let mut copied = 0;
    let mut pos = 0;

    while pos < bytes.len() {
        while opaque.next_if(|r| r.end <= pos).is_some() {}
        if let Some(range) = opaque.peek()
            && range.start <= pos
        {
            pos = range.end;
            continue;
        }

        match bytes[pos] {
            b'\\' => pos += 2,
            b'!' if bytes.get(pos + 1) == Some(&b'[') => pos += 2,
            b'[' => match shorthand_target(&text[pos + 1..], &defined) {
                Some(target) => {
                    out.push_str(&text[copied..pos]);
                    out.push_str("[](<");
                    out.push_str(target);
                    out.push_str(">)");
                    pos += target.len() + 2;
                    copied = pos;
                }
                None => pos += 1,
            },
            _ => pos += 1,
        }
    }

    if copied == 0 {
        return None;
    }
    out.push_str(&text[copied..]);
    Some(out)
}

fn shorthand_target<'a>(text: &'a str, defined: &HashSet<&str>) -> Option<&'a str> {
    let end = text.find([' ', '\t', '\n', '\r', '[', ']', '<', '>', '\\', '`'])?;
    let (target, rest) = text.split_at(end);
    let after = rest.strip_prefix(']')?;
    (is_special_link(target)
        && target.len() > 1
        && !after.starts_with('(')
        && !defined.contains(target.to_lowercase().as_str()))
    .then_some(target)
}

fn collect_definitions<'a>(node: &'a Node, out: &mut HashSet<&'a str>) {
    if let Node::Definition(definition) = node {
        out.insert(&definition.identifier);
    }
    for child in node.children().into_iter().flatten() {
        collect_definitions(child, out);
    }
}

fn collect_opaque_ranges(
    text: &str,
    node: &Node,
    defined: &HashSet<&str>,
    out: &mut Vec<Range<usize>>,
) {
    let range = offsets(node);
    match node {
        Node::Yaml(_)
        | Node::Toml(_)
        | Node::Code(_)
        | Node::InlineCode(_)
        | Node::Html(_)
        | Node::Definition(_)
        | Node::Image(_)
        | Node::ImageReference(_) => {
            out.extend(range);
            return;
        }
        Node::Link(_) | Node::LinkReference(_) => {
            if let Some(range) = range {
                if !text[range.clone()].starts_with('[') {
                    out.push(range);
                    return;
                }
                let label_start = range.start + 1;
                if shorthand_target(&text[label_start..], defined).is_some() {
                    return;
                }
                let label_end = node
                    .children()
                    .and_then(|c| offsets(c.last()?))
                    .map_or(label_start, |r| r.end);
                out.push(range.start..label_start);
                out.push(label_end..range.end);
            }
        }
        _ => {}
    }

    for child in node.children().into_iter().flatten() {
        collect_opaque_ranges(text, child, defined, out);
    }
}

fn offsets(node: &Node) -> Option<Range<usize>> {
    node.position().map(|p| p.start.offset..p.end.offset)
}
