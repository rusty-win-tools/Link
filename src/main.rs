#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod editor;
mod graph;
mod index;
mod map;
mod opening;
mod resource;
mod views;

use anyhow::{Context as _, Result};
use editor::{Editor, Reply};
use graph::{Change, Edge, Id, Library};
use index::{Filter, Health, Snapshot};
use opening::{Intent, Plan};
use pulse_ui::{
    self as ui, Latest, Shell, eframe,
    egui::{self, Context, Key, Modifiers},
};
use resource::Reference;
use std::{collections::VecDeque, path::PathBuf, sync::Arc};

fn main() {
    ui::run("Link", |cc, shell| Link::new(&cc.egui_ctx, shell));
}

enum Done {
    Loaded(Result<Arc<Snapshot>>),
    Saved(Result<(Arc<Snapshot>, Option<Id>)>),
    Inspected(Health),
    Incoming(Result<VecDeque<Reference>>),
    Preview(Result<Plan>),
    Opened(Result<()>),
}

#[derive(Default)]
struct Navigation {
    focus: Id,
    history: Vec<Id>,
    filter: Filter,
    filtered: Vec<Id>,
    last_filter: Option<Filter>,
    reveal_selection: bool,
    map_relation: String,
    map_page: usize,
    map_search: String,
    link_query: String,
    link_type: String,
    link_focus: bool,
    health: Health,
}

struct Link {
    shell: Shell,
    page: usize,
    view: Arc<Snapshot>,
    nav: Navigation,
    editor: Option<Editor>,
    editor_id: u64,
    queue: VecDeque<Reference>,
    load_error: String,
    problem: String,
    busy: Option<&'static str>,
    result: Arc<Latest<Done>>,
}

impl Link {
    fn new(ctx: &Context, shell: Shell) -> Self {
        let mut app = Self {
            shell,
            page: 0,
            view: Arc::new(Snapshot::new(Library::default())),
            nav: Navigation::default(),
            editor: None,
            editor_id: 0,
            queue: VecDeque::new(),
            load_error: String::new(),
            problem: String::new(),
            busy: None,
            result: Latest::new(ctx),
        };
        app.load();
        app
    }

    fn start(&mut self, caption: &'static str, work: impl FnOnce() -> Done + Send + 'static) {
        if self.busy.is_some() {
            return;
        }
        self.problem.clear();
        let result = self.result.clone();
        match std::thread::Builder::new().spawn(move || result.post(work())) {
            Ok(_) => self.busy = Some(caption),
            Err(e) => self.problem = format!("Couldn't start task: {e}"),
        }
    }

    fn load(&mut self) {
        let path = self.shell.dir.join("library.json");
        self.start("Loading collections…", move || {
            Done::Loaded(Library::load(&path).map(Snapshot::new).map(Arc::new))
        });
        if self.busy.is_none() {
            self.load_error = self.problem.clone();
        }
    }

    fn save(&mut self, change: Change) {
        if !self.load_error.is_empty() {
            return;
        }
        let path = self.shell.dir.join("library.json");
        let previous = self.view.clone();
        self.start("Saving local collection…", move || {
            let result = (|| {
                let relink = matches!(&change, Change::Relink { .. });
                let (library, focus) = previous.library.changed(change)?;
                let next = Snapshot::new(library);
                if relink && let Some(id) = focus {
                    opening::check(&next.endpoint(id).reference)
                        .context("Cannot use this replacement.")?;
                }
                next.library.save(&path)?;
                Ok((Arc::new(next), focus))
            })();
            Done::Saved(result)
        });
    }

    fn receive(&mut self) {
        let Some(done) = self.result.take() else {
            return;
        };
        self.busy = None;
        match done {
            Done::Loaded(Ok(view)) => {
                self.load_error.clear();
                self.nav = Navigation::default();
                self.nav.focus = view.order.first().copied().unwrap_or(0);
                self.view = view;
            }
            Done::Loaded(Err(e)) => self.load_error = format!("{e:#}"),
            Done::Saved(Ok((next, focus))) => {
                self.editor = None;
                if self.view.graph().id != next.graph().id {
                    self.page = 0;
                    self.nav = Navigation::default();
                } else {
                    self.nav.health.retain(|id, _| {
                        next.node(*id)
                            .zip(self.view.node(*id))
                            .is_some_and(|(a, b)| a.reference == b.reference)
                    });
                    self.nav.history.retain(|id| next.node(*id).is_some());
                }
                self.view = next;
                self.nav.last_filter = None;
                if self.nav.health.is_empty() {
                    self.nav.filter.problems = false;
                }
                if let Some(id) = focus {
                    self.navigate(id, 0);
                } else if self.view.node(self.nav.focus).is_none() {
                    self.nav.focus = self.view.order.first().copied().unwrap_or(0);
                }
                for kind in [
                    &mut self.nav.filter.relation,
                    &mut self.nav.map_relation,
                    &mut self.nav.link_type,
                ] {
                    if !self.view.types.contains(kind) {
                        kind.clear();
                    }
                }
                self.nav.map_page = 0;
                if self.queue.is_empty() {
                    self.shell.notice("Saved locally.");
                }
                self.next_queued();
            }
            Done::Inspected(health) => {
                let problems = health.values().filter(|v| v.is_err()).count();
                self.shell.notice(format!(
                    "Checked {} local references. {problems} need attention.",
                    health.len()
                ));
                self.nav.health = health;
                self.nav.last_filter = None;
            }
            Done::Incoming(Ok(queue)) => {
                self.queue = queue;
                self.next_queued();
            }
            Done::Preview(Ok(plan)) => self.show(Editor::Review(plan)),
            Done::Opened(Ok(())) => {
                self.editor = None;
                self.shell.notice("Open request sent.");
            }
            Done::Opened(Err(e))
            | Done::Saved(Err(e))
            | Done::Preview(Err(e))
            | Done::Incoming(Err(e)) => {
                self.problem = format!("{e:#}");
            }
        }
    }

    fn inspect(&mut self) {
        let view = self.view.clone();
        self.start("Checking local references…", move || {
            Done::Inspected(view.check_files())
        });
    }

    fn request(&mut self, reference: &Reference, intent: Intent) {
        let reference = reference.clone();
        self.start("Checking the open request…", move || {
            Done::Preview(Plan::prepare(reference, intent))
        });
    }

    fn use_paths(&mut self, paths: Vec<PathBuf>) {
        if paths.is_empty() {
            return;
        }
        if paths.len() > 50 {
            self.problem = "Add up to 50 files and folders at once.".into();
            return;
        }
        self.start("Checking dropped paths…", move || {
            Done::Incoming(
                paths
                    .into_iter()
                    .enumerate()
                    .map(|(i, path)| {
                        opening::dropped(path)
                            .with_context(|| format!("Input {} · batch not added", i + 1))
                    })
                    .collect(),
            )
        });
    }

    fn pick_files(&mut self) {
        if let Some(paths) = rfd::FileDialog::new().pick_files() {
            self.use_paths(paths);
        }
    }

    fn add_folder(&mut self) {
        if let Some(path) = rfd::FileDialog::new().pick_folder() {
            self.use_paths(vec![path]);
        }
    }

    fn show(&mut self, editor: Editor) {
        self.editor_id = self.editor_id.wrapping_add(1);
        self.problem.clear();
        self.editor = Some(editor);
    }

    fn next_queued(&mut self) {
        if let Some(reference) = self.queue.pop_front() {
            self.show(Editor::new_node(&reference, None));
        }
    }

    fn new_node(&mut self) {
        self.show(Editor::new_node(&Reference::Note, None));
    }

    fn new_link(&mut self) {
        if self.view.order.len() < 2 {
            self.shell
                .notice("Create a second node or choose New linked node in Library.");
        } else {
            self.show(Editor::link(Edge::new(self.nav.focus, 0, "Related to")));
        }
    }

    fn navigate(&mut self, id: Id, page: usize) {
        if self.view.node(id).is_none() {
            return;
        }
        if id != self.nav.focus && self.view.node(self.nav.focus).is_some() {
            if self.nav.history.len() >= 100 {
                self.nav.history.remove(0);
            }
            self.nav.history.push(self.nav.focus);
        }
        if page == 0 || self.nav.focus != id {
            self.nav.filter = Filter::default();
            self.nav.reveal_selection = true;
        }
        self.nav.focus = id;
        self.nav.map_page = 0;
        self.page = page;
    }

    fn back(&mut self) {
        if let Some(previous) = self.nav.history.pop() {
            self.nav.focus = previous;
            self.nav.map_page = 0;
            self.nav.filter = Filter::default();
            self.nav.reveal_selection = true;
            if self.page != 1 {
                self.page = 0;
            }
        }
    }

    fn editor(&mut self, ctx: &Context) {
        let Some(editor) = self.editor.as_mut() else {
            return;
        };
        let reply = editor.show(
            ctx,
            self.shell.t,
            &self.view,
            self.queue.len(),
            &mut self.problem,
            self.editor_id,
        );
        match reply {
            Reply::Stay => {}
            Reply::Skip => self.next_queued(),
            Reply::Cancel => {
                self.queue.clear();
                self.problem.clear();
                self.editor = None;
            }
            Reply::Save(change) => self.save(change),
            Reply::ConfirmRemove(edge) => self.show(Editor::RemoveLink(edge)),
            Reply::Open(plan) => self.start("Opening…", move || Done::Opened(plan.send())),
        }
    }

    fn shortcuts(&mut self, ctx: &Context) {
        let shortcut = |key| ctx.input_mut(|i| i.consume_key(Modifiers::CTRL, key));
        let paths = ui::dropped(ctx);
        if !paths.is_empty() {
            self.use_paths(paths);
        } else if shortcut(Key::N) {
            self.new_node();
        } else if shortcut(Key::O) {
            self.pick_files();
        } else if shortcut(Key::K) {
            self.new_link();
        } else if shortcut(Key::M) {
            self.page = 1;
        } else if ctx.input_mut(|i| i.consume_key(Modifiers::ALT, Key::ArrowLeft)) {
            self.back();
        }
    }
}

impl eframe::App for Link {
    fn update(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        self.receive();
        if self.editor.is_none() && self.busy.is_none() && self.load_error.is_empty() {
            self.shortcuts(ctx);
        }
        self.shell.nav(
            ctx,
            &mut self.page,
            &[
                ("\u{e8f1}", "Library"),
                ("\u{e8fd}", "Map"),
                ("\u{e71b}", "Links"),
                ("\u{e8b7}", "Collections"),
            ],
            "Ctrl+N   New node\nCtrl+K   New link\nCtrl+M   Map",
        );
        let t = self.shell.t;
        ui::body(t).show(ctx, |ui| {
            if self.busy.is_some() || self.editor.is_some() { ui.disable(); }
            if !self.load_error.is_empty() {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    ui.heading("Library could not be loaded");
                    ui.colored_label(t.danger, &self.load_error);
                    ui.label("No changes will be written. With Link closed, repair or move the file below, or restore a known-good backup.");
                    ui.label(self.shell.dir.join("library.json").display().to_string());
                    if ui.button("Retry load").clicked() { self.load(); }
                });
                return;
            }
            if !self.problem.is_empty() && self.editor.is_none() {
                ui::panel(ui, t, |ui| {
                    ui.colored_label(t.danger, editor::shorten(&self.problem, 230)).on_hover_text(&self.problem);
                    if ui.small_button("Dismiss").clicked() { self.problem.clear(); }
                });
            }
            match self.page {
                0 => self.library_page(ui),
                1 => self.map_page(ui),
                2 => self.links_page(ui),
                _ => self.collections_page(ui),
            }
        });
        if let Some(label) = self.busy {
            if ctx.input(|i| i.viewport().close_requested()) {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            }
            egui::Modal::new("busy".into())
                .frame(ui::card(t))
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(label);
                    });
                });
        } else {
            self.editor(ctx);
        }
        self.shell.finish(ctx);
    }
}
