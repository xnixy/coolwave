//! The tray icon on Linux: a StatusNotifierItem (on GNOME shown by the AppIndicator extension).
//! Menu callbacks run on the tray's D-Bus thread.

use super::{Command, OnCommand};
use crate::app::desktop;
use coolwave_core::effects::Effect;
use ksni::blocking::TrayMethods;

pub type Handle = ksni::blocking::Handle<CoolTray>;

pub struct CoolTray {
    pub icons: Vec<ksni::Icon>,
    pub effect: Effect,
    pub lighting_on: bool,
    pub on_command: OnCommand,
}

impl CoolTray {
    fn send(&self, cmd: Command) {
        (self.on_command)(cmd);
    }
}

impl ksni::Tray for CoolTray {
    fn id(&self) -> String {
        "coolwave".into()
    }

    fn title(&self) -> String {
        "Coolwave".into()
    }

    fn icon_name(&self) -> String {
        // Empty name: hosts must use the pixmaps (no SVG/theme lookup problems).
        if self.icons.is_empty() { desktop::ICON_NAME.into() } else { String::new() }
    }

    fn icon_theme_path(&self) -> String {
        desktop::icon_theme_dir().display().to_string()
    }

    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        self.icons.clone()
    }

    fn tool_tip(&self) -> ksni::ToolTip {
        ksni::ToolTip {
            title: "Coolwave".into(),
            description: if self.lighting_on { format!("Lighting: {}", self.effect.name()) } else { "Lighting off".into() },
            ..Default::default()
        }
    }

    fn activate(&mut self, _x: i32, _y: i32) {
        self.send(Command::Show);
    }

    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        use ksni::menu::*;
        let effects: Vec<Effect> = super::effects().collect();
        let selected = effects.iter().position(|e| *e == self.effect).unwrap_or(0);
        vec![
            StandardItem {
                label: "Open Coolwave".into(),
                icon_name: desktop::ICON_NAME.into(),
                activate: Box::new(|t: &mut Self| t.send(Command::Show)),
                ..Default::default()
            }
            .into(),
            MenuItem::Separator,
            CheckmarkItem {
                label: "Lighting on".into(),
                checked: self.lighting_on,
                activate: Box::new(|t: &mut Self| {
                    t.lighting_on = !t.lighting_on;
                    t.send(Command::SetLighting(t.lighting_on));
                }),
                ..Default::default()
            }
            .into(),
            SubMenu {
                label: "Effect".into(),
                submenu: vec![RadioGroup {
                    selected,
                    select: Box::new(move |t: &mut Self, i| {
                        if let Some(e) = super::effects().nth(i) {
                            t.effect = e;
                            t.lighting_on = true;
                            t.send(Command::SetEffect(e));
                        }
                    }),
                    options: effects.iter().map(|e| RadioItem { label: e.name().into(), ..Default::default() }).collect(),
                }
                .into()],
                ..Default::default()
            }
            .into(),
            MenuItem::Separator,
            StandardItem {
                label: "Quit".into(),
                icon_name: "application-exit-symbolic".into(),
                activate: Box::new(|t: &mut Self| t.send(Command::Quit)),
                ..Default::default()
            }
            .into(),
        ]
    }
}

pub fn spawn(effect: Effect, lighting_on: bool, on_command: OnCommand) -> Result<Handle, String> {
    let tray = CoolTray { icons: desktop::tray_pixmaps(), effect, lighting_on, on_command };
    tray.spawn().map_err(|e| e.to_string())
}

pub fn update(handle: &Handle, effect: Effect, lighting_on: bool) {
    handle.update(|t| {
        if effect != Effect::Off {
            t.effect = effect;
        }
        t.lighting_on = lighting_on;
    });
}

pub fn shutdown(handle: Handle) {
    let _ = handle.shutdown();
}
