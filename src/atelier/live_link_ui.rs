//! Live Link (File › Export › Unreal Live Link): while it is on, the drape is published as a
//! USD layer whenever it changes, to a folder and to a local port. See `docs/live-link.md`.
use super::*;
use fashioncraft::live_link::{self, DEFAULT_PORT, LinkConfig, LiveLink, Pacer, Reason};
use std::{path::PathBuf, sync::Arc, time::Duration};

/// How often a moving drape is published, at most.
const PERIOD: Duration = Duration::from_millis(100);

/// The Live Link's settings, and the link while it is on.
pub(super) struct LinkPanel {
    pub(super) open: bool,
    folder: PathBuf,
    /// Whether receivers may connect to a local port, and which.
    listen: bool,
    port: u16,
    avatar: bool,
    link: Option<LiveLink>,
    pacer: Pacer,
    /// The compiled garment last published: another one is an edit.
    garment: usize,
}

impl Default for LinkPanel {
    fn default() -> Self {
        Self {
            open: false,
            folder: fashioncraft::agent::documents_dir().join("LiveLink"),
            listen: true,
            port: DEFAULT_PORT,
            avatar: false,
            link: None,
            pacer: Pacer::new(PERIOD),
            garment: 0,
        }
    }
}

impl LinkPanel {
    pub(super) fn is_on(&self) -> bool {
        self.link.is_some()
    }
}

impl Atelier {
    /// Turn the Live Link on or off, with the window's settings.
    pub(super) fn toggle_live_link(&mut self) -> Result<(), String> {
        let panel = &mut self.authoring.media3d.link;
        if panel.link.take().is_some() {
            self.status = "Live Link off: the last layer stays in its folder".into();
            return Ok(());
        }
        panel.open = true;
        let config = LinkConfig {
            folder: panel.folder.clone(),
            name: "garment".into(),
            port: panel.listen.then_some(panel.port),
        };
        let link = LiveLink::start(config)?;
        let status = link.status();
        panel.link = Some(link);
        panel.pacer = Pacer::new(PERIOD);
        self.status = match status.port {
            Some(port) => format!(
                "Live Link on: {} and 127.0.0.1:{port}",
                status.layer.display()
            ),
            None => format!("Live Link on: {}", status.layer.display()),
        };
        // The first frame goes out now, so a receiver has the drape as it is.
        self.live_link_tick(None);
        Ok(())
    }

    /// Publish the drape when it has changed and a frame is due. Called every frame while
    /// the link is on; `ctx` asks for another look when a change is still waiting.
    pub(super) fn live_link_tick(&mut self, ctx: Option<&egui::Context>) {
        let panel = &mut self.authoring.media3d.link;
        if panel.link.is_none() {
            return;
        }
        let garment = Arc::as_ptr(&self.scene.garment) as usize;
        let edited = panel.garment != 0 && panel.garment != garment;
        let signature = live_link::signature(&self.scene.state, garment);
        let Some(reason) = panel
            .pacer
            .due(signature, edited, std::time::Instant::now())
        else {
            if let Some(ctx) = ctx.filter(|_| panel.pacer.waiting(signature)) {
                ctx.request_repaint_after(PERIOD);
            }
            return;
        };
        panel.garment = garment;
        let avatar = panel.avatar;
        if let Err(e) = self.publish_live_link(reason, avatar) {
            self.status = format!("Live Link: {e}");
        }
    }

    fn publish_live_link(&mut self, reason: Reason, avatar: bool) -> Result<(), String> {
        let images: Vec<(String, PathBuf)> = self
            .project
            .image_assets
            .iter()
            .map(|a| (a.id.clone(), a.path.clone()))
            .collect();
        let scene = fashioncraft::usd_export::UsdScene {
            template: &self.project.template,
            garment: &self.scene.garment,
            state: &self.scene.state,
            images: &images,
            avatar: avatar.then_some(self.scene.collider.surface.as_ref()),
            take: None,
        };
        let frame = live_link::frame(&scene, reason)?;
        let panel = &mut self.authoring.media3d.link;
        let link = panel.link.as_mut().ok_or("Live Link is off")?;
        link.publish(&frame).map(|_| ())
    }

    pub(super) fn live_link_window(&mut self, ctx: &egui::Context) {
        let ui_lang = self.prefs.language;
        if !self.authoring.media3d.link.open {
            return;
        }
        let no_avatar = self.project.avatar_removed;
        let mut open = true;
        let (mut toggle, mut choose) = (false, false);
        let panel = &mut self.authoring.media3d.link;
        let status = panel.link.as_ref().map(LiveLink::status);
        egui::Window::new(i18n::tr(ui_lang, "Unreal Live Link"))
            .open(&mut open)
            .resizable(false)
            .default_width(380.)
            .show(ctx, |ui| {
                let on = status.is_some();
                ui.small(i18n::tr_ui(
                    "While it is on, the drape is written as a USD layer each time it changes. Open that layer on a USD Stage actor in Unreal, or read the frames from the local port.",
                ));
                ui.add_enabled_ui(!on, |ui| {
                    super::workspace::prop_row(ui, i18n::tr(ui_lang, "Folder"), |ui| {
                        if ui.button(i18n::tr(ui_lang, "Choose…")).clicked() {
                            choose = true;
                        }
                    });
                    ui.checkbox(&mut panel.listen, i18n::tr(ui_lang, "Send to a local port"))
                        .on_hover_text(i18n::tr_ui(
                            "Programs on this computer can connect to the port and are sent every frame. Nothing is offered to the network",
                        ));
                    ui.add_enabled_ui(panel.listen, |ui| {
                        super::workspace::prop_row(ui, i18n::tr(ui_lang, "Port"), |ui| {
                            ui.add(egui::DragValue::new(&mut panel.port).range(1024..=65535));
                        });
                    });
                    if no_avatar {
                        panel.avatar = false;
                    }
                    ui.add_enabled(
                        !no_avatar,
                        egui::Checkbox::new(&mut panel.avatar, i18n::tr(ui_lang, "Include the avatar")),
                    );
                });
                let layer = panel.folder.join("garment.usda");
                ui.horizontal(|ui| {
                    ui.monospace(layer.display().to_string());
                    if ui.small_button(i18n::tr(ui_lang, "Copy")).clicked() {
                        ui.ctx().copy_text(layer.display().to_string());
                    }
                });
                ui.separator();
                match &status {
                    Some(status) => {
                        ui.label(i18n::trf!(
                            "Frame {} · {} bytes · {} receivers",
                            status.sequence,
                            status.last_bytes,
                            status.receivers
                        ));
                        if let Some(port) = status.port {
                            ui.small(i18n::trf!("Listening on 127.0.0.1:{}", port));
                        }
                        if let Some(error) = &status.last_error {
                            ui.colored_label(ui.visuals().error_fg_color, error);
                        }
                    }
                    None => {
                        ui.label(i18n::tr_ui("Live Link is off."));
                    }
                }
                let label = if on { "Turn off" } else { "Turn on" };
                if ui.button(i18n::tr(ui_lang, label)).clicked() {
                    toggle = true;
                }
            });
        self.authoring.media3d.link.open &= open;
        if choose
            && let Some(folder) = rfd::FileDialog::new()
                .set_directory(&self.authoring.media3d.link.folder)
                .pick_folder()
        {
            self.authoring.media3d.link.folder = folder;
        }
        if toggle && let Err(e) = self.toggle_live_link() {
            self.status = e;
        }
    }
}
