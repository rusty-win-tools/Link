use crate::{
    graph::{Collection, Edge, Id, Library, Node},
    opening,
    resource::Kind,
};
use std::collections::{BTreeMap, HashMap};

pub type Health = HashMap<Id, Result<(), String>>;

#[derive(Clone, Default, PartialEq, Eq)]
pub struct Filter {
    pub text: String,
    pub kind: Option<Kind>,
    pub relation: String,
    pub problems: bool,
}

pub struct Snapshot {
    pub library: Library,
    pub order: Vec<Id>,
    pub types: Vec<String>,
    positions: HashMap<Id, usize>,
    incident: HashMap<Id, Vec<usize>>,
    node_text: HashMap<Id, String>,
    edge_text: Vec<String>,
}

fn words(input: &str) -> Vec<String> {
    input.split_whitespace().map(str::to_lowercase).collect()
}

fn matches(text: &str, terms: &[String]) -> bool {
    terms.iter().all(|word| text.contains(word))
}

impl Snapshot {
    pub fn new(library: Library) -> Self {
        let graph = library.current();
        let mut positions = HashMap::new();
        let mut order = Vec::new();
        let mut node_text = HashMap::new();
        let mut incident = HashMap::<Id, Vec<usize>>::new();
        let mut types = BTreeMap::new();
        let mut edge_text = Vec::with_capacity(graph.edges.len());
        for (pos, node) in graph.nodes.iter().enumerate() {
            positions.insert(node.id, pos);
            order.push(node.id);
            let text = format!(
                "#{}\n{}\n{}\n{}\n{}\n{}",
                node.id,
                node.title,
                node.reference.label(),
                node.reference.location(),
                node.notes,
                node.tags.join(" ")
            );
            node_text.insert(node.id, text.to_lowercase());
        }
        order.sort_by_cached_key(|id| graph.nodes[positions[id]].title.to_lowercase());
        for (pos, edge) in graph.edges.iter().enumerate() {
            let kind = edge.relation.to_lowercase();
            types
                .entry(kind.clone())
                .or_insert_with(|| edge.relation.clone());
            for id in [edge.from, edge.to] {
                incident.entry(id).or_default().push(pos);
                let doc = node_text.get_mut(&id).expect("validated endpoint");
                doc.push('\n');
                doc.push_str(&kind);
            }
            let from = &graph.nodes[positions[&edge.from]];
            let to = &graph.nodes[positions[&edge.to]];
            edge_text.push(
                format!(
                    "{} #{} {} {} #{}",
                    from.title, from.id, kind, to.title, to.id
                )
                .to_lowercase(),
            );
        }
        Self {
            library,
            order,
            types: types.into_values().collect(),
            positions,
            incident,
            node_text,
            edge_text,
        }
    }

    pub fn graph(&self) -> &Collection {
        self.library.current()
    }

    pub fn node(&self, id: Id) -> Option<&Node> {
        self.positions.get(&id).map(|i| &self.graph().nodes[*i])
    }

    pub fn endpoint(&self, id: Id) -> &Node {
        self.node(id).expect("validated endpoint")
    }

    pub fn links(&self, id: Id) -> &[usize] {
        self.incident
            .get(&id)
            .map(Vec::as_slice)
            .unwrap_or_default()
    }

    pub fn edge(&self, pos: usize) -> &Edge {
        &self.graph().edges[pos]
    }

    pub fn nodes(&self, filter: &Filter, health: &Health) -> Vec<Id> {
        let terms = words(&filter.text);
        let kind = filter.relation.to_lowercase();
        self.order
            .iter()
            .copied()
            .filter(|id| {
                filter
                    .kind
                    .is_none_or(|k| self.endpoint(*id).reference.kind() == k)
                    && (!filter.problems || health.get(id).is_some_and(Result::is_err))
                    && (kind.is_empty()
                        || self
                            .links(*id)
                            .iter()
                            .any(|i| self.edge(*i).relation.to_lowercase() == kind))
                    && matches(&self.node_text[id], &terms)
            })
            .collect()
    }

    pub fn edges(&self, text: &str, relation: &str, focus: Option<Id>) -> Vec<usize> {
        let terms = words(text);
        let kind = relation.to_lowercase();
        let visible = |i: &usize| {
            (kind.is_empty() || self.edge(*i).relation.to_lowercase() == kind)
                && matches(&self.edge_text[*i], &terms)
        };
        if let Some(id) = focus {
            self.links(id).iter().copied().filter(visible).collect()
        } else {
            (0..self.edge_text.len()).filter(visible).collect()
        }
    }

    pub fn check_files(&self) -> Health {
        let mut cache = HashMap::new();
        self.graph()
            .nodes
            .iter()
            .filter(|n| n.reference.kind().local())
            .map(|n| {
                let key = (n.reference.location(), n.reference.kind() == Kind::Folder);
                let status = cache
                    .entry(key)
                    .or_insert_with(|| opening::check(&n.reference).map_err(|e| format!("{e:#}")));
                (n.id, status.clone())
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{graph::Change, resource::Reference};

    #[test]
    fn searches_both_endpoints_and_supports_incoming_links_and_file_filters() {
        let first = Node::make(
            0,
            "Évidence",
            Reference::Note,
            "Proof section".into(),
            "Reading",
        )
        .unwrap();
        let (lib, a) = Library::default()
            .changed(Change::Node(first, None))
            .unwrap();
        let a = a.unwrap();
        let other = Node::make(
            0,
            "Journal",
            Reference::File(r"C:\Research\Notes.md".into()),
            String::new(),
            "",
        )
        .unwrap();
        let (lib, b) = lib
            .changed(Change::Node(other, Some((a, "Cites".into()))))
            .unwrap();
        let b = b.unwrap();
        let view = Snapshot::new(lib);
        assert_eq!(view.edges("journal ÉVIDENCE", "cites", Some(b)), [0]);
        assert_eq!(view.edge(view.links(b)[0]).from, a);
        let health = Health::from([(b, Err("Missing".into()))]);
        let mut filter = Filter {
            text: "read proof".into(),
            relation: "CITES".into(),
            ..Filter::default()
        };
        assert_eq!(view.nodes(&filter, &health), [a]);
        filter.text = "research notes".into();
        filter.kind = Some(Kind::File);
        filter.problems = true;
        assert_eq!(view.nodes(&filter, &health), [b]);
        let mut updated = view.endpoint(b).clone();
        updated.title = "Archive".into();
        let (lib, _) = view.library.changed(Change::Node(updated, None)).unwrap();
        let refreshed = Snapshot::new(lib);
        assert!(refreshed.edges("journal", "", None).is_empty());
        assert_eq!(refreshed.edges("archive", "Cites", None), [0]);
    }

    #[test]
    fn moving_an_edge_updates_incident_lists_and_drops_the_old_type() {
        let mut lib = Library::default();
        let mut nodes = Vec::new();
        for title in ["Idea", "Report", "Appendix"] {
            let node = Node::make(0, title, Reference::Note, String::new(), "").unwrap();
            let (next, id) = lib.changed(Change::Node(node, None)).unwrap();
            lib = next;
            nodes.push(id.unwrap());
        }
        let (lib, _) = lib
            .changed(Change::Edge(Edge::new(nodes[0], nodes[1], "Cites")))
            .unwrap();
        let id = lib.current().edges[0].id;
        let edited = Edge {
            id,
            ..Edge::new(nodes[1], nodes[2], "Contains")
        };
        let (lib, _) = lib.changed(Change::Edge(edited)).unwrap();
        let view = Snapshot::new(lib);
        assert!(view.links(nodes[0]).is_empty());
        assert!(view.edges("", "Cites", None).is_empty());
        assert_eq!(view.edge(view.links(nodes[2])[0]).from, nodes[1]);
        let (lib, _) = view.library.changed(Change::RemoveEdge(id)).unwrap();
        assert!(Snapshot::new(lib).links(nodes[2]).is_empty());
    }
}
