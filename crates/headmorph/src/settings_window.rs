//! Unified HeadMorph settings window: output, models and output volume.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Once;
use std::sync::mpsc::Sender;
use std::time::Duration;

use gtk::prelude::*;
use gtk::{
    Adjustment, Box as GtkBox, Button, CssProvider, DropDown, GestureClick, Label, ListBox,
    Orientation, Overlay, PropertyExpression, Scale, ScrolledWindow, SearchEntry, Separator,
    StringList, StringObject, Window,
};
use gtk4 as gtk;

use profile::FIR_TAPS_OPTIONS;

use crate::config::AppConfig;
use crate::error::{AppError, AppResult};
use crate::i18n::{Language, fill, tr};
use crate::state::AppState;

/// Events sent from GTK callbacks to the tray main loop.
#[derive(Debug, Clone, PartialEq)]
pub enum SettingsEvent {
    /// The user picked another physical output (exact cpal device id).
    OutputSelected(String),
    /// The volume slider moved to a percentage (0..=100).
    VolumeChanged(f32),
    /// The user picked another source headphone model.
    SourceSelected(String),
    /// The user picked another target sound model.
    TargetSelected(String),
    /// The user picked another FIR length (2048, 4096 or 8192 taps).
    TapsChanged(usize),
    /// The user picked another interface language.
    LanguageChanged(Language),
}

fn install_style() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let Some(display) = gtk::gdk::Display::default() else {
            return;
        };
        let provider = CssProvider::new();
        provider.load_from_data(
            ".legend-body {\
                border: 1px solid alpha(currentColor, 0.18);\
                border-top: none;\
                border-radius: 0 0 6px 6px;\
                padding: 8px 6px 6px 6px;\
            }\
            .legend-line {\
                min-height: 1px;\
                background-color: alpha(currentColor, 0.18);\
            }\
            .legend-title {\
                font-weight: bold;\
            }",
        );
        gtk::style_context_add_provider_for_display(
            &display,
            &provider,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
    });
}

/// A fieldset-like block: the title interrupts the top border line.
fn legend_block(title: &str, child: &impl IsA<gtk::Widget>) -> (Overlay, Label) {
    let body = GtkBox::new(Orientation::Vertical, 0);
    body.add_css_class("legend-body");
    body.set_margin_top(9);
    body.append(child);

    let left_line = GtkBox::new(Orientation::Horizontal, 0);
    left_line.add_css_class("legend-line");
    left_line.set_size_request(14, 1);
    left_line.set_valign(gtk::Align::Center);

    let title_label = Label::new(Some(title));
    title_label.add_css_class("legend-title");
    title_label.set_valign(gtk::Align::Center);

    let right_line = GtkBox::new(Orientation::Horizontal, 0);
    right_line.add_css_class("legend-line");
    right_line.set_hexpand(true);
    right_line.set_valign(gtk::Align::Center);

    let header = GtkBox::new(Orientation::Horizontal, 8);
    header.set_hexpand(true);
    header.set_halign(gtk::Align::Fill);
    header.set_valign(gtk::Align::Start);
    header.append(&left_line);
    header.append(&title_label);
    header.append(&right_line);

    let overlay = Overlay::new();
    overlay.set_child(Some(&body));
    overlay.add_overlay(&header);
    (overlay, title_label)
}

#[derive(Clone, Copy)]
enum ModelKind {
    Source,
    Target,
}

fn string_expression() -> PropertyExpression {
    PropertyExpression::new(
        StringObject::static_type(),
        None::<gtk::Expression>,
        "string",
    )
}

fn make_dropdown() -> DropDown {
    DropDown::new(Some(StringList::new(&[])), Some(string_expression()))
}

fn selected_position(items: &[String], current: &str) -> Option<usize> {
    items.iter().position(|name| name == current)
}

fn taps_labels(language: Language) -> Vec<String> {
    let text = tr(language);
    FIR_TAPS_OPTIONS
        .iter()
        .map(|&taps| {
            if taps == profile::FIR_TAPS {
                format!("{taps}{}", text.taps_default_suffix)
            } else {
                taps.to_string()
            }
        })
        .collect()
}

fn taps_index(taps: usize) -> Option<usize> {
    FIR_TAPS_OPTIONS.iter().position(|&option| option == taps)
}

fn language_names() -> Vec<String> {
    Language::ALL
        .iter()
        .map(|language| language.native_name().to_string())
        .collect()
}

fn set_dropdown_strings(dropdown: &DropDown, items: &[String], selected: Option<usize>) {
    let refs: Vec<&str> = items.iter().map(String::as_str).collect();
    let list = StringList::new(&refs);
    dropdown.set_model(Some(&list));
    if items.is_empty() {
        dropdown.set_sensitive(false);
        return;
    }
    dropdown.set_sensitive(true);
    // When the current value is hidden by the search filter, leave the
    // dropdown unselected. Selecting the first filtered item as a default
    // would make the row look chosen while clicking it changes nothing:
    // its selected index is already 0 and no selected-notify is emitted.
    let position = selected.map_or(u32::MAX, |index| index.min(items.len() - 1) as u32);
    dropdown.set_selected(position);
}

#[derive(Clone)]
struct ModelPicker {
    container: GtkBox,
    content: GtkBox,
    current_label: Label,
    search: SearchEntry,
    list: ListBox,
    scroll: ScrolledWindow,
    toggle: Button,
    language: Rc<Cell<Language>>,
    relayout: Rc<dyn Fn()>,
    all: Rc<RefCell<Vec<String>>>,
    filtered: Rc<RefCell<Vec<String>>>,
    current: Rc<RefCell<String>>,
}

impl ModelPicker {
    fn new(
        placeholder: &str,
        sender: Sender<SettingsEvent>,
        kind: ModelKind,
        language: Language,
        relayout: Rc<dyn Fn()>,
    ) -> Self {
        let text = tr(language);
        let search = SearchEntry::new();
        search.set_placeholder_text(Some(placeholder));
        let list = ListBox::new();
        list.set_selection_mode(gtk::SelectionMode::None);
        let scroll = ScrolledWindow::builder()
            .min_content_height(140)
            .max_content_height(180)
            .hexpand(true)
            .child(&list)
            .build();
        scroll.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
        let current_label = Label::new(Some(text.current_none));
        current_label.set_xalign(0.0);
        current_label.set_hexpand(true);

        let content = GtkBox::new(Orientation::Vertical, 4);
        content.append(&search);
        content.append(&scroll);
        content.set_visible(false);

        let toggle = Button::with_label("…");
        toggle.set_tooltip_text(Some(text.picker_toggle_tooltip));
        toggle.set_valign(gtk::Align::Center);
        let header = GtkBox::new(Orientation::Horizontal, 6);
        header.append(&current_label);
        header.append(&toggle);

        let container = GtkBox::new(Orientation::Vertical, 4);
        container.set_margin_top(8);
        container.set_margin_bottom(8);
        container.set_margin_start(10);
        container.set_margin_end(10);
        container.append(&header);
        container.append(&content);
        let picker = Self {
            container,
            content,
            current_label,
            search,
            list,
            scroll,
            toggle: toggle.clone(),
            language: Rc::new(Cell::new(language)),
            relayout,
            all: Rc::new(RefCell::new(Vec::new())),
            filtered: Rc::new(RefCell::new(Vec::new())),
            current: Rc::new(RefCell::new(String::new())),
        };

        let search_picker = picker.clone();
        picker.search.connect_search_changed(move |_| {
            search_picker.rebuild();
        });

        // A row gesture is used instead of selection/activation semantics so
        // that every click on a row applies that model, even when the row was
        // already highlighted or selected before.
        let click_picker = picker.clone();
        let click = GestureClick::new();
        click.set_button(1);
        click.set_propagation_phase(gtk::PropagationPhase::Capture);
        click.connect_pressed(move |_gesture, _n_press, _x, y| {
            let Some(row) = click_picker.list.row_at_y(y as i32) else {
                return;
            };
            let index = row.index() as usize;
            let Some(name) = click_picker.filtered.borrow().get(index).cloned() else {
                return;
            };
            let event = match kind {
                ModelKind::Source => SettingsEvent::SourceSelected(name),
                ModelKind::Target => SettingsEvent::TargetSelected(name),
            };
            let _ = sender.send(event);
        });
        picker.list.add_controller(click);

        let toggle_picker = picker.clone();
        toggle.connect_clicked(move |_| {
            let show = !toggle_picker.content.is_visible();
            toggle_picker.content.set_visible(show);
            if show {
                toggle_picker.reveal_current();
            }
            (toggle_picker.relayout)();
        });
        picker
    }

    fn collapse(&self) {
        self.content.set_visible(false);
    }

    fn widget(&self) -> GtkBox {
        self.container.clone()
    }

    fn rebuild(&self) {
        let query = self.search.text().trim().to_lowercase();
        let items: Vec<String> = self
            .all
            .borrow()
            .iter()
            .filter(|name| query.is_empty() || name.to_lowercase().contains(&query))
            .cloned()
            .collect();
        *self.filtered.borrow_mut() = items;
        while let Some(child) = self.list.first_child() {
            self.list.remove(&child);
        }
        let current = self.current.borrow().clone();
        let text = tr(self.language.get());
        self.current_label.set_text(&if current.is_empty() {
            text.current_none.to_string()
        } else {
            fill(text.current_prefix, &[("model", current.as_str())])
        });
        for name in self.filtered.borrow().iter() {
            let text = if *name == current {
                format!("✓ {name}")
            } else {
                name.clone()
            };
            let label = Label::new(Some(&text));
            label.set_xalign(0.0);
            label.set_margin_top(4);
            label.set_margin_bottom(4);
            let row = gtk::ListBoxRow::new();
            row.set_child(Some(&label));
            self.list.append(&row);
        }
    }

    fn set_language(&self, placeholder: &str, language: Language) {
        if self.language.get() == language {
            return;
        }
        self.language.set(language);
        let text = tr(language);
        self.search.set_placeholder_text(Some(placeholder));
        self.toggle
            .set_tooltip_text(Some(text.picker_toggle_tooltip));
        self.rebuild();
    }

    fn set_models(&self, names: &[String], current: &str) {
        if *self.all.borrow() == names && *self.current.borrow() == current {
            return;
        }
        let current_changed = *self.current.borrow() != current;
        *self.all.borrow_mut() = names.to_vec();
        *self.current.borrow_mut() = current.to_string();
        self.rebuild();
        if current_changed {
            self.reveal_current();
        }
    }

    fn reveal_current(&self) {
        let Some(index) = selected_position(&self.filtered.borrow(), &self.current.borrow()) else {
            return;
        };
        self.schedule_scroll(index);
    }

    fn clear_filter_and_reveal(&self) {
        if !self.search.text().is_empty() {
            self.search.set_text("");
            self.rebuild();
        }
        self.reveal_current();
    }

    fn schedule_scroll(&self, index: usize) {
        let list = self.list.clone();
        let scroll = self.scroll.clone();
        gtk::glib::timeout_add_local_once(Duration::from_millis(80), move || {
            let Some(row) = list.row_at_index(index as i32) else {
                return;
            };
            let Some(bounds) = row.compute_bounds(&list) else {
                return;
            };
            let adjustment = scroll.vadjustment();
            let page = adjustment.page_size();
            if page <= 0.0 {
                return;
            }
            let y = f64::from(bounds.y());
            let height = f64::from(bounds.height());
            let max = (adjustment.upper() - page).max(0.0);
            let target = (y - (page - height) / 2.0).clamp(0.0, max);
            adjustment.set_value(target);
        });
    }
}

#[derive(Clone)]
struct OutputPicker {
    dropdown: DropDown,
    ids: Rc<RefCell<Vec<String>>>,
    descriptions: Rc<RefCell<Vec<String>>>,
    current: Rc<RefCell<String>>,
    updating: Rc<Cell<bool>>,
}

impl OutputPicker {
    fn new(sender: Sender<SettingsEvent>) -> Self {
        let dropdown = make_dropdown();
        dropdown.set_hexpand(true);
        let picker = Self {
            dropdown,
            ids: Rc::new(RefCell::new(Vec::new())),
            descriptions: Rc::new(RefCell::new(Vec::new())),
            current: Rc::new(RefCell::new(String::new())),
            updating: Rc::new(Cell::new(false)),
        };
        let callback_picker = picker.clone();
        picker.dropdown.connect_selected_notify(move |dropdown| {
            if callback_picker.updating.get() {
                return;
            }
            let index = dropdown.selected() as usize;
            let Some(id) = callback_picker.ids.borrow().get(index).cloned() else {
                return;
            };
            if *callback_picker.current.borrow() == id {
                return;
            }
            *callback_picker.current.borrow_mut() = id.clone();
            let _ = sender.send(SettingsEvent::OutputSelected(id));
        });
        picker
    }

    fn set_outputs(&self, outputs: &[(String, String)], selected: &str) {
        let ids: Vec<String> = outputs.iter().map(|(id, _)| id.clone()).collect();
        let descriptions: Vec<String> = outputs
            .iter()
            .map(|(_, description)| description.clone())
            .collect();
        if *self.ids.borrow() == ids
            && *self.descriptions.borrow() == descriptions
            && *self.current.borrow() == selected
        {
            return;
        }
        let index = selected_position(&ids, selected);
        *self.ids.borrow_mut() = ids;
        *self.descriptions.borrow_mut() = descriptions.clone();
        *self.current.borrow_mut() = selected.to_string();
        self.updating.set(true);
        set_dropdown_strings(&self.dropdown, &descriptions, index);
        self.updating.set(false);
    }
}

fn content_height_for_screen(screen_height: i32) -> i32 {
    (screen_height - 140).max(320)
}

fn max_content_height_for(window: &Window) -> i32 {
    let screen_height = window
        .surface()
        .and_then(|surface| {
            gtk::gdk::Display::default().and_then(|display| display.monitor_at_surface(&surface))
        })
        .map(|monitor| monitor.geometry().height())
        .unwrap_or(900);
    content_height_for_screen(screen_height)
}

fn fit_window(window: &Window, scroller: &ScrolledWindow) {
    scroller.set_max_content_height(max_content_height_for(window));
    let (default_width, _) = window.default_size();
    let width = if default_width > 0 {
        default_width
    } else if window.width() > 1 {
        window.width()
    } else {
        560
    };
    // Setting height to -1 makes GTK use the natural height of the scrolled
    // content (including the wrapped hint and any expanded model lists),
    // clamped by max-content-height above.
    window.set_default_size(width, -1);
}

fn schedule_fit_window(window: &Window, scroller: &ScrolledWindow, sequence: &Rc<Cell<u64>>) {
    let generation = sequence.get().wrapping_add(1);
    sequence.set(generation);
    let window = window.clone();
    let scroller = scroller.clone();
    let sequence = sequence.clone();
    gtk::glib::timeout_add_local_once(Duration::from_millis(40), move || {
        if sequence.get() != generation {
            return;
        }
        fit_window(&window, &scroller);
    });
}

/// The persistent HeadMorph settings window.
pub struct SettingsWindow {
    window: Window,
    scroller: ScrolledWindow,
    schedule_fit: Rc<dyn Fn()>,
    status: Label,
    language: Rc<Cell<Language>>,
    language_label: Label,
    language_dropdown: DropDown,
    language_updating: Rc<Cell<bool>>,
    output_label: Label,
    volume_label: Label,
    taps_label: Label,
    taps_hint: Label,
    outputs: OutputPicker,
    volume_scale: Scale,
    volume_value: Label,
    volume_updating: Rc<Cell<bool>>,
    volume_last: Rc<Cell<u32>>,
    taps_dropdown: DropDown,
    taps_updating: Rc<Cell<bool>>,
    source: ModelPicker,
    source_title: Label,
    target: ModelPicker,
    target_title: Label,
}

impl SettingsWindow {
    /// Builds the settings window; GTK is initialized lazily on first use.
    pub fn new(sender: Sender<SettingsEvent>, language: Language) -> AppResult<Self> {
        let text = tr(language);
        if !gtk::is_initialized() {
            gtk::init()
                .map_err(|error| AppError::new(format!("failed to initialize GTK: {error}")))?;
        }
        install_style();
        let window = Window::builder()
            .title(text.window_title)
            .default_width(560)
            .default_height(520)
            .build();
        window.connect_close_request(|window| {
            window.hide();
            gtk::glib::Propagation::Stop
        });

        let root = GtkBox::new(Orientation::Vertical, 12);
        root.set_margin_top(16);
        root.set_margin_bottom(16);
        root.set_margin_start(18);
        root.set_margin_end(18);

        let scroller = ScrolledWindow::new();
        scroller.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
        scroller.set_propagate_natural_height(true);
        scroller.set_child(Some(&root));
        window.set_child(Some(&scroller));

        let fit_sequence = Rc::new(Cell::new(0_u64));
        let schedule_fit: Rc<dyn Fn()> = {
            let window = window.clone();
            let scroller = scroller.clone();
            let fit_sequence = fit_sequence.clone();
            Rc::new(move || schedule_fit_window(&window, &scroller, &fit_sequence))
        };

        let status = Label::new(None);
        status.set_xalign(0.0);
        status.add_css_class("dim-label");
        root.append(&status);
        root.append(&Separator::new(Orientation::Horizontal));

        let language_label = Label::new(Some(text.language_label));
        language_label.set_xalign(0.0);
        root.append(&language_label);
        let language_dropdown = make_dropdown();
        language_dropdown.set_hexpand(true);
        let language_options = language_names();
        set_dropdown_strings(
            &language_dropdown,
            &language_options,
            Some(language.index()),
        );
        root.append(&language_dropdown);

        let language_updating = Rc::new(Cell::new(false));
        let language_sender = sender.clone();
        let language_updating_cb = language_updating.clone();
        language_dropdown.connect_selected_notify(move |dropdown| {
            if language_updating_cb.get() {
                return;
            }
            if let Some(&selected) = Language::ALL.get(dropdown.selected() as usize) {
                let _ = language_sender.send(SettingsEvent::LanguageChanged(selected));
            }
        });

        let output_label = Label::new(Some(text.output_label));
        output_label.set_xalign(0.0);
        let outputs = OutputPicker::new(sender.clone());
        root.append(&output_label);
        root.append(&outputs.dropdown);

        let volume_label = Label::new(Some(text.volume_label));
        volume_label.set_xalign(0.0);
        root.append(&volume_label);
        let volume_row = GtkBox::new(Orientation::Horizontal, 10);
        let adjustment = Adjustment::new(0.0, 0.0, 100.0, 1.0, 5.0, 0.0);
        let volume_scale = Scale::new(Orientation::Horizontal, Some(&adjustment));
        volume_scale.set_draw_value(false);
        volume_scale.set_hexpand(true);
        let volume_value = Label::new(Some("0%"));
        volume_value.set_width_chars(5);
        volume_row.append(&volume_scale);
        volume_row.append(&volume_value);
        root.append(&volume_row);

        let taps_label = Label::new(Some(text.taps_label));
        taps_label.set_xalign(0.0);
        root.append(&taps_label);
        let taps_dropdown = make_dropdown();
        taps_dropdown.set_hexpand(true);
        let taps_options = taps_labels(language);
        set_dropdown_strings(&taps_dropdown, &taps_options, Some(0));
        root.append(&taps_dropdown);
        let taps_hint = Label::new(Some(text.taps_hint));
        taps_hint.set_xalign(0.0);
        taps_hint.add_css_class("dim-label");
        taps_hint.set_wrap(true);
        root.append(&taps_hint);

        let taps_updating = Rc::new(Cell::new(false));
        let taps_sender = sender.clone();
        let taps_updating_cb = taps_updating.clone();
        taps_dropdown.connect_selected_notify(move |dropdown| {
            if taps_updating_cb.get() {
                return;
            }
            let index = dropdown.selected() as usize;
            if let Some(&taps) = FIR_TAPS_OPTIONS.get(index) {
                let _ = taps_sender.send(SettingsEvent::TapsChanged(taps));
            }
        });

        root.append(&Separator::new(Orientation::Horizontal));

        let source = ModelPicker::new(
            text.source_placeholder,
            sender.clone(),
            ModelKind::Source,
            language,
            schedule_fit.clone(),
        );
        let (source_block, source_title) = legend_block(text.source_section, &source.widget());
        root.append(&source_block);

        let volume_sender = sender.clone();
        let target = ModelPicker::new(
            text.target_placeholder,
            sender,
            ModelKind::Target,
            language,
            schedule_fit.clone(),
        );
        let (target_block, target_title) = legend_block(text.target_section, &target.widget());
        root.append(&target_block);

        let volume_updating = Rc::new(Cell::new(false));
        let volume_last = Rc::new(Cell::new(0_u32));
        let label_cb = volume_value.clone();
        let updating_cb = volume_updating.clone();
        let last_cb = volume_last.clone();
        volume_scale.connect_value_changed(move |scale| {
            if updating_cb.get() {
                return;
            }
            let percent = scale.value().round();
            let percent_u32 = percent as u32;
            if percent_u32 == last_cb.get() {
                return;
            }
            last_cb.set(percent_u32);
            label_cb.set_text(&format!("{percent:.0}%"));
            let _ = volume_sender.send(SettingsEvent::VolumeChanged(percent as f32));
        });

        Ok(Self {
            window,
            scroller,
            schedule_fit,
            status,
            language: Rc::new(Cell::new(language)),
            language_label,
            language_dropdown,
            language_updating,
            output_label,
            volume_label,
            taps_label,
            taps_hint,
            outputs,
            volume_scale,
            volume_value,
            volume_updating,
            volume_last,
            taps_dropdown,
            taps_updating,
            source,
            source_title,
            target,
            target_title,
        })
    }

    fn apply_language(&self, language: Language, taps: usize) {
        if self.language.get() == language {
            return;
        }
        let text = tr(language);
        self.language.set(language);
        self.window.set_title(Some(text.window_title));
        self.language_label.set_text(text.language_label);
        self.language_updating.set(true);
        self.language_dropdown.set_selected(language.index() as u32);
        self.language_updating.set(false);
        self.output_label.set_text(text.output_label);
        self.volume_label.set_text(text.volume_label);
        self.taps_label.set_text(text.taps_label);
        self.taps_hint.set_text(text.taps_hint);
        self.source_title.set_text(text.source_section);
        self.target_title.set_text(text.target_section);
        self.taps_updating.set(true);
        set_dropdown_strings(
            &self.taps_dropdown,
            &taps_labels(language),
            taps_index(taps),
        );
        self.taps_updating.set(false);
        self.source.set_language(text.source_placeholder, language);
        self.target.set_language(text.target_placeholder, language);
        (self.schedule_fit)();
    }

    /// Shows and focuses the window, revealing the currently selected models.
    pub fn present(&self) {
        self.source.clear_filter_and_reveal();
        self.source.collapse();
        self.target.clear_filter_and_reveal();
        self.target.collapse();
        fit_window(&self.window, &self.scroller);
        self.window.present();
        (self.schedule_fit)();
    }

    /// Updates status, output list, model lists and current selections.
    pub fn sync(
        &self,
        state: &AppState,
        outputs: &[(String, String)],
        config: &AppConfig,
        models: &[String],
    ) {
        if self.language.get() != config.language {
            self.apply_language(config.language, config.fir_taps);
        }
        let text = tr(config.language);
        let status = match state {
            AppState::Idle => text.settings_status_idle.to_string(),
            AppState::Running => text.settings_status_running.to_string(),
            AppState::Error(message) => fill(text.settings_status_error, &[("message", message)]),
        };
        self.status.set_text(&status);
        self.outputs.set_outputs(outputs, &config.output);
        self.taps_updating.set(true);
        self.taps_dropdown
            .set_selected(taps_index(config.fir_taps).unwrap_or(0) as u32);
        self.taps_updating.set(false);
        self.source.set_models(models, &config.source_model);
        self.target.set_models(models, &config.target_model);
    }

    /// Sets the volume slider from a linear volume (0.0..=1.0).
    pub fn set_volume(&self, volume: f32) {
        let percent = (volume.clamp(0.0, 1.0) * 100.0).round();
        self.volume_updating.set(true);
        self.volume_scale.set_value(f64::from(percent));
        self.volume_value.set_text(&format!("{percent:.0}%"));
        self.volume_last.set(percent as u32);
        self.volume_updating.set(false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filtered_out_current_model_is_not_silently_selected_as_first_item() {
        let names = vec!["Denon AH-D7200".to_string()];
        assert_eq!(selected_position(&names, "Beyerdynamic DT 770 Pro"), None);
    }

    #[test]
    fn fir_taps_options_map_to_dropdown_indices() {
        assert_eq!(
            taps_labels(Language::Russian),
            vec!["2048 (по умолчанию)", "4096", "8192"]
        );
        assert_eq!(
            taps_labels(Language::English),
            vec!["2048 (default)", "4096", "8192"]
        );
        assert_eq!(taps_index(2_048), Some(0));
        assert_eq!(taps_index(4_096), Some(1));
        assert_eq!(taps_index(8_192), Some(2));
        assert_eq!(taps_index(1_024), None);
    }

    #[test]
    fn language_options_match_language_list() {
        let names = language_names();
        assert_eq!(names.len(), Language::ALL.len());
        assert_eq!(names[Language::English.index()], "English");
        assert_eq!(names[Language::Russian.index()], "Русский");
        assert_eq!(names[Language::German.index()], "Deutsch");
        assert_eq!(names[Language::French.index()], "Français");
        assert_eq!(names[Language::Spanish.index()], "Español");
        assert_eq!(names[Language::SerbianLatin.index()], "Srpski (latinica)");
        assert_eq!(names[Language::Italian.index()], "Italiano");
    }

    #[test]
    fn window_height_clamps_to_screen_and_keeps_a_usable_minimum() {
        assert_eq!(content_height_for_screen(1080), 940);
        assert_eq!(content_height_for_screen(720), 580);
        assert_eq!(content_height_for_screen(300), 320);
    }

    #[test]
    fn current_model_keeps_its_index_when_present() {
        let names = vec![
            "Anker Soundcore Life Q30".to_string(),
            "Beyerdynamic DT 770 Pro".to_string(),
        ];
        assert_eq!(
            selected_position(&names, "Beyerdynamic DT 770 Pro"),
            Some(1)
        );
    }
}
