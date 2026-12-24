// SPDX-License-Identifier: GPL-3.0-or-later

use std::cell::RefCell;
use std::rc::Rc;

use brujula_core::ai::markup::spans;
use brujula_core::ai::tasks::Task;
use brujula_core::ai::{AiSettings, Provider};
use egui::{Event, Key};
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;

use super::settings::{Outcome as Set, TaskAct, TaskCard};
use super::*;

type Seen = Rc<RefCell<Vec<Outcome>>>;

fn harness(start: impl FnOnce(&mut Assistant)) -> (Harness<'static>, Seen, Rc<RefCell<Assistant>>) {
    let assistant = Rc::new(RefCell::new(Assistant::default()));
    start(&mut assistant.borrow_mut());
    let seen = Seen::default();
    let (shown, drawn) = (seen.clone(), assistant.clone());
    // Without movement: what slides is already there.
    let look = Look::new(false, "#0c9a58", true);
    let fonts = crate::look::fonts();
    let mut ready = false;
    let mut h = Harness::builder()
        .with_size(vec2(WIDTH, 1400.0))
        .build_ui(move |view| {
            if !ready {
                view.ctx().set_fonts(fonts.clone());
                look.apply(view.ctx());
                ready = true;
                view.ctx().request_repaint();
                return;
            }
            if let Some(outcome) = drawn.borrow_mut().ui(view, &look) {
                shown.borrow_mut().push(outcome);
            }
        });
    h.run_steps(3);
    (h, seen, assistant)
}

fn write(h: &mut Harness<'_>, text: &str) {
    h.event(Event::Text(text.to_owned()));
    h.run_steps(3);
}

fn press(h: &mut Harness<'_>, key: Key) {
    h.key_press(key);
    h.run_steps(3);
}

fn click(h: &mut Harness<'_>, label: &str) {
    h.get_by_label(label).click();
    h.run_steps(3);
}

fn taken(seen: &Seen) -> Vec<Outcome> {
    std::mem::take(&mut seen.borrow_mut())
}

#[test]
fn enter_sends_what_was_written_and_the_keyboard_stays_in_the_line() {
    let (mut h, seen, assistant) = harness(Assistant::focus_input);
    press(&mut h, Key::Enter);
    assert!(taken(&seen).is_empty(), "nothing to send");
    write(&mut h, "hola");
    press(&mut h, Key::Enter);
    assert_eq!(taken(&seen), [Outcome::Submit("hola".to_owned())]);
    write(&mut h, "otra");
    click(&mut h, "Enviar");
    assert_eq!(taken(&seen), [Outcome::Submit("otra".to_owned())]);
    assert!(assistant.borrow().input.is_empty());
}

#[test]
fn an_empty_conversation_offers_things_to_try() {
    let (mut h, seen, assistant) = harness(|_| {});
    click(&mut h, "Resume esta página");
    assert_eq!(
        taken(&seen),
        [Outcome::Submit("Resume esta página".to_owned())]
    );
    assistant.borrow_mut().add_user("hola");
    h.run_steps(3);
    assert!(h.query_by_label("Resume esta página").is_none());
    assert!(h.query_by_label("hola").is_some());
}

#[test]
fn while_it_works_the_button_stops_it() {
    let (mut h, seen, _) = harness(|a| a.set_busy(true));
    click(&mut h, "Detener");
    assert_eq!(taken(&seen), [Outcome::Stop]);
}

#[test]
fn the_buttons_at_the_top_say_what_they_do() {
    let (mut h, seen, _) = harness(|a| a.set_who("Claude · modelo"));
    click(&mut h, "Conversación nueva");
    click(&mut h, "Ajustes del asistente");
    click(&mut h, "Cerrar el asistente");
    assert_eq!(
        taken(&seen),
        [Outcome::NewChat, Outcome::Prefs, Outcome::Close]
    );
}

#[test]
fn a_question_has_allow_ready_and_leaves_one_line_once_answered() {
    let (mut h, seen, _) = harness(|a| {
        a.focus_input();
        a.ask("¿Abrir ejemplo.com?", "https://ejemplo.com/", true);
    });
    assert!(h.query_by_label("https://ejemplo.com/").is_some());
    press(&mut h, Key::Enter);
    assert_eq!(taken(&seen), [Outcome::Answer(Answer::Yes)]);
    assert!(h.query_by_label("Permitir").is_none());
    assert!(h.query_by_label("Denegar").is_none());
    assert!(h.query_by_label("Permitido · Abrir ejemplo.com").is_some());
    // With the buttons gone, what is written goes to the line.
    write(&mut h, "gracias");
    press(&mut h, Key::Enter);
    assert_eq!(taken(&seen), [Outcome::Submit("gracias".to_owned())]);
}

#[test]
fn a_question_can_be_denied_or_allowed_for_the_whole_conversation() {
    let (mut h, seen, assistant) = harness(|a| a.ask("¿Leer?", "", true));
    click(&mut h, "Denegar");
    assistant.borrow_mut().ask("¿Pulsar?", "", true);
    h.run_steps(3);
    click(&mut h, "Permitirlo en toda esta conversación");
    assert_eq!(
        taken(&seen),
        [Outcome::Answer(Answer::No), Outcome::Answer(Answer::Always)]
    );
    assert!(h.query_by_label("Denegado · Leer").is_some());
    assert!(h
        .query_by_label("Permitido para esta conversación · Pulsar")
        .is_some());
}

#[test]
fn a_question_that_is_called_off_reads_as_denied() {
    let (mut h, _, assistant) = harness(|a| a.ask("¿Cerrar?", "", false));
    assert!(h
        .query_by_label("Permitirlo en toda esta conversación")
        .is_none());
    assistant.borrow_mut().cancel_question();
    h.run_steps(3);
    assert!(h.query_by_label("Permitir").is_none());
    assert!(h.query_by_label("Denegado · Cerrar").is_some());
}

#[test]
fn a_link_in_an_answer_is_followed_when_pressed() {
    let (mut h, seen, _) =
        harness(|a| a.add_assistant(spans("Mira [la guía](https://ejemplo.com/guia).")));
    click(&mut h, "la guía");
    assert_eq!(
        taken(&seen),
        [Outcome::Link("https://ejemplo.com/guia".to_owned())]
    );
}

#[test]
fn a_long_conversation_shows_its_end() {
    let (h, _, _) = harness(|a| {
        for n in 0..80 {
            a.add_note(&format!("nota {n}"));
        }
    });
    let last = h.get_by_label("nota 79").rect();
    let first = h.get_by_label("nota 0").rect();
    assert!(last.bottom() < 1400.0 - COMPOSE, "{last:?}");
    assert!(first.top() < 0.0, "{first:?}");
}

fn in_settings(settings: AiSettings) -> (Harness<'static>, Seen, Rc<RefCell<Assistant>>) {
    harness(|a| {
        a.settings.sync(&settings, false, "");
        a.show_settings(true);
    })
}

fn change(key: &'static str, value: &str) -> Outcome {
    Outcome::Settings(Set::Change(key, value.to_owned()))
}

#[test]
fn a_switch_asks_for_the_other_value() {
    let settings = AiSettings {
        read: true,
        open: brujula_core::ai::Autonomy::Ask,
        ..AiSettings::default()
    };
    let (mut h, seen, assistant) = in_settings(settings.clone());
    click(&mut h, "Ver tus pestañas y leer páginas");
    click(&mut h, "Abrir pestañas sin preguntar");
    click(&mut h, "Que la IA gestione el buscador");
    let search = if settings.search { "0" } else { "1" };
    assert_eq!(
        taken(&seen),
        [
            change("read", "0"),
            change("open", "auto"),
            change("search", search)
        ]
    );
    // Without reading, there is nothing to ask before reading.
    let question = "Preguntar antes de leer un sitio";
    assert!(h.query_by_label(question).is_some());
    let off = AiSettings {
        read: false,
        ..settings
    };
    assistant.borrow_mut().settings.sync(&off, false, "");
    h.run_steps(3);
    assert!(h.query_by_label(question).is_none());
}

#[test]
fn the_model_is_kept_on_enter_only_if_it_changed() {
    let (mut h, seen, assistant) = in_settings(AiSettings::default());
    click(&mut h, "Modelo");
    press(&mut h, Key::Enter);
    assert!(taken(&seen).is_empty());
    click(&mut h, "Modelo");
    write(&mut h, "  otro-modelo ");
    // A status that arrives meanwhile does not undo what is being typed.
    assistant
        .borrow_mut()
        .settings
        .sync(&AiSettings::default(), false, "probando");
    h.run_steps(3);
    press(&mut h, Key::Enter);
    assert_eq!(taken(&seen), [change("model", "otro-modelo")]);
    assert!(h.query_by_label("probando").is_some());
}

#[test]
fn another_provider_is_chosen_from_the_list() {
    let settings = AiSettings {
        provider: Provider::OpenAi,
        ..AiSettings::default()
    };
    let (mut h, seen, _) = in_settings(settings);
    let ollama = Provider::Ollama.label();
    assert!(h.query_by_label(ollama).is_none());
    click(&mut h, "Quién responde: ChatGPT");
    click(&mut h, ollama);
    assert_eq!(taken(&seen), [change("provider", "ollama")]);
    assert!(h.query_by_label(ollama).is_none(), "the list closed");
    click(&mut h, "Quién responde: ChatGPT");
    press(&mut h, Key::Escape);
    assert!(h.query_by_label(ollama).is_none());
    assert!(taken(&seen).is_empty());
}

#[test]
fn the_key_and_the_address_show_only_where_they_apply() {
    let ollama = AiSettings {
        provider: Provider::Ollama,
        ..AiSettings::default()
    };
    let (mut h, seen, assistant) = in_settings(ollama);
    assert!(h.query_by_label("Dirección del servidor").is_some());
    assert!(h.query_by_label("Poner la clave").is_none());
    let claude = AiSettings {
        provider: Provider::Anthropic,
        ..AiSettings::default()
    };
    assistant.borrow_mut().settings.sync(&claude, true, "");
    h.run_steps(3);
    assert!(h.query_by_label("Dirección del servidor").is_none());
    click(&mut h, "Cambiar");
    click(&mut h, "Quitar");
    click(&mut h, "Probar la conexión");
    assert_eq!(
        taken(&seen),
        [
            change("key.set", ""),
            change("key.clear", ""),
            change("test", "")
        ]
    );
}

#[test]
fn a_site_is_excluded_and_taken_off_the_list() {
    let settings = AiSettings {
        blocked: vec!["banco.com".to_owned()],
        ..AiSettings::default()
    };
    let (mut h, seen, _) = in_settings(settings);
    click(&mut h, "Sitio que excluir");
    write(&mut h, "salud.es");
    press(&mut h, Key::Enter);
    click(&mut h, "Quitar de la lista");
    click(&mut h, "Apagar el asistente");
    click(&mut h, "Todos los ajustes");
    click(&mut h, "Volver a la conversación");
    assert_eq!(
        taken(&seen),
        [
            change("blocked.add", "salud.es"),
            change("blocked.remove", "banco.com"),
            change("enabled", "0"),
            Outcome::Settings(Set::All),
            Outcome::Settings(Set::Back),
        ]
    );
}

#[test]
fn a_task_can_be_run_stopped_and_deleted() {
    let task = Task {
        id: 7,
        name: "Ágora".to_owned(),
        hosts: vec!["agora.example".to_owned()],
        enabled: true,
        last_result: "Sin novedades".to_owned(),
        ..Task::default()
    };
    let (mut h, seen, assistant) = in_settings(AiSettings::default());
    assistant.borrow_mut().settings.sync_tasks(vec![TaskCard {
        task,
        when: "24/12 09:00".to_owned(),
    }]);
    h.run_steps(3);
    assert!(h.query_by_label("24/12 09:00: Sin novedades").is_some());
    click(&mut h, "Activada: Ágora");
    click(&mut h, "Ejecutar ahora");
    click(&mut h, "Borrar la tarea");
    let acts = [TaskAct::Enable(false), TaskAct::Run, TaskAct::Delete];
    assert_eq!(
        taken(&seen),
        acts.map(|act| Outcome::Settings(Set::Task(7, act)))
    );
}

#[test]
fn left_alone_it_stops_asking_for_frames() {
    let (mut h, _, assistant) = harness(|a| {
        a.focus_input();
        a.set_sees("Puede ver tus pestañas.");
        a.add_user("hola");
    });
    let delay = |h: &Harness<'_>| h.output().viewport_output[&egui::ViewportId::ROOT].repaint_delay;
    h.run_steps(80);
    assert_eq!(delay(&h), std::time::Duration::MAX, "the conversation");
    let mut a = assistant.borrow_mut();
    a.settings.sync(&AiSettings::default(), false, "");
    a.show_settings(true);
    drop(a);
    h.run_steps(80);
    assert_eq!(delay(&h), std::time::Duration::MAX, "the settings");
}
