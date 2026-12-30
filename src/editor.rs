use crate::{
    graph::{Change, Edge, Id, Node},
    index::{Filter, Health, Snapshot},
    opening::Plan,
    resource::{Kind, Reference},
};
use anyhow::{Context as _, Result};
use pulse_ui::{
    self as ui, Palette,
    egui::{self, Context, Key, Modifiers, RichText, TextEdit, Ui},
};
use std::collections::BTreeSet;

pub struct NodeEdit {
    id: Id,
    kind: Kind,
    title: String,
    location: String,
    page: u32,
    notes: String,
    tags: String,
    link_from: Option<(Id, String)>,
}

pub enum Editor {
    Node(NodeEdit),
    Link {
        edge: Edge,
        search: [String; 2],
    },
    Collection {
        rename: bool,
        name: String,
    },
    Relink {
        id: Id,
        path: String,
        count: usize,
        group: bool,
    },
    RemoveNode(Id),
    RemoveLink(Edge),
    RemoveCollection,
    Review(Plan),
}

pub enum Reply {
    Stay,
    Cancel,
    Skip,
    Save(Change),
    ConfirmRemove(Edge),
    Open(Plan),
}

pub fn shorten(value: &str, len: usize) -> String {
    let mut chars = value.chars();
    let mut result: String = chars.by_ref().take(len).collect();
    if chars.next().is_some() {
        result.push('…');
    }
    result
}

pub fn pick_path(kind: Kind) -> Result<Option<String>> {
    let dialog = rfd::FileDialog::new();
    let path = match kind {
        Kind::Folder => dialog.pick_folder(),
        Kind::Page => dialog.add_filter("PDF document", &["pdf"]).pick_file(),
        _ => dialog.pick_file(),
    };
    path.map(|p| {
        p.into_os_string()
            .into_string()
            .ok()
            .context("Choose a Unicode path.")
    })
    .transpose()
}

pub fn endpoint(ui: &mut Ui, view: &Snapshot, key: &str, id: &mut Id, search: &mut String) {
    let selected = view
        .node(*id)
        .map(|node| format!("{}  ·  #{}", shorten(&node.title, 40), id))
        .unwrap_or_else(|| "Choose a node…".into());
    let width = ui.available_width().clamp(210., 460.);
    egui::ComboBox::from_id_salt(("endpoint", key))
        .width(width)
        .height(290.)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .selected_text(selected)
        .show_ui(ui, |ui| {
            ui.add(
                TextEdit::singleline(search)
                    .desired_width(width - 50.)
                    .hint_text("Filter by name, tag or #ID"),
            );
            let ids = view.nodes(
                &Filter {
                    text: search.clone(),
                    ..Filter::default()
                },
                &Health::new(),
            );
            if ids.is_empty() {
                ui.label("No matching nodes.");
            }
            for key in ids.iter().take(100) {
                let n = view.endpoint(*key);
                let label = format!(
                    "#{}  ·  {}  ·  {}",
                    n.id,
                    shorten(&n.title, 36),
                    n.reference.label()
                );
                if ui
                    .selectable_label(*id == n.id, label)
                    .on_hover_text(format!("{}\n{}", n.title, n.reference.location()))
                    .clicked()
                {
                    *id = n.id;
                    search.clear();
                    ui.close();
                }
            }
            if ids.len() > 100 {
                ui.label("Showing 100 matches. Type to narrow the list.");
            }
        });
}

fn relation(ui: &mut Ui, view: &Snapshot, value: &mut String) {
    ui.horizontal_wrapped(|ui| {
        ui.label("Link type");
        ui.add(
            TextEdit::singleline(value)
                .desired_width(230.)
                .hint_text("Type a relationship"),
        );
        egui::ComboBox::from_id_salt("type-suggestions")
            .selected_text("Suggestions")
            .width(155.)
            .show_ui(ui, |ui| {
                let types: BTreeSet<&str> = [
                    "Cites",
                    "Contains",
                    "Contradicts",
                    "Depends on",
                    "Follows",
                    "Related to",
                    "Supports",
                ]
                .into_iter()
                .chain(view.types.iter().map(String::as_str))
                .collect();
                for kind in types {
                    ui.selectable_value(value, kind.to_owned(), kind);
                }
            });
    });
}

impl NodeEdit {
    fn from_reference(reference: &Reference, from: Option<Id>) -> Self {
        Self {
            id: 0,
            kind: reference.kind(),
            title: String::new(),
            location: reference.location().to_owned(),
            page: reference.page(),
            notes: String::new(),
            tags: String::new(),
            link_from: from.map(|id| (id, "Related to".into())),
        }
    }

    fn change(&self) -> Result<Change> {
        let reference = Reference::parse(self.kind, &self.location, self.page)?;
        let node = Node::make(
            self.id,
            &self.title,
            reference,
            self.notes.clone(),
            &self.tags,
        )?;
        Ok(Change::Node(node, self.link_from.clone()))
    }

    fn fields(&mut self, ui: &mut Ui, t: Palette, view: &Snapshot, problem: &mut String) {
        if let Some((from, kind)) = self.link_from.as_mut() {
            ui.label(format!("{}  →  new node", view.endpoint(*from).title));
            relation(ui, view, kind);
            ui.separator();
        }
        ui.horizontal_wrapped(|ui| {
            for kind in Kind::ALL {
                ui.selectable_value(&mut self.kind, kind, kind.title());
            }
        });
        ui.label("Title");
        ui.add(
            TextEdit::singleline(&mut self.title)
                .desired_width(f32::INFINITY)
                .hint_text("Optional · uses the reference or first line by default"),
        );
        if self.kind.local() {
            ui.horizontal_wrapped(|ui| {
                ui.add(
                    TextEdit::singleline(&mut self.location)
                        .desired_width(410.)
                        .hint_text(r"Full path · C:\Projects\…"),
                );
                if ui.button("Browse…").clicked() {
                    match pick_path(self.kind) {
                        Ok(Some(path)) => self.location = path,
                        Ok(None) => {}
                        Err(e) => *problem = e.to_string(),
                    }
                }
                if self.kind == Kind::Page {
                    ui.label("Page");
                    ui.add(egui::DragValue::new(&mut self.page).range(1..=999_999));
                }
            });
            ui.label(ui::small(
                t,
                "Paths can be saved before files exist. Use Check files to test them later.",
            ));
        } else if self.kind != Kind::Note {
            let hint = if self.kind == Kind::Email {
                "HTTPS message link or one email address"
            } else {
                "https://example.org/…"
            };
            ui.add(
                TextEdit::singleline(&mut self.location)
                    .desired_width(f32::INFINITY)
                    .hint_text(hint),
            );
            if self.kind == Kind::Email {
                ui.label(ui::small(t, "Use a webmail permalink to reopen a message. An address opens a new draft only."));
            }
        }
        ui.label("Tags");
        ui.add(
            TextEdit::singleline(&mut self.tags)
                .desired_width(f32::INFINITY)
                .hint_text("Comma separated"),
        );
        ui.label(if self.kind == Kind::Note {
            "Note"
        } else {
            "Notes"
        });
        ui.add(
            TextEdit::multiline(&mut self.notes)
                .desired_width(f32::INFINITY)
                .desired_rows(if self.kind == Kind::Note { 7 } else { 4 })
                .hint_text("Plain text · stored only in this collection"),
        );
    }
}

impl Editor {
    pub fn new_node(reference: &Reference, from: Option<Id>) -> Self {
        Self::Node(NodeEdit::from_reference(reference, from))
    }

    pub fn edit(node: &Node) -> Self {
        Self::Node(NodeEdit {
            id: node.id,
            title: node.title.clone(),
            notes: node.notes.clone(),
            tags: node.tags.join(", "),
            ..NodeEdit::from_reference(&node.reference, None)
        })
    }

    pub fn link(edge: Edge) -> Self {
        Self::Link {
            edge,
            search: [String::new(), String::new()],
        }
    }

    pub fn relink(node: &Node, view: &Snapshot) -> Result<Option<Self>> {
        let count = view.graph().related_paths(node);
        Ok(pick_path(node.reference.kind())?.map(|path| Self::Relink {
            id: node.id,
            path,
            count,
            group: false,
        }))
    }

    fn title(&self) -> &'static str {
        match self {
            Self::Node(draft) if draft.id != 0 => "Edit node",
            Self::Node(_) => "New node",
            Self::Link { edge, .. } if edge.id != 0 => "Edit link",
            Self::Link { .. } => "New link",
            Self::Collection { rename: true, .. } => "Rename this collection",
            Self::Collection { .. } => "New collection",
            Self::Relink { .. } => "Relink a local reference",
            Self::RemoveNode(_) => "Remove this node?",
            Self::RemoveLink(_) => "Remove this link?",
            Self::RemoveCollection => "Remove this collection?",
            Self::Review(_) => "Review before opening",
        }
    }

    fn fields(&mut self, ui: &mut Ui, t: Palette, view: &Snapshot, problem: &mut String) {
        match self {
            Self::Node(draft) => draft.fields(ui, t, view, problem),
            Self::Link { edge, search } => {
                ui.label("From");
                endpoint(ui, view, "from", &mut edge.from, &mut search[0]);
                relation(ui, view, &mut edge.relation);
                ui.label("To");
                endpoint(ui, view, "to", &mut edge.to, &mut search[1]);
                if ui.button("Reverse direction").clicked() {
                    std::mem::swap(&mut edge.from, &mut edge.to);
                    search.swap(0, 1);
                }
                ui.label(ui::small(
                    t,
                    "The target lists this connection as a backlink.",
                ));
            }
            Self::Collection { rename, name } => {
                ui.add(
                    TextEdit::singleline(name)
                        .desired_width(f32::INFINITY)
                        .hint_text("Collection name"),
                );
                if !*rename {
                    ui.label("Creates an empty collection and switches to it. Links stay within a collection.");
                }
            }
            Self::Relink {
                id,
                path,
                count,
                group,
            } => {
                let node = view.endpoint(*id);
                ui.label(&node.title);
                ui.label(ui::small(t, "Old location"));
                ui.add(
                    egui::Label::new(RichText::new(node.reference.location()).monospace()).wrap(),
                );
                ui.label(ui::small(t, "Replacement"));
                ui.add(egui::Label::new(RichText::new(&*path).monospace()).wrap());
                if *count > 0 {
                    let message = if node.reference.kind() == Kind::Folder {
                        format!("Also update {count} other references at or beneath this folder")
                    } else {
                        format!("Also update {count} other references to this same file")
                    };
                    ui.checkbox(group, message);
                }
                ui.label("Names, links, tags, notes and page numbers stay intact. No files are moved. Check files again after a folder change.");
            }
            Self::RemoveNode(id) => {
                ui.label(format!("Remove “{}”, its notes and {} links from this collection? No source files will be deleted. This cannot be undone.", view.endpoint(*id).title, view.links(*id).len()));
            }
            Self::RemoveLink(edge) => {
                ui.label(format!(
                    "{}  →  {}  →  {}",
                    view.endpoint(edge.from).title,
                    edge.relation,
                    view.endpoint(edge.to).title
                ));
                ui.label("Both nodes will be kept.");
            }
            Self::RemoveCollection => {
                let graph = view.graph();
                ui.label(format!("Remove “{}” and all {} nodes and {} links? This permanently removes the notes in this collection. No source files will be deleted.", graph.name, graph.nodes.len(), graph.edges.len()));
            }
            Self::Review(plan) => {
                ui.label(plan.description);
                if let Some(program) = &plan.program {
                    ui.label(ui::small(t, "Browser"));
                    ui.add(
                        egui::Label::new(RichText::new(program.display().to_string()).monospace())
                            .wrap(),
                    );
                }
                ui.label(ui::small(t, "Target"));
                ui.add(egui::Label::new(RichText::new(&plan.address).monospace()).wrap());
                ui.label("Only open content you trust. The receiving app controls how the resource opens and may contact online services.");
            }
        }
    }

    fn controls(&self, ui: &mut Ui, t: Palette, queue: usize, problem: &mut String) -> Reply {
        let mut reply = Reply::Stay;
        let save = |ui: &mut Ui, label| {
            ui::primary(ui, t, label).clicked()
                || ui.input_mut(|i| i.consume_key(Modifiers::CTRL, Key::S))
        };
        let remove = |ui: &mut Ui| ui.button(RichText::new("Remove").color(t.danger)).clicked();
        match self {
            Self::Node(draft) => {
                if save(
                    ui,
                    if queue == 0 {
                        "Save node"
                    } else {
                        "Save & next"
                    },
                ) {
                    match draft.change() {
                        Ok(change) => reply = Reply::Save(change),
                        Err(e) => *problem = format!("{e:#}"),
                    }
                }
                if queue > 0 && ui.button("Skip").clicked() {
                    reply = Reply::Skip;
                }
            }
            Self::Link { edge, .. } => {
                if save(ui, "Save link") {
                    reply = Reply::Save(Change::Edge(edge.clone()));
                }
                if edge.id != 0 && ui.button("Remove link…").clicked() {
                    reply = Reply::ConfirmRemove(edge.clone());
                }
            }
            Self::Collection { rename, name } => {
                if save(ui, if *rename { "Rename" } else { "Create" }) {
                    reply = Reply::Save(if *rename {
                        Change::Rename(name.clone())
                    } else {
                        Change::Create(name.clone())
                    });
                }
            }
            Self::Relink {
                id, path, group, ..
            } => {
                if save(ui, "Update references") {
                    reply = Reply::Save(Change::Relink {
                        id: *id,
                        path: path.clone(),
                        group: *group,
                    });
                }
            }
            Self::RemoveNode(id) => {
                if remove(ui) {
                    reply = Reply::Save(Change::RemoveNode(*id));
                }
            }
            Self::RemoveLink(edge) => {
                if remove(ui) {
                    reply = Reply::Save(Change::RemoveEdge(edge.id));
                }
            }
            Self::RemoveCollection => {
                if remove(ui) {
                    reply = Reply::Save(Change::RemoveCollection);
                }
            }
            Self::Review(plan) => {
                if ui::primary(ui, t, "Open once").clicked() {
                    reply = Reply::Open(plan.clone());
                }
            }
        }
        if ui
            .button(if queue > 0 {
                "Cancel remaining"
            } else {
                "Cancel"
            })
            .clicked()
        {
            return Reply::Cancel;
        }
        reply
    }

    pub fn show(
        &mut self,
        ctx: &Context,
        t: Palette,
        view: &Snapshot,
        queue: usize,
        problem: &mut String,
        session: u64,
    ) -> Reply {
        let modal = egui::Modal::new(egui::Id::new(("editor", session)))
            .frame(ui::card(t))
            .show(ctx, |ui| {
                ui.set_width(560.);
                ui.horizontal_wrapped(|ui| {
                    ui.label(ui::section(self.title()));
                    if queue > 0 {
                        ui::badge(ui, t, &format!("{queue} more"));
                    }
                });
                egui::ScrollArea::vertical()
                    .max_height((ctx.content_rect().height() - 230.).max(180.))
                    .show(ui, |ui| {
                        self.fields(ui, t, view, problem);
                    });
                if !problem.is_empty() {
                    ui.colored_label(t.danger, shorten(problem, 250))
                        .on_hover_text(&*problem);
                }
                ui.horizontal_wrapped(|ui| self.controls(ui, t, queue, problem))
                    .inner
            });
        if ctx.input(|i| i.key_pressed(Key::Escape)) && modal.should_close() {
            Reply::Cancel
        } else {
            modal.inner
        }
    }
}
