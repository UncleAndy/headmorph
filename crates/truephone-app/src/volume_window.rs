//! Small GTK4 window with a slider for the selected physical output volume.

use gtk::prelude::*;
use gtk::{
    Adjustment, Application, ApplicationWindow, Box as GtkBox, EventControllerKey, Label,
    Orientation, Scale,
};
use gtk4 as gtk;
use std::cell::Cell;
use std::rc::Rc;

use crate::error::AppResult;

/// Opens the volume window for the given PipeWire physical output node.
pub fn run_volume_window(node_id: u32, description: &str) -> AppResult<()> {
    let initial = crate::volume::get_output_volume(node_id)?;
    let description = description.to_string();
    let app = Application::builder()
        .application_id("world.andyhost.truephone.volume")
        .build();
    app.connect_activate(move |app| {
        build_window(app, node_id, &description, initial);
    });
    // Do not pass our CLI flags to GTK's option parser.
    app.run_with_args::<&str>(&["truephone-app"]);
    Ok(())
}

fn build_window(app: &Application, node_id: u32, description: &str, initial: f32) {
    let window = ApplicationWindow::builder()
        .application(app)
        .title("TruePhone — громкость выхода")
        .default_width(360)
        .default_height(96)
        .resizable(false)
        .build();

    let container = GtkBox::new(Orientation::Vertical, 8);
    container.set_margin_top(12);
    container.set_margin_bottom(12);
    container.set_margin_start(16);
    container.set_margin_end(16);

    let title = Label::new(Some(description));
    title.set_ellipsize(gtk::pango::EllipsizeMode::End);
    title.set_xalign(0.0);
    container.append(&title);

    let row = GtkBox::new(Orientation::Horizontal, 12);
    let percent = (f64::from(initial.clamp(0.0, 1.0)) * 100.0).round();
    let adjustment = Adjustment::new(percent, 0.0, 100.0, 1.0, 5.0, 0.0);
    let scale = Scale::new(Orientation::Horizontal, Some(&adjustment));
    scale.set_draw_value(false);
    scale.set_hexpand(true);
    let value_label = Label::new(Some(&format!("{percent:.0}%")));
    value_label.set_width_chars(5);
    row.append(&scale);
    row.append(&value_label);
    container.append(&row);

    window.set_child(Some(&container));

    let last_percent = Rc::new(Cell::new(percent.round() as i32));
    let value_label_changed = value_label.clone();
    scale.connect_value_changed(move |scale| {
        let new_percent = scale.value().round();
        if new_percent as i32 == last_percent.get() {
            return;
        }
        last_percent.set(new_percent as i32);
        value_label_changed.set_text(&format!("{new_percent:.0}%"));
        if let Err(error) = crate::volume::set_output_volume(node_id, (new_percent / 100.0) as f32)
        {
            eprintln!("warning: failed to set output volume: {error}");
        }
    });

    let controller = EventControllerKey::new();
    let window_for_escape = window.clone();
    controller.connect_key_pressed(move |_, key, _, _| {
        if key == gtk::gdk::Key::Escape {
            window_for_escape.close();
            gtk::glib::Propagation::Stop
        } else {
            gtk::glib::Propagation::Proceed
        }
    });
    window.add_controller(controller);
    window.present();
}
