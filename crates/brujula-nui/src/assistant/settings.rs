// SPDX-License-Identifier: GPL-3.0-or-later
//! The assistant's settings, inside its own panel: they slide over the conversation so the
//! provider, the key and what the assistant may do can be changed without leaving the page.

use brujula_core::ai::tasks::Task;
use brujula_core::ai::{AiSettings, Autonomy, Provider};
use egui::{
    pos2, text::LayoutJob, vec2, Align, Color32, CornerRadius, CursorIcon, FontId, Frame, Id,
    Label, Layout, Margin, Rect, Response, Role, ScrollArea, Sense, Stroke, StrokeKind, TextFormat,
    Ui, UiBuilder, WidgetInfo,
};

use crate::field::{self, Edit};
use crate::look::Look;
use crate::sidebar::{focus_ring, icon, line};
use crate::top;

const HEAD: f32 = 54.0;
const SIDE: i8 = 14;
const FIELD: f32 = 34.0;
const PILL: f32 = 32.0;

/// What the person did to a scheduled task in the list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskAct {
    Enable(bool),
    Run,
    Delete,
}

/// A scheduled task, with when it last ran in words.
pub struct TaskCard {
    pub task: Task,
    pub when: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// Back to the conversation.
    Back,
    /// A setting and its new value, under the names the preferences page uses.
    Change(&'static str, String),
    Task(u32, TaskAct),
    /// «Todos los ajustes».
    All,
    Edit(Edit),
}

#[derive(Default)]
pub struct Pane {
    settings: AiSettings,
    key_set: bool,
    status: String,
    tasks: Vec<TaskCard>,
    /// What is typed in the fields, which is kept on Enter or on leaving them.
    model: String,
    address: String,
    block: String,
    /// The list of providers is open.
    picking: bool,
}

impl Pane {
    /// Puts the controls in line with the settings.
    pub fn sync(&mut self, settings: &AiSettings, key_set: bool, status: &str) {
        // What is being typed stays unless the setting itself changed.
        if settings.model != self.settings.model || settings.provider != self.settings.provider {
            self.model.clone_from(&settings.model);
        }
        if settings.base_url != self.settings.base_url
            || settings.provider != self.settings.provider
        {
            self.address.clone_from(&settings.base_url);
        }
        self.settings = settings.clone();
        self.key_set = key_set;
        self.set_status(status);
    }

    /// The scheduled tasks, each with what it last found.
    pub fn sync_tasks(&mut self, tasks: Vec<TaskCard>) {
        self.tasks = tasks;
    }

    /// A line under «Probar la conexión».
    pub fn set_status(&mut self, status: &str) {
        status.clone_into(&mut self.status);
    }

    pub(super) fn ui(&mut self, ui: &mut Ui, look: &Look) -> Option<Outcome> {
        let area = ui.max_rect();
        let mut out = None;
        let back =
            Rect::from_min_size(pos2(area.left() + 8.0, area.top() + 13.0), vec2(28.0, 28.0));
        if top::button(
            ui,
            look,
            back,
            "assistant-back",
            "Volver a la conversación",
            "arrow-left",
            look.ink,
            true,
        )
        .clicked()
        {
            out = Some(Outcome::Back);
        }
        line(
            ui,
            pos2(back.right() + 8.0, back.center().y),
            area.right() - back.right() - 16.0,
            "Ajustes del asistente",
            look.strong(15.0),
            look.ink,
        );
        let body = Rect::from_min_max(pos2(area.left(), area.top() + HEAD), area.max);
        let mut child = ui.new_child(UiBuilder::new().max_rect(body).id_salt("assistant-options"));
        child.set_clip_rect(body.intersect(ui.clip_rect()));
        ScrollArea::vertical()
            .id_salt("brujula-assistant-options")
            .auto_shrink([false, false])
            .show(&mut child, |ui| {
                Frame::NONE
                    .inner_margin(Margin {
                        left: SIDE,
                        right: SIDE,
                        top: 0,
                        bottom: SIDE,
                    })
                    .show(ui, |ui| {
                        ui.set_width(body.width() - 2.0 * f32::from(SIDE));
                        ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                        self.provider(ui, look, &mut out);
                        self.permissions(ui, look, &mut out);
                        self.scheduled(ui, look, &mut out);
                        self.rest(ui, look, &mut out);
                    });
            });
        out
    }

    fn provider(&mut self, ui: &mut Ui, look: &Look, out: &mut Option<Outcome>) {
        let provider = self.settings.provider;
        heading(ui, look, "Proveedor");
        caption(ui, look, "Quién responde", ui.available_width());
        self.select(ui, look, out);
        caption(ui, look, "Modelo", ui.available_width());
        let model = Typed {
            key: "model",
            name: "Modelo",
            hint: provider.default_model(),
            limit: 80,
            saved: &mut self.settings.model,
        };
        model.show(ui, look, &mut self.model, out);
        if provider.takes_address() {
            caption(ui, look, "Dirección del servidor", ui.available_width());
            let address = Typed {
                key: "base_url",
                name: "Dirección del servidor",
                hint: provider.default_base(),
                limit: 300,
                saved: &mut self.settings.base_url,
            };
            address.show(ui, look, &mut self.address, out);
            hint(ui, look, "https, o http solo si está en este equipo");
        }
        if provider.can_have_key() {
            title(ui, look, "Clave de API");
            hint(
                ui,
                look,
                if self.key_set {
                    "Guardada en el llavero del sistema."
                } else if provider.needs_key() {
                    "Hace falta una clave. Se guarda en el llavero del sistema, no en un archivo."
                } else {
                    "Opcional para este servidor. Se guarda en el llavero del sistema."
                },
            );
            ui.horizontal(|ui| {
                let set = if self.key_set {
                    "Cambiar"
                } else {
                    "Poner la clave"
                };
                if pill(ui, look, set, look.sunken, look.ink, 0.0).clicked() {
                    *out = Some(Outcome::Change("key.set", String::new()));
                }
                if self.key_set
                    && pill(ui, look, "Quitar", Color32::TRANSPARENT, look.quiet, 0.0).clicked()
                {
                    *out = Some(Outcome::Change("key.clear", String::new()));
                }
            });
        }
        title(ui, look, "Conexión");
        if pill(ui, look, "Probar la conexión", look.sunken, look.ink, 0.0).clicked() {
            *out = Some(Outcome::Change("test", String::new()));
        }
        if !self.status.is_empty() {
            hint(ui, look, &self.status);
        }
    }

    /// The provider chosen; pressing it opens the list of the others under it.
    fn select(&mut self, ui: &mut Ui, look: &Look, out: &mut Option<Outcome>) {
        let now = self.settings.provider;
        let width = ui.available_width();
        let (at, response) = ui.allocate_exact_size(vec2(width, FIELD), Sense::click());
        let said = format!("Quién responde: {}", now.label());
        response.widget_info(|| WidgetInfo::labeled(Role::Button, true, &said));
        let radius = CornerRadius::same(10);
        ui.painter().rect_filled(at, radius, look.sunken);
        if response.has_focus() {
            focus_ring(ui, look, at, radius);
        }
        line(
            ui,
            pos2(at.left() + 10.0, at.center().y),
            width - 40.0,
            now.label(),
            look.regular(13.5),
            look.ink,
        );
        let chevron =
            Rect::from_center_size(pos2(at.right() - 16.0, at.center().y), vec2(12.0, 12.0));
        icon(ui, chevron, "chevron-down", look.quiet);
        if response.on_hover_cursor(CursorIcon::PointingHand).clicked() {
            self.picking = !self.picking;
        }
        if !self.picking {
            return;
        }
        if field::escape(ui) {
            self.picking = false;
        }
        for provider in Provider::ALL {
            let chosen = provider == now;
            let (row, response) = ui.allocate_exact_size(vec2(width, 30.0), Sense::click());
            response.widget_info(|| {
                WidgetInfo::selected(Role::ListBoxOption, true, chosen, provider.label())
            });
            let radius = CornerRadius::same(8);
            if chosen {
                ui.painter().rect_filled(row, radius, look.accent_soft);
            } else if response.hovered() {
                ui.painter().rect_filled(row, radius, look.hover);
            }
            if response.has_focus() {
                focus_ring(ui, look, row, radius);
            }
            line(
                ui,
                pos2(row.left() + 10.0, row.center().y),
                width - 20.0,
                provider.label(),
                look.regular(13.0),
                look.ink,
            );
            if response.clicked() {
                self.picking = false;
                if !chosen {
                    *out = Some(Outcome::Change("provider", provider.id().to_owned()));
                }
            }
        }
    }

    fn permissions(&mut self, ui: &mut Ui, look: &Look, out: &mut Option<Outcome>) {
        let s = &self.settings;
        heading(ui, look, "Qué puede hacer");
        let rows = [
            (
                "read",
                "Ver tus pestañas y leer páginas",
                "Solo las que apruebes; nunca contraseñas ni pagos",
                s.read,
                true,
            ),
            (
                "confirm_reads",
                "Preguntar antes de leer un sitio",
                "La primera vez que lee un sitio en cada conversación",
                s.confirm_reads,
                s.read,
            ),
            (
                "open",
                "Abrir pestañas sin preguntar",
                "Si no, pregunta cada vez",
                s.open == Autonomy::Auto,
                true,
            ),
            (
                "interact",
                "Pulsar y escribir en páginas",
                "Siempre pregunta antes de cada acción",
                s.interact,
                true,
            ),
            (
                "organize",
                "Organizar tus pestañas",
                "Fijar, mover y meter en carpetas; si va a cerrar, pregunta",
                s.organize,
                true,
            ),
        ];
        for (key, name, what, on, shown) in rows {
            if shown {
                switch_row(ui, look, key, name, what, on, out);
            }
        }
    }

    fn scheduled(&mut self, ui: &mut Ui, look: &Look, out: &mut Option<Outcome>) {
        heading(ui, look, "Tareas programadas");
        switch_row(
            ui,
            look,
            "tasks",
            "Dejar que la IA proponga tareas",
            "Las confirmas tú. Solo leen los sitios que nombran, con Brújula abierto",
            self.settings.tasks,
            out,
        );
        switch_row(
            ui,
            look,
            "task_login",
            "Dejar que inicien sesión",
            "Con la contraseña que tengas guardada; la IA no la ve. Apagado por defecto",
            self.settings.task_login,
            out,
        );
        if self.tasks.is_empty() {
            hint(
                ui,
                look,
                "Aún no hay ninguna. Prueba a pedirle: «cada mañana mira Ágora y dime si hay \
                 novedades».",
            );
        }
        for card in &self.tasks {
            ui.push_id(card.task.id, |ui| task(ui, look, card, out));
        }
    }

    /// The search box, the excluded sites and the two buttons at the end.
    fn rest(&mut self, ui: &mut Ui, look: &Look, out: &mut Option<Outcome>) {
        heading(ui, look, "Buscador");
        switch_row(
            ui,
            look,
            "search",
            "Que la IA gestione el buscador",
            "En el Spotlight, «Preguntar a…» va primero",
            self.settings.search,
            out,
        );
        heading(ui, look, "Sitios excluidos");
        title(ui, look, "Nunca ve ni toca estos sitios");
        let width = ui.available_width();
        let (row, _) = ui.allocate_exact_size(vec2(width, FIELD), Sense::hover());
        let at = Rect::from_min_max(row.min, pos2(row.right() - 38.0, row.bottom()));
        let response = field::Boxed {
            id: Id::unique("brujula-assistant-block"),
            name: "Sitio que excluir",
            hint: "banco.com",
            limit: 120,
        }
        .show(ui, look, at, &mut self.block);
        if let Some(edit) = field::menu(&response) {
            *out = Some(Outcome::Edit(edit));
        }
        let entered = response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        let add = Rect::from_min_size(pos2(row.right() - 31.0, row.top() + 2.0), vec2(30.0, 30.0));
        let added = top::button(
            ui,
            look,
            add,
            "assistant-block-add",
            "Excluir este sitio",
            "plus",
            look.ink,
            true,
        )
        .clicked();
        if (entered || added) && !self.block.trim().is_empty() {
            let site = std::mem::take(&mut self.block);
            *out = Some(Outcome::Change("blocked.add", site.trim().to_owned()));
        }
        for site in &self.settings.blocked {
            chip(ui, look, site, out);
        }
        ui.add_space(10.0);
        let half = (ui.available_width() - 8.0) / 2.0;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            if pill(ui, look, "Apagar el asistente", look.sunken, look.ink, half).clicked() {
                *out = Some(Outcome::Change("enabled", "0".to_owned()));
            }
            let all = "Todos los ajustes";
            if pill(ui, look, all, Color32::TRANSPARENT, look.quiet, half).clicked() {
                *out = Some(Outcome::All);
            }
        });
    }
}

/// A field whose text is a setting: it is kept on Enter or on leaving it, if it changed.
struct Typed<'a> {
    key: &'static str,
    name: &'a str,
    hint: &'a str,
    limit: usize,
    saved: &'a mut String,
}

impl Typed<'_> {
    fn show(self, ui: &mut Ui, look: &Look, text: &mut String, out: &mut Option<Outcome>) {
        let width = ui.available_width();
        let (at, _) = ui.allocate_exact_size(vec2(width, FIELD), Sense::hover());
        let response = field::Boxed {
            id: Id::unique(("brujula-assistant-field", self.key)),
            name: self.name,
            hint: self.hint,
            limit: self.limit,
        }
        .show(ui, look, at, text);
        if let Some(edit) = field::menu(&response) {
            *out = Some(Outcome::Edit(edit));
        }
        // Its menu takes the keyboard for a moment: that is not leaving it.
        let left = response.lost_focus() && !response.context_menu_opened();
        if left && text.trim() != self.saved {
            // Said once: leaving is reported for two frames.
            text.trim().clone_into(self.saved);
            *out = Some(Outcome::Change(self.key, self.saved.clone()));
        }
    }
}

/// Text that wraps, read aloud as it is.
fn text(ui: &mut Ui, text: &str, font: FontId, ink: Color32, width: f32) -> Response {
    let mut job = LayoutJob::single_section(text.to_owned(), TextFormat::simple(font, ink));
    job.wrap.max_width = width;
    let galley = ui.painter().layout_job(job);
    ui.add(Label::new(galley))
}

fn heading(ui: &mut Ui, look: &Look, name: &str) {
    ui.add_space(10.0);
    text(
        ui,
        name,
        look.strong(12.0),
        look.faint,
        ui.available_width(),
    );
}

fn title(ui: &mut Ui, look: &Look, name: &str) {
    ui.add_space(4.0);
    text(ui, name, look.medium(13.0), look.ink, ui.available_width());
}

/// The title of a control that says its own name, so that it is not read aloud twice.
fn caption(ui: &mut Ui, look: &Look, name: &str, width: f32) {
    ui.add_space(4.0);
    let mut job = LayoutJob::single_section(
        name.to_owned(),
        TextFormat::simple(look.medium(13.0), look.ink),
    );
    job.wrap.max_width = width;
    let galley = ui.painter().layout_job(job);
    let (at, _) = ui.allocate_exact_size(vec2(width, galley.size().y), Sense::hover());
    ui.painter().galley(at.min, galley, look.ink);
}

fn hint(ui: &mut Ui, look: &Look, what: &str) {
    text(
        ui,
        what,
        look.regular(11.5),
        look.faint,
        ui.available_width(),
    );
}

/// A rounded button as wide as `width`, or as its text asks if that is zero.
fn pill(ui: &mut Ui, look: &Look, name: &str, fill: Color32, ink: Color32, width: f32) -> Response {
    let galley = ui
        .painter()
        .layout_no_wrap(name.to_owned(), look.medium(13.0), ink);
    let width = if width > 0.0 {
        width
    } else {
        galley.size().x + 26.0
    };
    let (at, response) = ui.allocate_exact_size(vec2(width, PILL), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, name));
    let radius = CornerRadius::same(16);
    if fill != Color32::TRANSPARENT {
        ui.painter().rect_filled(at, radius, fill);
    } else {
        ui.painter()
            .rect_stroke(at, radius, Stroke::new(1.0, look.line), StrokeKind::Inside);
    }
    if response.hovered() {
        ui.painter()
            .rect_filled(at, radius, look.ink.gamma_multiply(0.08));
    }
    if response.has_focus() {
        focus_ring(ui, look, at, radius);
    }
    ui.painter()
        .galley(at.center() - galley.size() / 2.0, galley, ink);
    response
}

/// A switch at `at`, read aloud as `name`.
pub(crate) fn switch(ui: &mut Ui, look: &Look, at: Rect, id: Id, name: &str, on: bool) -> Response {
    let response = ui.interact(at, id, Sense::click());
    response.widget_info(|| WidgetInfo::selected(Role::CheckBox, true, on, name));
    let time = if look.still { 0.0 } else { 0.12 };
    let moved = ui.ctx().animate_bool_with_time(id, on, time);
    let radius = CornerRadius::same(11);
    let off = look.ink.gamma_multiply(0.18);
    ui.painter()
        .rect_filled(at, radius, off.lerp_to_gamma(look.accent, moved));
    let knob = pos2(
        egui::lerp(at.left() + 11.0..=at.right() - 11.0, moved),
        at.center().y,
    );
    ui.painter().circle_filled(knob, 9.0, Color32::WHITE);
    if response.has_focus() {
        focus_ring(ui, look, at.expand(3.0), CornerRadius::same(14));
    }
    response.on_hover_cursor(CursorIcon::PointingHand)
}

/// A title, a line under it saying what it does, and the switch at the end.
fn switch_row(
    ui: &mut Ui,
    look: &Look,
    key: &'static str,
    name: &str,
    what: &str,
    on: bool,
    out: &mut Option<Outcome>,
) {
    let width = ui.available_width();
    let texts = ui.allocate_ui_with_layout(
        vec2(width - 52.0, 0.0),
        Layout::top_down(Align::Min),
        |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            caption(ui, look, name, width - 52.0);
            text(ui, what, look.regular(11.5), look.faint, width - 52.0);
        },
    );
    let row = texts.response.rect;
    let at = Rect::from_min_size(
        pos2(row.left() + width - 40.0, row.center().y - 11.0),
        vec2(40.0, 22.0),
    );
    let id = Id::unique(("brujula-assistant-switch", key));
    if switch(ui, look, at, id, name, on).clicked() {
        let value = match (key, on) {
            ("open", false) => "auto",
            ("open", true) => "ask",
            (_, false) => "1",
            (_, true) => "0",
        };
        *out = Some(Outcome::Change(key, value.to_owned()));
    }
}

fn task(ui: &mut Ui, look: &Look, card: &TaskCard, out: &mut Option<Outcome>) {
    let task = &card.task;
    Frame::NONE
        .fill(look.sunken)
        .corner_radius(CornerRadius::same(14))
        .inner_margin(Margin::symmetric(12, 10))
        .show(ui, |ui| {
            let width = ui.available_width();
            ui.set_width(width);
            ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
            let (head, response) = ui.allocate_exact_size(vec2(width, 22.0), Sense::hover());
            response.widget_info(|| WidgetInfo::labeled(Role::Label, true, &task.name));
            line(
                ui,
                pos2(head.left(), head.center().y),
                width - 48.0,
                &task.name,
                look.medium(13.0),
                look.ink,
            );
            let at = Rect::from_min_size(pos2(head.right() - 40.0, head.top()), vec2(40.0, 22.0));
            let id = Id::unique(("brujula-assistant-task", task.id));
            let name = format!("Activada: {}", task.name);
            if switch(ui, look, at, id, &name, task.enabled)
                .on_hover_text("Activada")
                .clicked()
            {
                *out = Some(Outcome::Task(task.id, TaskAct::Enable(!task.enabled)));
            }
            let about = format!("{} · {}", task.schedule.describe(), task.hosts.join(", "));
            hint(ui, look, &about);
            if !task.logins.is_empty() {
                let who: Vec<String> = task
                    .logins
                    .iter()
                    .map(|l| format!("{} ({})", l.host, l.user))
                    .collect();
                hint(ui, look, &format!("Inicia sesión en {}", who.join(", ")));
            }
            if !task.last_result.is_empty() {
                let found: String = task.last_result.chars().take(400).collect();
                let last = format!("{}: {found}", card.when);
                // What it found can be selected and copied.
                ui.style_mut().interaction.selectable_labels = true;
                text(ui, &last, look.regular(12.0), look.quiet, width);
                ui.style_mut().interaction.selectable_labels = false;
            }
            let (row, _) = ui.allocate_exact_size(vec2(width, PILL), Sense::hover());
            let mut child = ui.new_child(UiBuilder::new().max_rect(row));
            if pill(
                &mut child,
                look,
                "Ejecutar ahora",
                look.raised,
                look.ink,
                130.0,
            )
            .clicked()
            {
                *out = Some(Outcome::Task(task.id, TaskAct::Run));
            }
            let del =
                Rect::from_min_size(pos2(row.right() - 28.0, row.top() + 2.0), vec2(28.0, 28.0));
            let key = format!("assistant-task-del-{}", task.id);
            let tip = "Borrar la tarea";
            if top::button(ui, look, del, &key, tip, "close", look.ink, true).clicked() {
                *out = Some(Outcome::Task(task.id, TaskAct::Delete));
            }
        });
}

/// An excluded site, with the button that takes it off the list.
fn chip(ui: &mut Ui, look: &Look, site: &str, out: &mut Option<Outcome>) {
    let width = ui.available_width();
    let (row, response) = ui.allocate_exact_size(vec2(width, 30.0), Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, site));
    ui.painter()
        .rect_filled(row, CornerRadius::same(15), look.sunken);
    line(
        ui,
        pos2(row.left() + 12.0, row.center().y),
        width - 46.0,
        site,
        look.regular(12.5),
        look.ink,
    );
    let at = Rect::from_min_size(pos2(row.right() - 28.0, row.top() + 3.0), vec2(24.0, 24.0));
    let key = format!("assistant-unblock-{site}");
    let tip = "Quitar de la lista";
    if top::button(ui, look, at, &key, tip, "close", look.ink, true).clicked() {
        *out = Some(Outcome::Change("blocked.remove", site.to_owned()));
    }
}
