use crate::resource::{Reference, hidden, local_path};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{collections::HashSet, fs, io, path::Path};

pub type Id = u64;
const MAX_BYTES: u64 = 16 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Node {
    pub id: Id,
    pub title: String,
    pub reference: Reference,
    pub notes: String,
    pub tags: Vec<String>,
}

fn label(s: &str, limit: usize, name: &str) -> Result<()> {
    ensure!(
        !s.is_empty() && s.trim() == s && !hidden(s) && s.chars().count() <= limit,
        "{name} must have 1–{limit} visible characters."
    );
    Ok(())
}

impl Node {
    pub fn make(
        id: Id,
        title: &str,
        reference: Reference,
        notes: String,
        tags: &str,
    ) -> Result<Self> {
        let title = if title.trim().is_empty() {
            reference.default_title(&notes)
        } else {
            title.trim().to_owned()
        };
        let mut seen = HashSet::new();
        let tags = tags
            .split(',')
            .map(|tag| tag.trim().trim_start_matches('#').trim())
            .filter(|tag| !tag.is_empty() && seen.insert(tag.to_lowercase()))
            .map(str::to_owned)
            .collect();
        let node = Self {
            id,
            title,
            reference,
            notes,
            tags,
        };
        node.validate()?;
        Ok(node)
    }

    fn validate(&self) -> Result<()> {
        label(&self.title, 160, "Title")?;
        self.reference.validate()?;
        ensure!(
            self.notes.len() <= 65536 && !self.notes.contains('\0'),
            "Keep notes under 64 KiB, without NULs."
        );
        ensure!(self.tags.len() <= 32, "Use up to 32 tags.");
        let mut unique = HashSet::new();
        for tag in &self.tags {
            label(tag, 40, "Tag")?;
            ensure!(
                !tag.contains(',') && unique.insert(tag.to_lowercase()),
                "Use distinct tags separated by commas."
            );
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Edge {
    pub id: Id,
    pub from: Id,
    pub to: Id,
    pub relation: String,
}

impl Edge {
    pub fn new(from: Id, to: Id, relation: &str) -> Self {
        Self {
            id: 0,
            from,
            to,
            relation: relation.trim().to_owned(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Collection {
    pub id: Id,
    pub name: String,
    pub nodes: Vec<Node>,
    pub edges: Vec<Edge>,
}

fn replacement(old: &Reference, new: &str, other: &Reference) -> Option<String> {
    if !other.kind().local() {
        return None;
    }
    let mut parts = other.location().trim_end_matches('\\').split('\\');
    for segment in old.location().trim_end_matches('\\').split('\\') {
        if parts.next()?.to_lowercase() != segment.to_lowercase() {
            return None;
        }
    }
    let tail = parts.collect::<Vec<_>>().join("\\");
    if tail.is_empty() {
        Some(new.to_owned())
    } else if matches!(old, Reference::Folder(_)) {
        Some(format!("{}\\{tail}", new.trim_end_matches('\\')))
    } else {
        None
    }
}

impl Collection {
    fn empty(id: Id, name: &str) -> Self {
        Self {
            id,
            name: name.trim().to_owned(),
            nodes: Vec::new(),
            edges: Vec::new(),
        }
    }

    fn validate(&self, ids: &mut HashSet<Id>) -> Result<()> {
        label(&self.name, 72, "Collection name")?;
        ensure!(
            self.nodes.len() <= 5000,
            "A collection can have up to 5,000 nodes."
        );
        ensure!(
            self.edges.len() <= 20000,
            "A collection can have up to 20,000 links."
        );
        let mut nodes = HashSet::new();
        for node in &self.nodes {
            ensure!(ids.insert(node.id), "Duplicate node ID.");
            node.validate()
                .with_context(|| format!("Node {}", node.id))?;
            nodes.insert(node.id);
        }
        let mut links = HashSet::new();
        for edge in &self.edges {
            ensure!(ids.insert(edge.id), "Duplicate link ID.");
            label(&edge.relation, 48, "Link type")?;
            ensure!(edge.from != edge.to, "Choose two different nodes.");
            ensure!(
                nodes.contains(&edge.from) && nodes.contains(&edge.to),
                "Both ends of a link must exist in this collection."
            );
            ensure!(
                links.insert((edge.from, edge.to, edge.relation.to_lowercase())),
                "That directed link already exists."
            );
        }
        Ok(())
    }

    pub fn related_paths(&self, node: &Node) -> usize {
        self.nodes
            .iter()
            .filter(|other| {
                other.id != node.id && replacement(&node.reference, "", &other.reference).is_some()
            })
            .count()
    }

    fn relink(&mut self, id: Id, path: &str, group: bool) -> Result<()> {
        let old = self
            .nodes
            .iter()
            .find(|n| n.id == id)
            .context("Node not found.")?
            .reference
            .clone();
        ensure!(old.kind().local(), "Only local references can be relinked.");
        let new = local_path(path)?;
        for node in self.nodes.iter_mut().filter(|n| group || n.id == id) {
            if let Some(updated) = replacement(&old, &new, &node.reference) {
                node.reference =
                    Reference::parse(node.reference.kind(), &updated, node.reference.page())?;
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Library {
    version: u8,
    active: Id,
    next_id: Id,
    pub collections: Vec<Collection>,
}

pub enum Change {
    Node(Node, Option<(Id, String)>),
    Edge(Edge),
    RemoveNode(Id),
    RemoveEdge(Id),
    Relink { id: Id, path: String, group: bool },
    Create(String),
    Rename(String),
    Activate(Id),
    RemoveCollection,
}

impl Default for Library {
    fn default() -> Self {
        Self {
            version: 1,
            active: 1,
            next_id: 2,
            collections: vec![Collection::empty(1, "Personal")],
        }
    }
}

impl Library {
    pub fn current(&self) -> &Collection {
        self.collections
            .iter()
            .find(|c| c.id == self.active)
            .expect("validated active collection")
    }

    fn validate(&self) -> Result<()> {
        ensure!(
            self.version == 1,
            "Unsupported library version {}.",
            self.version
        );
        ensure!(
            (1..=100).contains(&self.collections.len()),
            "Keep 1–100 collections."
        );
        ensure!(
            self.collections.iter().any(|c| c.id == self.active),
            "Active collection not found."
        );
        let mut ids = HashSet::new();
        let mut names = HashSet::new();
        for collection in &self.collections {
            ensure!(ids.insert(collection.id), "Duplicate collection ID.");
            ensure!(
                names.insert(collection.name.to_lowercase()),
                "Choose a unique collection name."
            );
            collection.validate(&mut ids)?;
        }
        ensure!(
            ids.iter().all(|id| *id > 0 && *id < self.next_id),
            "Invalid library ID sequence."
        );
        Ok(())
    }

    fn reserve(&mut self) -> Result<Id> {
        let id = self.next_id;
        self.next_id = id.checked_add(1).context("No IDs left.")?;
        Ok(id)
    }

    // Validate a private copy before committing either half of a compound edit.
    pub fn changed(&self, change: Change) -> Result<(Self, Option<Id>)> {
        let mut next = self.clone();
        let pos = next
            .collections
            .iter()
            .position(|c| c.id == next.active)
            .context("Invalid collection.")?;
        let mut focus = None;
        match change {
            Change::Node(mut node, link) => {
                if node.id == 0 {
                    node.id = next.reserve()?;
                    if let Some((source, relation)) = link {
                        let mut edge = Edge::new(source, node.id, &relation);
                        edge.id = next.reserve()?;
                        next.collections[pos].edges.push(edge);
                    }
                    focus = Some(node.id);
                    next.collections[pos].nodes.push(node);
                } else {
                    ensure!(
                        link.is_none(),
                        "Create new links separately for existing nodes."
                    );
                    let existing = next.collections[pos]
                        .nodes
                        .iter_mut()
                        .find(|n| n.id == node.id)
                        .context("Missing node.")?;
                    focus = Some(node.id);
                    *existing = node;
                }
            }
            Change::Edge(mut edge) => {
                edge.relation = edge.relation.trim().to_owned();
                if edge.id == 0 {
                    edge.id = next.reserve()?;
                    next.collections[pos].edges.push(edge);
                } else {
                    let existing = next.collections[pos]
                        .edges
                        .iter_mut()
                        .find(|e| e.id == edge.id)
                        .context("Missing link.")?;
                    *existing = edge;
                }
            }
            Change::RemoveNode(id) => {
                let graph = &mut next.collections[pos];
                graph.nodes.retain(|n| n.id != id);
                graph.edges.retain(|e| e.from != id && e.to != id);
            }
            Change::RemoveEdge(id) => next.collections[pos].edges.retain(|e| e.id != id),
            Change::Relink { id, path, group } => {
                next.collections[pos].relink(id, &path, group)?;
                focus = Some(id);
            }
            Change::Create(name) => {
                next.active = next.reserve()?;
                next.collections.push(Collection::empty(next.active, &name));
            }
            Change::Rename(name) => next.collections[pos].name = name.trim().to_owned(),
            Change::Activate(id) => next.active = id,
            Change::RemoveCollection => {
                ensure!(next.collections.len() > 1, "Keep at least one collection.");
                next.collections.remove(pos);
                next.active = next.collections[0].id;
            }
        }
        next.validate()?;
        Ok((next, focus))
    }

    pub fn load(path: &Path) -> Result<Self> {
        match fs::metadata(path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(e.into()),
            Ok(info) => ensure!(info.len() <= MAX_BYTES, "Library exceeds 16 MiB."),
        }
        let data: Self = serde_json::from_slice(&fs::read(path)?)?;
        data.validate()?;
        Ok(data)
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        let bytes = serde_json::to_vec_pretty(&self)?;
        ensure!(
            bytes.len() as u64 <= MAX_BYTES,
            "Saving this would exceed the 16 MiB library limit."
        );
        pulse_ui::save(path, bytes)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn add(lib: Library, title: &str, reference: Reference) -> (Library, Id) {
        let node = Node::make(0, title, reference, String::new(), "ideas, #Ideas").unwrap();
        let (lib, id) = lib.changed(Change::Node(node, None)).unwrap();
        (lib, id.unwrap())
    }

    #[test]
    fn link_changes_are_atomic_and_node_removal_cleans_all_incident_edges() {
        let (base, a) = add(Library::default(), "First", Reference::Note);
        let second = Node::make(0, "", Reference::Note, "Second\nMemo".into(), "").unwrap();
        assert!(
            base.changed(Change::Node(second.clone(), Some((999, "Bad".into()))))
                .is_err()
        );
        assert_eq!(base.current().nodes.len(), 1);
        let (lib, b) = base
            .changed(Change::Node(second, Some((a, "Cites".into()))))
            .unwrap();
        let b = b.unwrap();
        assert_eq!(lib.current().nodes[0].tags, ["ideas"]);
        assert_eq!(lib.current().nodes[1].title, "Second");
        assert!(lib.changed(Change::Edge(Edge::new(a, b, "CITES"))).is_err());
        assert!(
            lib.changed(Change::Edge(Edge::new(a, a, "Follows")))
                .is_err()
        );
        let (lib, _) = lib.changed(Change::Edge(Edge::new(b, a, "Cites"))).unwrap();
        let (lib, _) = lib.changed(Change::RemoveNode(a)).unwrap();
        assert!(lib.current().edges.is_empty());
        assert_eq!(lib.current().nodes[0].id, b);
    }

    #[test]
    fn moving_a_folder_updates_only_its_tree_and_preserves_pdf_page_and_links() {
        let (lib, root) = add(
            Library::default(),
            "Work",
            Reference::Folder(r"C:\Work".into()),
        );
        let (lib, page) = add(
            lib,
            "Brief",
            Reference::Pdf {
                path: r"C:\work\Docs\brief.pdf".into(),
                page: 23,
            },
        );
        let (lib, _) = add(
            lib,
            "Other",
            Reference::File(r"C:\Workshop\brief.pdf".into()),
        );
        let (lib, _) = lib
            .changed(Change::Edge(Edge::new(root, page, "Contains")))
            .unwrap();
        assert_eq!(lib.current().related_paths(&lib.current().nodes[0]), 1);
        let (single, _) = lib
            .changed(Change::Relink {
                id: root,
                path: r"D:\Now".into(),
                group: false,
            })
            .unwrap();
        assert_eq!(single.current().nodes[1], lib.current().nodes[1]);
        let (group, _) = lib
            .changed(Change::Relink {
                id: root,
                path: r"D:\Now".into(),
                group: true,
            })
            .unwrap();
        let graph = group.current();
        assert_eq!(
            graph.nodes[1].reference,
            Reference::Pdf {
                path: r"D:\Now\Docs\brief.pdf".into(),
                page: 23
            }
        );
        assert_eq!(graph.nodes[2], lib.current().nodes[2]);
        assert_eq!(graph.edges, lib.current().edges);
    }

    #[test]
    fn file_relink_can_update_multiple_page_anchors_or_reject_wrong_type() {
        let (lib, primary) = add(
            Library::default(),
            "Paper",
            Reference::File(r"C:\Paper.pdf".into()),
        );
        let (lib, _) = add(
            lib,
            "Theory",
            Reference::Pdf {
                path: r"C:\paper.pdf".into(),
                page: 4,
            },
        );
        let (lib, _) = add(
            lib,
            "Results",
            Reference::Pdf {
                path: r"C:\Paper.pdf".into(),
                page: 19,
            },
        );
        assert!(
            lib.changed(Change::Relink {
                id: primary,
                path: r"D:\Other.txt".into(),
                group: true
            })
            .is_err()
        );
        let (lib, _) = lib
            .changed(Change::Relink {
                id: primary,
                path: r"D:\Revised.pdf".into(),
                group: true,
            })
            .unwrap();
        assert!(
            lib.current()
                .nodes
                .iter()
                .all(|n| n.reference.location() == r"D:\Revised.pdf")
        );
        assert_eq!(lib.current().nodes[2].reference.page(), 19);
    }

    #[test]
    fn persists_isolated_collections_and_rejects_dangling_links() {
        let (lib, a) = add(Library::default(), "A", Reference::Note);
        let first = lib.current().id;
        let (lib, _) = lib.changed(Change::Create("Second".into())).unwrap();
        let (lib, b) = add(lib, "B", Reference::Note);
        assert!(
            lib.changed(Change::Edge(Edge::new(a, b, "Refers to")))
                .is_err()
        );
        assert!(lib.changed(Change::Create("second".into())).is_err());
        let path =
            std::path::PathBuf::from(format!(".link-library-{}-test.json", std::process::id()));
        assert!(!path.exists());
        lib.save(&path).unwrap();
        let loaded = Library::load(&path).unwrap();
        let mut bad = lib.clone();
        bad.collections[1].edges.push(Edge {
            id: 900,
            from: a,
            to: b,
            relation: "Dangling".into(),
        });
        fs::write(&path, serde_json::to_vec(&bad).unwrap()).unwrap();
        let failed = Library::load(&path);
        fs::remove_file(&path).unwrap();
        assert_eq!(loaded, lib);
        assert!(failed.is_err());
        let (previous, _) = loaded.changed(Change::Activate(first)).unwrap();
        assert_eq!(previous.current().nodes[0].id, a);
        assert!(
            Library::default()
                .changed(Change::RemoveCollection)
                .is_err()
        );
    }
}
