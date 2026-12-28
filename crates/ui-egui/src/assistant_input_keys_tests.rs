//! Keys typed in the AI Assistant's message box stay in the box.
//!
//! Typed into the box, a key must not reach the sheet: Delete and Backspace clear the selected cells there, and a
//! letter starts typing into the active cell. Each test opens the pane, clicks in the box with the mouse and types as
//! a keyboard does (a key press, then its text), then reads back the box and the sheet.

use egui::accesskit::Role;
use egui::{Event, Key, Modifiers};
use egui_kittest::kittest::{NodeT, Queryable};
use serde_json::json;

use crate::SheetApp;

type H = egui_kittest::Harness<'static, SheetApp>;

/// A workbook with `Giữ nguyên` in A1, A1 selected, the assistant pane open.
fn harness() -> H {
    let mut session = gridcraft_engine::Session::new();
    session.new_workbook();
    session.execute("cell.set", json!({"cell": "A1", "input": "Giữ nguyên"})).unwrap();
    let mut app = SheetApp::new(session, crate::Services::default());
    app.use_prepared_fonts();
    app.grid.pane = Some("claude".to_string());
    let mut h = egui_kittest::Harness::builder()
        .with_size(egui::vec2(1200.0, 800.0))
        .with_context_setup(|ctx| {
            crate::framework::install_headless(ctx);
            ctx.set_fonts(crate::theme::pinned_font_definitions());
            crate::theme::apply(ctx, false);
        })
        .renderer(egui_kittest::LazyRenderer::Uninitialized { textures_delta: Default::default(), builder: None })
        .build_ui_state(
            |ui, app: &mut SheetApp| {
                app.logic(ui.ctx());
                app.ui(ui);
            },
            app,
        );
    h.run_steps(4);
    h
}

fn a1(h: &mut H) -> String {
    h.state_mut().run("cell.get", json!({"cell": "A1"})).unwrap()["text"].as_str().unwrap_or_default().to_string()
}

/// A mouse click in the box, as a person makes it.
fn click_the_box(h: &mut H) {
    let rect =
        h.query_all_by_role(Role::MultilineTextInput).next().expect("the assistant's message box").accesskit_node().raw_bounds().expect("bounds");
    let at = egui::pos2(((rect.x0 + rect.x1) / 2.0) as f32, ((rect.y0 + rect.y1) / 2.0) as f32);
    h.hover_at(at);
    h.run_steps(1);
    h.event(Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
    h.run_steps(1);
    h.event(Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE });
    h.run_steps(2);
}

/// One key as a keyboard sends it: the press, the text it types (if any), the release.
fn type_key(h: &mut H, key: Key, text: Option<&str>) {
    h.event(Event::Key { key, physical_key: Some(key), pressed: true, repeat: false, modifiers: Modifiers::NONE });
    if let Some(text) = text {
        h.event(Event::Text(text.into()));
    }
    h.run_steps(1);
    h.event(Event::Key { key, physical_key: Some(key), pressed: false, repeat: false, modifiers: Modifiers::NONE });
    h.run_steps(1);
}

fn type_text(h: &mut H, text: &str) {
    for c in text.chars() {
        let key = Key::from_name(&c.to_ascii_uppercase().to_string()).unwrap_or(Key::Space);
        type_key(h, key, Some(&c.to_string()));
    }
}

#[test]
fn letters_typed_in_the_box_go_in_the_box_not_the_cell() {
    let mut h = harness();
    click_the_box(&mut h);
    type_text(&mut h, "tong cot b");
    assert_eq!(h.state().assistant.input, "tong cot b", "every letter went into the box");
    assert!(h.state().editor.is_none(), "no cell started editing");
    assert_eq!(a1(&mut h), "Giữ nguyên", "A1 is unchanged");
}

#[test]
fn backspace_and_delete_in_the_box_edit_the_text_not_the_cells() {
    let mut h = harness();
    click_the_box(&mut h);
    type_text(&mut h, "abc");
    type_key(&mut h, Key::Backspace, None);
    type_key(&mut h, Key::ArrowLeft, None);
    type_key(&mut h, Key::Delete, None);
    assert_eq!(h.state().assistant.input, "a", "Backspace and Delete edited the box");
    assert_eq!(a1(&mut h), "Giữ nguyên", "A1 was not cleared");
}
