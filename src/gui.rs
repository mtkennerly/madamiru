mod aligned_rows;
mod app;
mod button;
mod common;
mod dropdown;
mod font;
mod grid;
mod icon;
mod modal;
mod number_input;
mod player;
mod shortcuts;
mod style;
mod undoable;
mod widget;

use crate::resource::config::Config;

use self::app::App;
pub use self::common::Flags;

fn confirm_reset_config_buttons(exit: String, defaults: String) -> rfd::MessageButtons {
    if cfg!(any(target_os = "windows", target_os = "macos")) {
        // Windows TaskDialog and macOS NSAlert treat the first button as the default (Enter),
        // while Escape/close maps to Cancel rather than the second custom button.
        rfd::MessageButtons::OkCancelCustom(exit, defaults)
    } else {
        // rfd's GTK3 backend assigns GTK_RESPONSE_CANCEL to the second button,
        // which GTK triggers on Escape; keep the safe Exit action on Cancel.
        rfd::MessageButtons::OkCancelCustom(defaults, exit)
    }
}

pub fn confirm_reset_config(msg: &str) -> bool {
    let defaults = crate::lang::reset_all_settings_button();
    let exit = crate::lang::exit_button();
    let choice = matches!(
        rfd::MessageDialog::new()
            .set_title(crate::lang::app_name())
            .set_description(msg)
            .set_level(rfd::MessageLevel::Warning)
            .set_buttons(confirm_reset_config_buttons(exit, defaults.clone()))
            .show(),
        rfd::MessageDialogResult::Custom(raw) if raw == defaults
    );
    log::debug!("User responded to invalid config prompt: {choice}");
    choice
}

pub fn show_error_dialog(msg: &str) {
    rfd::MessageDialog::new()
        .set_title(crate::lang::app_name())
        .set_description(msg)
        .set_level(rfd::MessageLevel::Error)
        .set_buttons(rfd::MessageButtons::Ok)
        .show();
}

pub fn run(flags: Flags, config: Config) {
    let app = iced::application(move || App::new(flags.clone(), config.clone()), App::update, App::view)
        .subscription(App::subscription)
        .theme(App::theme)
        .title(App::title)
        .settings(iced::Settings {
            default_font: font::TEXT,
            ..Default::default()
        })
        .window(iced::window::Settings {
            min_size: Some(iced::Size::new(480.0, 360.0)),
            exit_on_close_request: false,
            #[cfg(target_os = "linux")]
            platform_specific: iced::window::settings::PlatformSpecific {
                application_id: crate::prelude::LINUX_APP_ID.to_string(),
                ..Default::default()
            },
            icon: match image::load_from_memory(include_bytes!("../assets/icon.png")) {
                Ok(buffer) => {
                    let buffer = buffer.to_rgba8();
                    let width = buffer.width();
                    let height = buffer.height();
                    let dynamic_image = image::DynamicImage::ImageRgba8(buffer);
                    iced::window::icon::from_rgba(dynamic_image.into_bytes(), width, height).ok()
                }
                Err(_) => None,
            },
            ..Default::default()
        });

    if let Err(e) = app.run() {
        log::error!("Failed to initialize GUI: {e:?}");
        eprintln!("Failed to initialize GUI: {e:?}");

        show_error_dialog(&e.to_string());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn confirm_reset_config_buttons_keep_safe_exit_on_platform_default_or_cancel() {
        let buttons = confirm_reset_config_buttons("Exit".to_string(), "Reset".to_string());
        if cfg!(any(target_os = "windows", target_os = "macos")) {
            assert!(matches!(
                buttons,
                rfd::MessageButtons::OkCancelCustom(ok, cancel) if ok == "Exit" && cancel == "Reset"
            ));
        } else {
            assert!(matches!(
                buttons,
                rfd::MessageButtons::OkCancelCustom(ok, cancel) if ok == "Reset" && cancel == "Exit"
            ));
        }
    }
}
