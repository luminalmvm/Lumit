use std::collections::{BTreeSet, HashMap};
use std::ops::Range;
use std::rc::Rc;

use lumit_ingress::{Budget, IngressError};
use roxmltree::{Document, Node, NodeId};

use super::{last_of_each, used, Ids, LIMITS};

const LINKS: [(&str, &str); 8] = [
    ("clip-path", "clipPath"),
    ("mask", "mask"),
    ("filter", "filter"),
    ("fill", "pattern"),
    ("stroke", "pattern"),
    ("marker-start", "marker"),
    ("marker-mid", "marker"),
    ("marker-end", "marker"),
];

type Targets<'a, 'i> = [Vec<Node<'a, 'i>>; 8];

pub(super) fn refuse_long_chains(doc: &Document<'_>) -> Result<(), IngressError> {
    let mut chains = Chains {
        budget: Budget::new(LIMITS),
        last: last_of_each(doc.descendants()),
        first: last_of_each(doc.descendants().rev()),
        rules: rules(doc),
        given: HashMap::new(),
        templates: HashMap::new(),
        levels: HashMap::new(),
        looped: false,
        using: Vec::new(),
    };
    for node in doc.descendants().filter(|n| is_resource(*n)) {
        chains.looped = false;
        chains.levels(node, 0)?;
    }
    Ok(())
}

struct Chains<'a, 'i> {
    budget: Budget,
    last: Ids<'a, 'i>,
    first: Ids<'a, 'i>,
    rules: HashMap<String, Vec<Rc<Said>>>,
    given: HashMap<NodeId, Rc<Targets<'a, 'i>>>,
    templates: HashMap<NodeId, Node<'a, 'i>>,
    levels: HashMap<NodeId, u32>,
    looped: bool,
    using: Vec<NodeId>,
}

impl<'a, 'i> Chains<'a, 'i> {
    fn levels(&mut self, node: Node<'a, 'i>, above: u32) -> Result<u32, IngressError> {
        let node = self.drawn_from(node);
        if let Some(&levels) = self.levels.get(&node.id()) {
            self.looped |= levels == 0;
            within(above.saturating_add(levels))?;
            return Ok(levels);
        }
        self.levels.insert(node.id(), 0);
        let using = std::mem::take(&mut self.using);
        let given = self.given_to(node)?;
        let (own, inside) = match node.tag_name().name() {
            "clipPath" => (0..1, 0..1),
            "mask" => (1..2, 0..LINKS.len()),
            "pattern" | "marker" => (0..0, 0..LINKS.len()),
            "filter" => (0..0, 0..0),
            _ => (0..LINKS.len(), 0..LINKS.len()),
        };
        let levels = self.content(node, &given, &own, &inside, above)?;
        self.using = using;
        if self.looped {
            self.levels.remove(&node.id());
        } else {
            self.levels.insert(node.id(), levels);
        }
        Ok(levels)
    }

    fn content(
        &mut self,
        node: Node<'a, 'i>,
        given: &Targets<'a, 'i>,
        own: &Range<usize>,
        inside: &Range<usize>,
        above: u32,
    ) -> Result<u32, IngressError> {
        within(above.saturating_add(1))?;
        let given = self.passed_on(node, given)?;
        let tag = node.tag_name().name();
        let picture = used(node, &self.last).filter(|n| tag == "feImage" && !is_resource(*n));
        let followed = given.get(own.clone()).unwrap_or_default().iter().flatten();
        let targets: Vec<Node<'a, 'i>> = followed.copied().chain(picture).collect();
        let mut most = 1;
        for target in targets {
            most = most.max(1 + self.levels(target, above + 1)?);
        }
        if tag == "use" {
            let target = used(node, &self.first).filter(|n| {
                !is_resource(*n) && n.tag_name().name() != "defs" && !self.using.contains(&n.id())
            });
            if let Some(target) = target {
                self.using.push(target.id());
                most = most.max(1 + self.content(target, &given, inside, inside, above + 1)?);
                self.using.pop();
            }
            return Ok(most);
        }
        for child in node.children().filter(|n| n.is_element()) {
            if is_resource(child) || matches!(child.tag_name().name(), "defs" | "symbol") {
                continue;
            }
            most = most.max(1 + self.content(child, &given, inside, inside, above + 1)?);
        }
        Ok(most)
    }

    fn given_to(&mut self, node: Node<'a, 'i>) -> Result<Rc<Targets<'a, 'i>>, IngressError> {
        let Some(parent) = node.parent_element() else {
            return Ok(Rc::default());
        };
        if let Some(given) = self.given.get(&parent.id()) {
            return Ok(Rc::clone(given));
        }
        let outer = self.given_to(parent)?;
        let given = Rc::new(self.passed_on(parent, &outer)?);
        self.given.insert(parent.id(), Rc::clone(&given));
        Ok(given)
    }

    fn passed_on(
        &mut self,
        node: Node<'a, 'i>,
        given: &Targets<'a, 'i>,
    ) -> Result<Targets<'a, 'i>, IngressError> {
        let mut said = Said::new();
        for a in node.attributes() {
            if a.name() == "style" {
                said.extend(declared(a.value()));
            } else if is_link(a.name()) {
                said.push((a.name().to_owned(), a.value().trim().to_owned()));
            }
        }
        for rule in self.rules_for(node) {
            self.budget.take_work(rule.len() as u64)?;
            said.extend(rule.iter().cloned());
        }
        let mut out = Targets::default();
        for ((name, tag), (out, given)) in LINKS.into_iter().zip(out.iter_mut().zip(given)) {
            let values: Vec<&str> = said
                .iter()
                .filter(|(n, _)| n == name || (n == "marker" && tag == "marker"))
                .map(|(_, value)| value.as_str())
                .collect();
            let inherited = values.is_empty() && !matches!(tag, "clipPath" | "mask" | "filter");
            if inherited || values.contains(&"inherit") {
                out.extend_from_slice(given);
            }
            let named = values.iter().flat_map(|value| urls(value));
            out.extend(
                named
                    .filter_map(|id| self.last.get(id).copied())
                    .filter(|n| n.tag_name().name() == tag),
            );
        }
        let count: usize = out.iter().map(Vec::len).sum();
        self.budget.take_work(count as u64 + 1)?;
        Ok(out)
    }

    fn rules_for(&self, node: Node<'a, 'i>) -> Vec<Rc<Said>> {
        if self.rules.is_empty() {
            return Vec::new();
        }
        let classes = node.attribute("class").unwrap_or_default();
        let mut keys: BTreeSet<String> = classes
            .split_whitespace()
            .map(|class| format!(".{class}"))
            .collect();
        keys.extend(node.attribute("id").map(|id| format!("#{id}")));
        keys.extend([String::from("*"), node.tag_name().name().to_owned()]);
        let found = keys.iter().filter_map(|key| self.rules.get(key));
        found.flatten().cloned().collect()
    }

    fn drawn_from(&mut self, node: Node<'a, 'i>) -> Node<'a, 'i> {
        let tag = node.tag_name().name();
        if !matches!(tag, "pattern" | "filter") {
            return node;
        }
        let (mut at, mut passed) = (node, Vec::new());
        let found = loop {
            if let Some(found) = self.templates.get(&at.id()) {
                break *found;
            }
            if has_content(at) {
                break at;
            }
            self.templates.insert(at.id(), node);
            passed.push(at.id());
            match used(at, &self.last).filter(|n| n.tag_name().name() == tag) {
                Some(next) => at = next,
                None => break node,
            }
        };
        for id in passed {
            self.templates.insert(id, found);
        }
        found
    }
}

fn within(levels: u32) -> Result<(), IngressError> {
    let limit = LIMITS.depth;
    if levels > limit {
        return Err(IngressError::Depth { limit });
    }
    Ok(())
}

fn is_resource(node: Node<'_, '_>) -> bool {
    LINKS.iter().any(|(_, tag)| node.tag_name().name() == *tag)
}

fn has_content(node: Node<'_, '_>) -> bool {
    node.children()
        .filter(Node::is_element)
        .any(|n| !matches!(n.tag_name().name(), "title" | "desc" | "metadata"))
}

fn is_link(name: &str) -> bool {
    name == "marker" || LINKS.iter().any(|(link, _)| *link == name)
}

type Said = Vec<(String, String)>;

fn rules(doc: &Document<'_>) -> HashMap<String, Vec<Rc<Said>>> {
    let mut out: HashMap<String, Vec<Rc<Said>>> = HashMap::new();
    for sheet in doc.descendants().filter(|n| n.tag_name().name() == "style") {
        let words = sheet.children().filter(Node::is_text);
        let text: String = words.filter_map(|n| n.text()).collect();
        for rule in without(&text, "/*", "*/").split('}') {
            let Some((selectors, body)) = rule.rsplit_once('{') else {
                continue;
            };
            let said = Rc::new(declared(body));
            if said.is_empty() {
                continue;
            }
            let selectors = selectors.rsplit(['{', ';']).next().unwrap_or_default();
            for selector in without(selectors, "[", "]").split(',') {
                out.entry(key(selector)).or_default().push(Rc::clone(&said));
            }
        }
    }
    out
}

fn key(selector: &str) -> String {
    let last = selector
        .trim()
        .rsplit(|c: char| c.is_whitespace() || matches!(c, '>' | '+' | '~'))
        .next()
        .unwrap_or_default();
    let last = last.split(':').next().unwrap_or_default();
    let named = |mark: char| {
        let (_, after) = last.rsplit_once(mark)?;
        let name = after.split(['.', '#']).next()?;
        Some(format!("{mark}{name}"))
    };
    named('#').or_else(|| named('.')).unwrap_or_else(|| {
        if last.is_empty() {
            String::from("*")
        } else {
            last.to_owned()
        }
    })
}

fn declared(text: &str) -> Said {
    without(text, "/*", "*/")
        .split(';')
        .filter_map(|line| line.split_once(':'))
        .filter(|(name, _)| is_link(name.trim()))
        .map(|(name, value)| {
            let value = value.split('!').next().unwrap_or_default();
            (name.trim().to_owned(), value.trim().to_owned())
        })
        .collect()
}

fn urls(value: &str) -> impl Iterator<Item = &str> {
    value.split("url(").skip(1).filter_map(|rest| {
        let id = rest.split(')').next()?.trim();
        id.trim_matches(['"', '\'']).trim().strip_prefix('#')
    })
}

fn without(text: &str, open: &str, close: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some((kept, after)) = rest.split_once(open) {
        out.push_str(kept);
        rest = after.split_once(close).map_or("", |(_, left)| left);
    }
    out.push_str(rest);
    out
}
