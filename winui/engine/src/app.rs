use anyhow::{Context, Result, bail, ensure};
use rusty_link_engine::{
    graph::{Change, Edge, Id, Library, Node},
    index::{Filter, Health, Snapshot},
    opening::{self, Intent, Plan},
    resource::{Kind, Reference},
};
use serde_json::{Value, json};
use std::{fs::File, path::PathBuf};

#[derive(Default)]
pub struct Engine {
    state: Option<State>,
}

struct State {
    path: PathBuf,
    _lock: File,
    view: Snapshot,
    health: Health,
    revision: u64,
    ticket: u64,
    pending: Option<Plan>,
}

const PAGE: usize = 100;

fn text<'a>(request: &'a Value, key: &str) -> &'a str {
    request[key].as_str().unwrap_or_default()
}

fn kind(value: &str) -> Result<Kind> {
    Kind::ALL
        .into_iter()
        .find(|k| k.title() == value)
        .context("Choose a resource type.")
}

fn id(request: &Value, key: &str) -> Result<Id> {
    request[key]
        .as_u64()
        .filter(|n| *n > 0)
        .context("Select an item first.")
}

fn page_start(request: &Value, total: usize, size: usize) -> usize {
    let last = total.saturating_sub(1) / size;
    (request["pageIndex"].as_u64().unwrap_or(0) as usize).min(last) * size
}

fn drafts(request: &Value) -> Result<Value> {
    let paths: Vec<PathBuf> = serde_json::from_value(request["paths"].clone())?;
    ensure!(
        (1..=50).contains(&paths.len()),
        "Choose between 1 and 50 files or folders."
    );
    let items = paths
        .into_iter()
        .enumerate()
        .map(|(i, path)| {
            let resource = opening::dropped(path)
                .with_context(|| format!("Input {} · batch not added", i + 1))?;
            Ok(
                json!({"kind":resource.kind().title(),"location":resource.location(),
            "title":resource.default_title(""),"number":resource.page()}),
            )
        })
        .collect::<Result<Vec<_>>>()?;
    Ok(json!(items))
}

fn change(request: &Value) -> Result<Change> {
    let name = text(request, "name");
    let relation = text(request, "relation");
    Ok(match text(request, "op") {
        "node" => {
            let location = text(request, "location");
            let page = request["number"].as_u64().unwrap_or_default().try_into()?;
            let reference = Reference::parse(kind(text(request, "kind"))?, location, page)?;
            let node = Node::make(
                request["id"].as_u64().unwrap_or_default(),
                text(request, "title"),
                reference,
                text(request, "notes").into(),
                text(request, "tags"),
            )?;
            let source = request["source"]
                .as_u64()
                .map(|source| (source, relation.to_owned()));
            Change::Node(node, source)
        }
        "link" => Change::Edge(Edge {
            id: request["id"].as_u64().unwrap_or_default(),
            ..Edge::new(id(request, "from")?, id(request, "to")?, relation)
        }),
        "removeNode" => Change::RemoveNode(id(request, "id")?),
        "removeLink" => Change::RemoveEdge(id(request, "id")?),
        "relink" => Change::Relink {
            id: id(request, "id")?,
            path: text(request, "location").to_owned(),
            group: request["group"] == true,
        },
        "create" => Change::Create(name.to_owned()),
        "rename" => Change::Rename(name.to_owned()),
        "activate" => Change::Activate(id(request, "id")?),
        "removeCollection" => Change::RemoveCollection,
        _ => bail!("Unknown library action."),
    })
}

impl State {
    fn open(dir: PathBuf) -> Result<Self> {
        let lock = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(dir.join("graph.lock"))?;
        lock.try_lock()
            .context("Close the other Link preview before opening this library.")?;
        let path = dir.join("library.json");
        let library = Library::load(&path)
            .context("Cannot read library.json. Restore a valid backup before editing.")?;
        Ok(Self {
            path,
            _lock: lock,
            view: Snapshot::new(library),
            health: Health::new(),
            revision: 1,
            ticket: 0,
            pending: None,
        })
    }

    fn verify(&self, request: &Value) -> Result<()> {
        ensure!(
            request["revision"] == self.revision && request["collection"] == self.view.graph().id,
            "The collection changed. Review your selection again."
        );
        ensure!(
            Library::load(&self.path)? == self.view.library,
            "The library changed on disk. Reopen Link before continuing."
        );
        Ok(())
    }

    fn save(&mut self, request: &Value) -> Result<Value> {
        self.verify(request)?;
        let (next, focus) = self.view.library.changed(change(request)?)?;
        let view = Snapshot::new(next);
        if text(request, "op") == "relink" || request["fromBatch"] == true {
            let node = view
                .node(focus.context("Missing node.")?)
                .context("Missing node.")?;
            ensure!(
                node.reference.kind().local(),
                "Choose a file, folder or PDF page."
            );
            opening::check(&node.reference).context("Cannot use this replacement.")?;
        }
        view.library.save(&self.path)?;
        self.health.retain(|key, _| {
            view.node(*key)
                .zip(self.view.node(*key))
                .is_some_and(|(a, b)| a.reference == b.reference)
        });
        self.view = view;
        self.revision += 1;
        self.pending = None;
        Ok(json!({"focus":focus, "revision":self.revision, "collection":self.view.graph().id}))
    }

    fn summary(&self, id: Id) -> Value {
        let node = self.view.endpoint(id);
        json!({"id":id, "title":node.title, "kind":node.reference.label(), "links":self.view.links(id).len(),
            "problem":self.health.get(&id).is_some_and(Result::is_err)})
    }

    fn nodes(&self, request: &Value) -> Result<Value> {
        let tag = text(request, "kind");
        let filter = Filter {
            text: text(request, "query").into(),
            kind: if tag.is_empty() {
                None
            } else {
                Some(kind(tag)?)
            },
            relation: text(request, "relation").into(),
            problems: request["problems"] == true,
        };
        let ids = self.view.nodes(&filter, &self.health);
        let start = request["focus"]
            .as_u64()
            .and_then(|id| ids.iter().position(|item| *item == id))
            .map(|position| position / PAGE * PAGE)
            .unwrap_or_else(|| page_start(request, ids.len(), PAGE));
        let rows = ids
            .iter()
            .skip(start)
            .take(PAGE)
            .map(|id| self.summary(*id))
            .collect::<Vec<_>>();
        let graph = self.view.graph();
        Ok(
            json!({"items":rows,"start":start,"total":ids.len(),"count":graph.nodes.len(),
            "collection":graph.id,"name":graph.name,"revision":self.revision,
            "relations":self.view.types,"kinds":Kind::ALL.map(Kind::title)}),
        )
    }

    fn link(&self, edge: &Edge) -> Value {
        json!({"id":edge.id,"relation":edge.relation,"from":edge.from,"to":edge.to,
            "source":self.view.endpoint(edge.from).title,"target":self.view.endpoint(edge.to).title})
    }

    fn detail(&self, request: &Value) -> Result<Value> {
        let id = id(request, "id")?;
        let node = self
            .view
            .node(id)
            .context("Select a node in this collection.")?;
        let mut incoming = Vec::new();
        let mut outgoing = Vec::new();
        for pos in self.view.edges("", text(request, "relation"), Some(id)) {
            let edge = self.view.edge(pos);
            if edge.from == id {
                outgoing.push(edge);
            } else {
                incoming.push(edge);
            }
        }
        let count = incoming.len().max(outgoing.len());
        let start = page_start(request, count, 5);
        let batch = |links: &[&Edge]| {
            links
                .iter()
                .skip(start)
                .take(5)
                .map(|e| self.link(e))
                .collect::<Vec<_>>()
        };
        let health = self.health.get(&id).map(|v| match v {
            Ok(()) => "Available at last check".to_owned(),
            Err(message) => message.clone(),
        });
        let reference = &node.reference;
        Ok(
            json!({"id":id,"title":node.title,"kind":reference.kind().title(),"location":reference.location(),
            "number":reference.page(),"label":reference.label(),"notes":node.notes,"tags":node.tags,
            "related":if reference.kind().local() {self.view.graph().related_paths(node)} else {0},
            "health":health, "open":opening::open_label(reference), "incoming":batch(&incoming),"outgoing":batch(&outgoing),
            "incomingCount":incoming.len(),"outgoingCount":outgoing.len(),"start":start,"pages":count.div_ceil(5).max(1)}),
        )
    }

    fn links(&self, request: &Value) -> Value {
        let positions = self.view.edges(
            text(request, "query"),
            text(request, "relation"),
            request["focus"].as_u64(),
        );
        let start = page_start(request, positions.len(), PAGE);
        let items = positions
            .iter()
            .skip(start)
            .take(PAGE)
            .map(|pos| self.link(self.view.edge(*pos)))
            .collect::<Vec<_>>();
        json!({"items":items,"total":positions.len(),"start":start,"relations":self.view.types})
    }

    fn preview(&mut self, request: &Value) -> Result<Value> {
        self.pending = None;
        self.verify(request)?;
        let node = self
            .view
            .node(id(request, "id")?)
            .context("Select a node.")?;
        let intent = match text(request, "intent") {
            "open" => Intent::Open,
            "parent" => Intent::Parent,
            "whole" => Intent::WholePdf,
            _ => bail!("No such open action."),
        };
        let plan = Plan::prepare(node.reference.clone(), intent)?;
        self.ticket += 1;
        let response = json!({"ticket":self.ticket, "address":plan.address, "description":plan.description, "program":plan.program});
        self.pending = Some(plan);
        Ok(response)
    }

    fn handle(&mut self, request: &Value) -> Result<Value> {
        match text(request, "op") {
            "nodes" => self.nodes(request),
            "detail" => self.detail(request),
            "links" => Ok(self.links(request)),
            "collections" => {
                let items = self
                    .view
                    .library
                    .collections
                    .iter()
                    .map(|c| {
                        json!({
                            "id":c.id, "name":c.name, "nodes":c.nodes.len(),"links":c.edges.len()
                        })
                    })
                    .collect::<Vec<_>>();
                Ok(json!({"items":items,"active":self.view.graph().id,"revision":self.revision}))
            }
            "check" => {
                self.verify(request)?;
                self.health = self.view.check_files();
                Ok(
                    json!({"count":self.health.len(),"errors":self.health.values().filter(|status| status.is_err()).count()}),
                )
            }
            "picked" => {
                let resource = opening::dropped(PathBuf::from(text(request, "location")))?;
                Ok(json!({"kind":resource.kind().title(), "location":resource.location()}))
            }
            "drafts" => drafts(request),
            "preview" => self.preview(request),
            "cancel" => {
                self.pending = None;
                Ok(json!(true))
            }
            "open" => {
                let plan = self
                    .pending
                    .take()
                    .context("Preview the open action again.")?;
                self.verify(request)?;
                ensure!(
                    request["confirmed"] == true && request["ticket"] == self.ticket,
                    "Preview the open action again."
                );
                plan.send()?;
                Ok(json!(true))
            }
            _ => self.save(request),
        }
    }
}

impl Engine {
    pub fn handle(&mut self, request: &Value) -> Result<Value> {
        if self.state.is_none() {
            self.state = Some(State::open(crate::data_dir()?)?);
        }
        self.state
            .as_mut()
            .context("Library unavailable.")?
            .handle(request)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(test: impl FnOnce(&mut State) -> Result<()>, name: &str) -> Result<()> {
        let dir =
            std::env::current_dir()?.join(format!(".link-preview-{name}-{}", std::process::id()));
        std::fs::create_dir(&dir)?;
        test(&mut State::open(dir.clone())?)?;
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn batches_prepare_drafts_only_after_the_whole_selection_is_valid() -> Result<()> {
        fixture(
            |state| {
                let dir = state.path.parent().unwrap().to_path_buf();
                let pdf = dir.join("Test.pdf");
                std::fs::write(&pdf, b"fixture")?;
                let result = state.handle(&json!({"op":"drafts","paths":[&dir,&pdf]}))?;
                assert_eq!(result[0]["kind"], "Folder");
                assert_eq!(result[1]["kind"], "PDF page");
                assert_eq!(result[1]["number"], 1);
                assert!(
                    state
                        .handle(&json!({"op":"drafts","paths":[&pdf,r"\\server\bad"]}))
                        .is_err()
                );
                assert!(
                    state
                        .handle(&json!({"op":"drafts","paths":vec![&pdf; 51]}))
                        .is_err()
                );
                std::fs::remove_file(&pdf)?;
                assert!(state.handle(&json!({"op":"node","kind":"File","location":pdf,"collection":1,"revision":1,"fromBatch":true})).is_err());
                assert!(state.view.graph().nodes.is_empty());
                assert!(!state.path.exists());
                Ok(())
            },
            "drafts",
        )
    }

    #[test]
    fn linked_edits_feed_backlinks_and_old_requests_cannot_rewrite_the_graph() -> Result<()> {
        fixture(
            |state| {
                let first =
                    json!({"op":"node","kind":"Note","notes":"First","collection":1,"revision":1});
                let id = state.handle(&first)?["focus"].clone();
                assert!(state.handle(&first).is_err());
                let child = state.handle(
                    &json!({"op":"node","kind":"Note","notes":"Next","source":id,
                "relation":"Cites","tags":"Reading, #reading","collection":1,"revision":2}),
                )?;
                let detail = state.handle(&json!({"op":"detail","id":child["focus"]}))?;
                assert_eq!(detail["tags"], json!(["Reading"]));
                assert_eq!(detail["incoming"][0]["from"], id);
                assert_eq!(
                    state.handle(&json!({"op":"nodes","query":"reading cites"}))?["total"],
                    1
                );
                assert_eq!(Library::load(&state.path)?.current().edges.len(), 1);
                Ok(())
            },
            "links",
        )
    }

    #[test]
    fn preview_rejects_wrong_ticket_and_disallows_replay_without_launching() -> Result<()> {
        fixture(
            |state| {
                state.handle(&json!({"op":"node","kind":"Web link","location":"https://example.invalid","collection":1,"revision":1}))?;
                let info = state.handle(
                    &json!({"op":"preview","id":2,"intent":"open","revision":2,"collection":1}),
                )?;
                assert_eq!(info["address"], "https://example.invalid/");
                let wrong =
                    json!({"op":"open","ticket":0,"confirmed":false,"revision":2,"collection":1});
                assert!(state.handle(&wrong).is_err());
                assert!(state.pending.is_none());
                Ok(())
            },
            "open",
        )
    }
}
