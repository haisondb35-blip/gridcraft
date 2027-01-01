use crate::controls::EditorUi as _;
use gridcraft_engine::cf::CfCache;

use super::{
    Align2, Backstage, Icon, Json, Language, Outcome, PageRange, PreviewKey, PrintScope, Rect, Sense, SheetApp, Stroke, StrokeKind, Tokens, Ui, dim,
    json, pos2, square_button, theme, vec2,
};

/// Builds the print scope, page range and fit-to-page parameters, caches `file.printPreview` per document revision/options, and draws page thumbnails with navigation plus the print settings and Print action.
pub(super) fn print(app: &mut SheetApp, ui: &mut Ui, bs: &mut Backstage, out: &mut Outcome) {
    let t = Tokens::get(ui.ctx());
    let lang = app.ui.language;
    let Some((uid, revision)) = app.session.active().map(|d| (d.uid, d.revision)) else {
        dim(ui, lang.tr("No workbook is open."));
        return;
    };
    let mut params = json!({"sheets": if bs.print_scope == PrintScope::EntireWorkbook { "all" } else { "active" }});
    // The selection is not part of the document revision, so it goes in the preview's key.
    let mut selection = String::new();
    if bs.print_scope == PrintScope::Selection
        && let Some(d) = app.session.active()
    {
        selection = d.selection.a1();
        params["range"] = json!(selection);
    }
    if bs.fit_to_page {
        params["fitToPage"] = json!(true);
    }
    app.print_pages.apply(&mut params);
    let key = PreviewKey { document: uid, revision, scope: bs.print_scope, selection, fit_to_page: bs.fit_to_page, pages: app.print_pages };
    if bs.preview.as_ref().is_none_or(|(k, _)| *k != key) {
        if bs.preview.as_ref().is_some_and(|(k, _)| k.pages != key.pages) {
            bs.preview_page = 0;
        }
        // A range that starts after the last page is an error: nothing to print.
        let preview = app.session.run("file.printPreview", params.clone()).unwrap_or(Json::Null);
        bs.preview = Some((key, preview));
    }
    let preview = bs.preview.as_ref().map(|(_, p)| p);
    let pages: Vec<Json> = preview.and_then(|p| p.get("pageList")).and_then(Json::as_array).cloned().unwrap_or_default();
    // The whole job's page count: a page range previews only its pages, under their numbers in the job.
    let total = preview.and_then(|p| p.get("total")).and_then(Json::as_u64).unwrap_or(pages.len() as u64);
    ui.horizontal_top(|ui| {
        ui.vertical(|ui| {
            ui.set_width(340.0);
            if let Some(discover) = &app.services.printers {
                crate::printing::show(&mut app.printing, ui, discover, |label| lang.tr(label).to_owned());
            }
            let can_print = (app.services.print_native.is_none() || app.printing.ready()) && !pages.is_empty();
            if ui.add_enabled_ui(can_print, |ui| square_button(ui, Icon::Print, lang.tr("Print"))).inner.clicked()
                && app.commit_edit(0, 0, false, false)
            {
                app.print_now(params.clone());
                out.close = app.services.print_native.is_none();
            }
            ui.add_space(16.0);
            crate::controls::Picker::new("backstage_print_scope")
                .width(230.0)
                .selected_text(lang.tr(bs.print_scope.label()))
                .show_ui(ui, |ui| {
                    for scope in PrintScope::ALL {
                        if ui.choice(bs.print_scope == scope, lang.tr(scope.label())).clicked() {
                            bs.print_scope = scope;
                            bs.preview_page = 0;
                        }
                    }
                })
                .response
                .accessible_name(lang.tr("Print What"));
            ui.add_space(8.0);
            // Pages … to …, counted over what the scope prints; empty fields print every page.
            ui.horizontal(|ui| {
                if let Some(range) = page_range_fields(ui, lang, "backstage_print_pages", &mut bs.print_drafts, app.print_pages) {
                    // Set through `ui.printSettings`, as a control client sets them. It refuses changes
                    // only while a job is being handed to the printer; a field left then shows the kept range.
                    let _ = app.run("ui.printSettings", json!({"from": range.from, "to": range.to}));
                    ui.ctx().request_repaint();
                }
            });
            ui.add_space(8.0);
            if ui.check(&mut bs.fit_to_page, lang.tr("Fit Sheet on One Page")).changed() {
                bs.preview_page = 0;
            }
            ui.add_space(8.0);
            page_settings(app, ui, bs);
            ui.add_space(8.0);
            if ui.link_action(lang.tr("Page Setup…")).clicked() {
                app.open_dialog("pageSetup", json!({}));
            }
        });
        ui.add_space(24.0);
        ui.vertical(|ui| {
            if pages.is_empty() {
                dim(ui, lang.tr("Nothing to print."));
                return;
            }
            let last = pages.len().saturating_sub(1);
            bs.preview_page = bs.preview_page.min(last);
            let Some(page) = pages.get(bs.preview_page) else { return };
            // Paper proportions from the preview (points); hostile sizes fall back to Letter.
            let w = page.get("width").and_then(Json::as_f64).filter(|w| w.is_finite() && *w > 1.0).unwrap_or(612.0) as f32;
            let h = page.get("height").and_then(Json::as_f64).filter(|h| h.is_finite() && *h > 1.0).unwrap_or(792.0) as f32;
            let scale = (520.0 / h).min(440.0 / w);
            let (rect, _) = ui.allocate_exact_size(vec2(w * scale, h * scale), Sense::hover());
            let p = ui.painter();
            p.rect_filled(rect.translate(vec2(2.0, 3.0)), 2.0, t.shadow);
            p.rect_filled(rect, 2.0, t.grid_bg);
            p.rect_stroke(rect, 2.0, Stroke::new(1.0, t.ribbon_border), StrokeKind::Inside);
            if let Some(d) = app.session.active() {
                paint_page(p, rect, w, page, &d.wb, &t);
            }
            if bs.show_margins {
                margin_guides(app, ui, bs, rect, w, page, &t);
            }
            let sheet = page.get("sheet").and_then(Json::as_str).unwrap_or("");
            let range = page.get("range").and_then(Json::as_str).unwrap_or("");
            ui.add_space(4.0);
            dim(ui, &format!("{sheet} · {range}"));
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.add_enabled(bs.preview_page > 0, crate::controls::Action::new("◀")).on_hover_text(lang.tr("Previous page")).clicked() {
                    bs.preview_page = bs.preview_page.saturating_sub(1);
                }
                // The page's own number in the job, as its header and footer print it.
                let number = page.get("page").and_then(Json::as_u64).unwrap_or(bs.preview_page as u64 + 1);
                let text = lang.tr("Page {page} of {pages}").replace("{page}", &number.to_string()).replace("{pages}", &total.to_string());
                ui.caption(text);
                if ui.add_enabled(bs.preview_page < last, crate::controls::Action::new("▶")).on_hover_text(lang.tr("Next page")).clicked() {
                    bs.preview_page = (bs.preview_page + 1).min(last);
                }
            });
        });
    });
}

/// Margin presets: (label, `pageLayout.margins` preset, left, right, top, bottom, header, footer in inches).
const MARGIN_PRESETS: [(&str, &str, [f32; 6]); 3] = [
    ("Normal Margins", "normal", [0.7, 0.7, 0.75, 0.75, 0.3, 0.3]),
    ("Wide Margins", "wide", [1.0, 1.0, 1.0, 1.0, 0.5, 0.5]),
    ("Narrow Margins", "narrow", [0.25, 0.25, 0.75, 0.75, 0.3, 0.3]),
];

/// The active sheet's orientation, paper size and margins, changed here through their Page
/// Layout commands (so the preview follows), with Show Margins for dragging them on the preview.
fn page_settings(app: &mut SheetApp, ui: &mut Ui, bs: &mut Backstage) {
    use gridcraft_engine::model::Orientation;
    let lang = app.ui.language;
    let Some((orientation, paper, margins)) =
        app.session.active().and_then(|d| d.wb.active()).map(|s| (s.print.orientation, s.print.paper.clone(), s.print.margins))
    else {
        return;
    };
    let orientations = [(Orientation::Portrait, "portrait", "Portrait Orientation"), (Orientation::Landscape, "landscape", "Landscape Orientation")];
    let mut picked = orientation;
    let shown = orientations.iter().find(|(o, ..)| *o == orientation).map_or("Portrait Orientation", |(.., label)| *label);
    egui::ComboBox::from_id_salt("backstage_print_orientation")
        .width(230.0)
        .selected_text(lang.tr(shown))
        .show_ui(ui, |ui| {
            for (o, _, label) in orientations {
                ui.selectable_value(&mut picked, o, lang.tr(label));
            }
        })
        .response
        .accessible_name(lang.tr("Orientation"));
    if picked != orientation
        && let Some((_, key, _)) = orientations.iter().find(|(o, ..)| *o == picked)
    {
        app.run_or_alert("pageLayout.orientation", json!({"orientation": key}));
    }
    ui.add_space(8.0);
    let mut chosen: Option<&str> = None;
    egui::ComboBox::from_id_salt("backstage_print_paper")
        .width(230.0)
        .selected_text(&paper)
        .show_ui(ui, |ui| {
            for (name, ..) in gridcraft_engine::model::paper::PAPERS {
                if ui.selectable_label(name.eq_ignore_ascii_case(&paper), name).clicked() {
                    chosen = Some(name);
                }
            }
        })
        .response
        .accessible_name(lang.tr("Paper Size"));
    if let Some(name) = chosen.filter(|name| !name.eq_ignore_ascii_case(&paper)) {
        app.run_or_alert("pageLayout.size", json!({"paper": name}));
    }
    ui.add_space(8.0);
    let same = |a: &[f32; 6], b: &[f32; 6]| a.iter().zip(b).all(|(x, y)| (x - y).abs() < 0.005);
    let current = MARGIN_PRESETS.iter().find(|(_, _, m)| same(m, &margins)).map_or("Custom Margins", |(label, ..)| *label);
    let mut action: Option<Option<&str>> = None;
    egui::ComboBox::from_id_salt("backstage_print_margins")
        .width(230.0)
        .selected_text(lang.tr(current))
        .show_ui(ui, |ui| {
            for (label, preset, _) in MARGIN_PRESETS {
                if ui.selectable_label(current == label, lang.tr(label)).clicked() {
                    action = Some(Some(preset));
                }
            }
            if ui.selectable_label(false, lang.tr("Custom Margins…")).clicked() {
                action = Some(None);
            }
        })
        .response
        .accessible_name(lang.tr("Margins"));
    match action {
        Some(Some(preset)) => app.run_or_alert("pageLayout.margins", json!({"preset": preset})),
        Some(None) => app.open_dialog("pageSetup", json!({})),
        None => {}
    }
    ui.add_space(8.0);
    ui.checkbox(&mut bs.show_margins, lang.tr("Show Margins")).on_hover_text(lang.tr("Show the margins on the preview; drag one to move it."));
}

/// The margin, header and footer lines over the previewed page, which a drag moves (the active
/// sheet's pages only, as the Margins command changes the active sheet). The drag shows its
/// distance from the paper's edge and applies on release, in one undo step.
fn margin_guides(app: &mut SheetApp, ui: &mut Ui, bs: &mut Backstage, rect: Rect, paper_w: f32, page: &Json, t: &Tokens) {
    let lang = app.ui.language;
    let Some(d) = app.session.active() else { return };
    let page_sheet = page.get("sheet").and_then(Json::as_str).and_then(|name| d.wb.sheet_index(name));
    let editable = page_sheet == Some(d.wb.active_sheet());
    let Some(sh) = page_sheet.and_then(|i| d.wb.sheet(i)) else { return };
    let mut margins = sh.print.margins;
    if let Some((i, inches)) = bs.margin_drag
        && let Some(m) = margins.get_mut(i)
    {
        *m = inches;
    }
    let per_inch = rect.width() / paper_w * 72.0;
    if !(per_inch.is_finite() && per_inch > 0.0) {
        return;
    }
    let inches = |i: usize| margins.get(i).copied().filter(|m| m.is_finite()).unwrap_or(0.0).max(0.0);
    // (index, key, name, vertical line, distance measured from the far edge)
    let guides = [
        (0, "left", "Left margin", true, false),
        (1, "right", "Right margin", true, true),
        (2, "top", "Top margin", false, false),
        (3, "bottom", "Bottom margin", false, true),
        (4, "header", "Header margin", false, false),
        (5, "footer", "Footer margin", false, true),
    ];
    let line_at = |i: usize, vertical: bool, far: bool| {
        let d = inches(i) * per_inch;
        match (vertical, far) {
            (true, false) => rect.left() + d,
            (true, true) => rect.right() - d,
            (false, false) => rect.top() + d,
            (false, true) => rect.bottom() - d,
        }
    };
    let p = ui.painter().with_clip_rect(rect);
    for (i, key, name, vertical, far) in guides {
        let at = line_at(i, vertical, far);
        let header_line = i >= 4;
        let colour = if header_line { t.text_dim } else { t.accent };
        let (a, b) = if vertical { (pos2(at, rect.top()), pos2(at, rect.bottom())) } else { (pos2(rect.left(), at), pos2(rect.right(), at)) };
        p.line_segment([a, b], Stroke::new(1.0, colour));
        if !editable {
            continue;
        }
        let grip = if vertical {
            Rect::from_min_max(pos2(at - 4.0, rect.top()), pos2(at + 4.0, rect.bottom()))
        } else {
            Rect::from_min_max(pos2(rect.left(), at - 4.0), pos2(rect.right(), at + 4.0))
        };
        let response = ui.interact(grip, ui.scope_id().with(("print_margin", i)), Sense::drag());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Slider, true, lang.tr(name)));
        if response.hovered() || response.dragged() {
            ui.ctx().set_cursor_icon(if vertical { egui::CursorIcon::ResizeHorizontal } else { egui::CursorIcon::ResizeVertical });
        }
        if response.dragged()
            && let Some(pointer) = response.interact_pointer_pos()
        {
            let along = if vertical { pointer.x } else { pointer.y };
            let edge = match (vertical, far) {
                (true, false) => along - rect.left(),
                (true, true) => rect.right() - along,
                (false, false) => along - rect.top(),
                (false, true) => rect.bottom() - along,
            };
            // At most half the paper across the line, so the opposite margins can't cross.
            let span = if vertical { rect.width() } else { rect.height() } / per_inch;
            let value = (edge / per_inch).clamp(0.0, span / 2.0);
            bs.margin_drag = Some((i, (value * 100.0).round() / 100.0));
        }
        if response.dragged() || response.hovered() {
            let value = inches(i);
            response.clone().on_hover_text(format!("{}: {value:.2}\" ({:.2} cm)", lang.tr(name), value * 2.54));
        }
        if response.drag_stopped()
            && let Some((dragged, value)) = bs.margin_drag.take()
            && dragged == i
        {
            app.run_or_alert("pageLayout.margins", json!({ key: value }));
            return;
        }
    }
}

/// Pages [from] to [to]: a page range as two small number fields, in a horizontal layout. Empty
/// fields mean the first and the last page. `drafts` hold the text as typed (a field that isn't
/// being edited shows `range`); returns the new range when a field changed it.
pub(super) fn page_range_fields(ui: &mut Ui, lang: Language, id: &str, drafts: &mut [String; 2], range: PageRange) -> Option<PageRange> {
    let mut next = range;
    for (i, (label, bound)) in [("Pages", &mut next.from), ("Print pages|to", &mut next.to)].into_iter().enumerate() {
        let Some(draft) = drafts.get_mut(i) else { continue };
        let label = ui.caption(lang.tr(label));
        let field = ui.make_persistent_id((id, i));
        if !ui.ctx().memory(|m| m.has_focus(field)) {
            *draft = bound.map(|page| page.to_string()).unwrap_or_default();
        }
        let edit = egui::TextEdit::singleline(draft).id(field).desired_width(44.0).char_limit(5);
        if ui.add(edit).labelled_by(label.id).changed() {
            draft.retain(|c| c.is_ascii_digit());
            // 0 is no page: like an empty field, it prints from the first or to the last page.
            *bound = draft.parse::<u32>().ok().filter(|page| *page >= 1);
        }
    }
    (next != range).then_some(next)
}

/// Most rows and columns one preview page draws (a page holds far fewer at any readable scale).
const PREVIEW_ROWS: u32 = 200;

const PREVIEW_COLS: u32 = 60;

/// Draws one printed page in miniature: the cells' displayed text at the page's print scale,
/// inside the sheet's margins. `paper_w` is the page width in points.
fn paint_page(p: &egui::Painter, rect: Rect, paper_w: f32, page: &Json, wb: &gridcraft_engine::model::Workbook, t: &Tokens) {
    let Some(range) = page.get("range").and_then(Json::as_str).and_then(gridcraft_engine::core::RangeRef::parse) else { return };
    let Some(sheet_index) = page.get("sheet").and_then(Json::as_str).and_then(|name| wb.sheet_index(name)) else { return };
    let Some(sh) = wb.sheet(sheet_index) else { return };
    let mut cf = CfCache::new();
    // Preview pixels per point, and per sheet pixel (sheet geometry is 96 dpi: 0.75 pt per pixel).
    let per_pt = rect.width() / paper_w;
    let print_scale =
        page.get("scale").and_then(Json::as_f64).filter(|s| s.is_finite() && *s > 0.0).map_or(1.0, |s| (s / 100.0) as f32).clamp(0.1, 4.0);
    let per_px = per_pt * 0.75 * print_scale;
    let margin =
        |i: usize, default: f32| sh.print.margins.get(i).copied().filter(|m| m.is_finite()).unwrap_or(default).clamp(0.0, 3.0) * 72.0 * per_pt;
    let body = Rect::from_min_max(
        pos2(rect.left() + margin(0, 0.7), rect.top() + margin(2, 0.75)),
        pos2(rect.right() - margin(1, 0.7), rect.bottom() - margin(3, 0.75)),
    );
    if !body.is_positive() {
        return;
    }
    let font = theme::ui_font((11.0 * per_pt * print_scale).clamp(3.0, 14.0));
    let last_row = range.end.row.min(range.start.row.saturating_add(PREVIEW_ROWS));
    let last_col = range.end.col.min(range.start.col.saturating_add(PREVIEW_COLS));
    let mut y = body.top();
    for row in range.start.row..=last_row {
        let h = sh.row_height(row) * per_px;
        if h <= 0.0 {
            continue;
        }
        if y >= body.bottom() {
            break;
        }
        let mut x = body.left();
        for col in range.start.col..=last_col {
            let w = sh.col_width(col) * per_px;
            if w <= 0.0 {
                continue;
            }
            if x >= body.right() {
                break;
            }
            let cell = gridcraft_engine::core::CellRef::new(row, col);
            let value = sh.value(cell);
            let text = gridcraft_engine::cmd::print::cell_print_text_override(wb, sh, cell, &value)
                .unwrap_or_else(|| gridcraft_engine::display::cell_text(wb, sh, cell));
            let checkbox = match &value {
                gridcraft_engine::core::Value::Bool(on) => Some(*on),
                gridcraft_engine::core::Value::Empty => Some(false),
                _ => None,
            };
            if let Some(on) = checkbox
                && !text.starts_with('=')
                && crate::grid::has_checkbox_format(wb, sheet_index, sh, cell, &mut cf)
            {
                let cell_rect = Rect::from_min_size(pos2(x, y), vec2(w, h));
                let size = (13.2 * per_px).min(w).min(h);
                crate::grid::paint_checkbox(&p.with_clip_rect(cell_rect.intersect(body)), cell_rect, size, on);
            } else if !text.is_empty() {
                let numeric = value.as_f64().is_some();
                // Text runs on over empty neighbours, as on the sheet; numbers stay in their cell.
                let mut span = w;
                if !numeric {
                    let mut next = col.saturating_add(1);
                    while next <= last_col && x + span < body.right() {
                        let neighbour = gridcraft_engine::core::CellRef::new(row, next);
                        let next_width = sh.col_width(next);
                        if !sh.value(neighbour).is_empty()
                            || (next_width > 0.0 && crate::grid::has_checkbox_format(wb, sheet_index, sh, neighbour, &mut cf))
                        {
                            break;
                        }
                        span += next_width * per_px;
                        next = next.saturating_add(1);
                    }
                }
                let clip = Rect::from_min_size(pos2(x, y), vec2(span, h)).intersect(body);
                let (anchor, at) =
                    if numeric { (Align2::RIGHT_CENTER, pos2(x + w - 1.0, y + h / 2.0)) } else { (Align2::LEFT_CENTER, pos2(x + 1.0, y + h / 2.0)) };
                p.with_clip_rect(clip).text(at, anchor, text, font.clone(), t.cell_text);
            }
            x += w;
        }
        y += h;
    }
}
