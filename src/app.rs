//! Interfaz gráfica (egui).

use crate::manager::{Core, Snap};
use crate::downloader::*;
use crate::util::*;
use eframe::egui::{self, Align, Color32, Layout, RichText, Rounding, Stroke};
use std::path::PathBuf;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::Arc;
use std::time::Duration;

const ACCENT: Color32 = Color32::from_rgb(79, 70, 229);
const GREEN: Color32 = Color32::from_rgb(34, 197, 94);
const RED: Color32 = Color32::from_rgb(239, 68, 68);
const AMBER: Color32 = Color32::from_rgb(245, 158, 11);
const SKY: Color32 = Color32::from_rgb(14, 165, 233);
const CARD: Color32 = Color32::from_rgb(28, 31, 43);
const BORDER: Color32 = Color32::from_rgb(45, 49, 66);

pub struct App {
    core: Arc<Core>,
    input: String,
    dir_text: String,
    show_about: bool,
    max_parallel: usize,
    auto_clip: bool,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, core: Arc<Core>) -> Self {
        let mut v = egui::Visuals::dark();
        v.panel_fill = Color32::from_rgb(18, 20, 28);
        v.window_fill = Color32::from_rgb(26, 29, 40);
        v.selection.bg_fill = ACCENT;
        v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, BORDER);
        v.widgets.inactive.rounding = Rounding::same(6.0);
        v.widgets.hovered.rounding = Rounding::same(6.0);
        v.widgets.active.rounding = Rounding::same(6.0);
        cc.egui_ctx.style_mut(|s| {
            s.visuals = v;
            s.spacing.item_spacing = egui::vec2(8.0, 8.0);
            s.spacing.button_padding = egui::vec2(12.0, 6.0);
        });

        let dir_text = core.dir.lock().unwrap().to_string_lossy().to_string();
        let max_parallel = core.max_parallel.load(Relaxed);
        let auto_clip = core.auto_clip.load(Relaxed);
        Self { core, input: String::new(), dir_text, show_about: false, max_parallel, auto_clip }
    }

    /// Pega el enlace nuevo desde el portapapeles (para la descarga que está esperando uno).
    fn paste_link(&self) {
        let text = arboard::Clipboard::new()
            .ok()
            .and_then(|mut c| c.get_text().ok())
            .unwrap_or_default();
        if self.core.add_urls(&text) == 0 && text.trim().is_empty() {
            self.core.notify("No hay ningún enlace en el portapapeles");
        }
    }

    /// Elige un archivo .torrent del equipo y lo añade a la cola.
    fn pick_torrent_file(&self) {
        let Some(p) = rfd::FileDialog::new()
            .add_filter("Torrent", &["torrent"])
            .set_title("Elige un archivo .torrent")
            .pick_file()
        else {
            return;
        };
        // Se guarda como file:/// (con %20 para los espacios) para que pase por el mismo flujo que los enlaces.
        let path = p
            .to_string_lossy()
            .replace('\\', "/")
            .replace('%', "%25")
            .replace(' ', "%20")
            .replace('#', "%23")
            .replace('?', "%3F");
        let link = format!("file:///{path}");
        if self.core.add_urls(&link) == 0 {
            self.core.notify("No se pudo añadir ese archivo .torrent");
        }
    }

    fn card(&self, ui: &mut egui::Ui, s: &Snap) {
        let (label, color) = match s.state {
            QUEUED => ("En cola", AMBER),
            CONNECTING => ("Conectando...", SKY),
            DOWNLOADING => ("Descargando", SKY),
            PAUSED => ("Pausado", AMBER),
            DONE => ("Completado", GREEN),
            ERROR => ("Error", RED),
            EXPIRED => ("Enlace caducado", AMBER),
            WAITING => ("Esperando enlace nuevo", AMBER),
            _ => ("Cancelado", Color32::GRAY),
        };
        let name = s.filename.clone().unwrap_or_else(|| shorten(&s.url, 60));

        egui::Frame::none()
            .fill(CARD)
            .stroke(Stroke::new(1.0, BORDER))
            .rounding(Rounding::same(10.0))
            .inner_margin(egui::Margin::same(12.0))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(RichText::new(shorten(&name, 70)).strong().size(15.0));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(RichText::new(label).color(color).strong());
                    });
                });
                ui.label(RichText::new(shorten(&s.url, 100)).small().weak());

                let frac = if s.state == DONE {
                    1.0
                } else if s.total > 0 {
                    (s.downloaded as f32 / s.total as f32).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let mut bar = egui::ProgressBar::new(frac).fill(color).desired_height(16.0);
                bar = if s.total > 0 || s.state == DONE {
                    bar.show_percentage()
                } else {
                    bar.text(fmt_bytes(s.downloaded))
                };
                ui.add(bar);

                if s.state == WAITING {
                    let extra = s.error.clone().unwrap_or_default();
                    ui.label(
                        RichText::new(format!(
                            "{extra} Copia el enlace nuevo (Ctrl+C) o pulsa «Pegar enlace»: la descarga continuará donde se quedó."
                        ))
                        .color(AMBER)
                        .small(),
                    );
                }

                ui.horizontal(|ui| {
                    let info = match (&s.error, s.state) {
                        (Some(e), ERROR) => RichText::new(e.clone()).color(RED).small(),
                        (Some(e), EXPIRED) => RichText::new(e.clone()).color(AMBER).small(),
                        // Mensajes de progreso mientras conecta (por ejemplo, buscando información del torrent).
                        (Some(e), CONNECTING) => RichText::new(e.clone()).color(SKY).small(),
                        (_, WAITING) => RichText::new(format!(
                            "{} / {}",
                            fmt_bytes(s.downloaded),
                            if s.total > 0 { fmt_bytes(s.total) } else { "?".to_string() }
                        ))
                        .small()
                        .weak(),
                        _ => {
                            let mut t = if s.total > 0 {
                                format!("{} / {}", fmt_bytes(s.downloaded), fmt_bytes(s.total))
                            } else {
                                fmt_bytes(s.downloaded)
                            };
                            if s.state == DOWNLOADING && s.speed > 0 {
                                t += &format!("  -  {}/s", fmt_bytes(s.speed));
                                if s.total > s.downloaded {
                                    t += &format!("  -  quedan {}", fmt_eta((s.total - s.downloaded) / s.speed));
                                }
                            }
                            RichText::new(t).small().weak()
                        }
                    };
                    ui.label(info);

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| match s.state {
                        QUEUED | CONNECTING | DOWNLOADING => {
                            if ui.button("Cancelar").clicked() {
                                self.core.cancel(s.id);
                            }
                            if ui.button("Pausar").clicked() {
                                self.core.pause(s.id);
                            }
                        }
                        PAUSED => {
                            if ui.button("Cancelar").clicked() {
                                self.core.cancel(s.id);
                            }
                            if ui.button("Reanudar").clicked() {
                                self.core.resume(s.id);
                            }
                        }
                        EXPIRED => {
                            if ui.button("Cancelar").clicked() {
                                self.core.cancel(s.id);
                            }
                            if ui.button("Reanudar").clicked() {
                                self.core.resume(s.id);
                            }
                        }
                        WAITING => {
                            if ui.button("Cancelar").clicked() {
                                self.core.cancel(s.id);
                            }
                            if ui.button("Pausar").clicked() {
                                self.core.pause(s.id);
                            }
                            if ui.button("Abrir página").clicked() {
                                open_url(&s.origin);
                            }
                            if ui.button("Pegar enlace").clicked() {
                                self.paste_link();
                            }
                        }
                        DONE => {
                            if ui.button("Quitar").clicked() {
                                self.core.remove(s.id);
                            }
                            if ui.button("Abrir carpeta").clicked() {
                                open_path(&s.dir);
                            }
                            if ui.button("Abrir").clicked() {
                                if let Some(p) = &s.path {
                                    open_path(p);
                                }
                            }
                        }
                        _ => {
                            if ui.button("Quitar").clicked() {
                                self.core.remove(s.id);
                            }
                            if ui.button("Reintentar").clicked() {
                                self.core.resume(s.id);
                            }
                        }
                    });
                });
            });
        ui.add_space(6.0);
    }

    fn about_window(&mut self, ctx: &egui::Context) {
        let mut open = self.show_about;
        egui::Window::new("Acerca de")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.vertical_centered(|ui| {
                    ui.label(RichText::new("VIKING Download Manager").size(20.0).strong().color(ACCENT));
                    ui.label(format!("Versión {}", env!("CARGO_PKG_VERSION")));
                    ui.label(RichText::new("Gestor de descargas ligero hecho en Rust").weak());
                });
                ui.separator();
                ui.label(RichText::new("Creador").strong());
                ui.label("xyvenqorix");
                ui.label("Teléfono: 56639178");
                ui.horizontal(|ui| {
                    ui.label("GitHub:");
                    if ui.link("github.com/MR-Rodolfo").clicked() {
                        open_url("https://github.com/MR-Rodolfo");
                    }
                });
                ui.horizontal(|ui| {
                    ui.label("Web:");
                    if ui.link("xyvenqorix.vercel.app").clicked() {
                        open_url("https://xyvenqorix.vercel.app");
                    }
                });
                ui.horizontal(|ui| {
                    ui.label("Código:");
                    if ui.link("MR-Rodolfo/vikingfileDownloadManager").clicked() {
                        open_url("https://github.com/MR-Rodolfo/vikingfileDownloadManager");
                    }
                });
                ui.separator();
                ui.label(RichText::new("Colaboración").strong());
                ui.label("Claude (Anthropic) - asistente de desarrollo");
                ui.separator();
                ui.label(RichText::new("Funciones").strong());
                ui.label("- Torrent: enlaces magnet:?xt=urn: y archivos .torrent (también desde tu PC)");
                ui.label("- Mega (mega.nz): archivos, con descifrado automático");
                ui.label("- Google Drive, Dropbox, GitHub y Pixeldrain (archivos públicos)");
                ui.label("- Enlaces directos HTTP/HTTPS con reanudación (también sin escribir https://)");
                ui.label("- MediaFire (resolución automática del enlace)");
                ui.label("- Detección de enlaces al copiar (Ctrl+C)");
                ui.label("- Cola (Torrent y Mega primero), pausa, reanudar y cancelar");
                ui.label("- Las descargas se guardan: al reabrir continúan donde se quedaron");
                ui.label("- Enlace caducado: abre el navegador y sigue con el enlace nuevo");
                ui.label(RichText::new("- Carpetas de Mega: aún no").weak());
                ui.separator();
                ui.label(RichText::new("Licencia MIT  -  (c) 2026 xyvenqorix").small().weak());
            });
        self.show_about = open;
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let snaps = self.core.snapshot();
        let active = snaps.iter().filter(|s| matches!(s.state, CONNECTING | DOWNLOADING)).count();
        let queued = snaps.iter().filter(|s| s.state == QUEUED).count();
        let done = snaps.iter().filter(|s| s.state == DONE).count();
        let speed: u64 = snaps.iter().filter(|s| s.state == DOWNLOADING).map(|s| s.speed).sum();

        egui::TopBottomPanel::top("top").show(ctx, |ui| {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new("VIKING").size(22.0).strong().color(ACCENT));
                ui.label(RichText::new("Download Manager").size(22.0));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.button("Acerca de").clicked() {
                        self.show_about = true;
                    }
                    if ui.button("Abrir carpeta").clicked() {
                        open_path(&PathBuf::from(&self.dir_text));
                    }
                });
            });
            ui.add_space(2.0);
            ui.horizontal(|ui| {
                let w = (ui.available_width() - 150.0).max(100.0);
                ui.add(
                    egui::TextEdit::multiline(&mut self.input)
                        .desired_rows(3)
                        .desired_width(w)
                        .hint_text("Pega enlaces: http, magnet:?xt=urn:, mega.nz, drive.google.com ... (uno por línea)"),
                );
                ui.vertical(|ui| {
                    let add = egui::Button::new(RichText::new("Añadir").strong().color(Color32::WHITE))
                        .fill(ACCENT)
                        .min_size(egui::vec2(120.0, 28.0));
                    if ui.add(add).clicked() {
                        if self.core.add_urls(&self.input) > 0 {
                            self.input.clear();
                        } else if !self.input.trim().is_empty() {
                            self.core.notify("No se encontró ningún enlace válido (http, magnet:, mega.nz...)");
                        }
                    }
                    if ui.add(egui::Button::new("Abrir .torrent").min_size(egui::vec2(120.0, 24.0))).clicked() {
                        self.pick_torrent_file();
                    }
                    if ui.add(egui::Button::new("Limpiar").min_size(egui::vec2(120.0, 24.0))).clicked() {
                        self.input.clear();
                    }
                });
            });
            ui.horizontal_wrapped(|ui| {
                if ui.checkbox(&mut self.auto_clip, "Detectar enlaces al copiar (Ctrl+C)").changed() {
                    self.core.auto_clip.store(self.auto_clip, Relaxed);
                }
                ui.separator();
                ui.label("Simultáneas:");
                if ui.add(egui::Slider::new(&mut self.max_parallel, 1..=8)).changed() {
                    self.core.max_parallel.store(self.max_parallel, Relaxed);
                }
                ui.separator();
                ui.label("Carpeta:");
                if ui
                    .add(egui::TextEdit::singleline(&mut self.dir_text).desired_width(280.0))
                    .changed()
                {
                    *self.core.dir.lock().unwrap() = PathBuf::from(&self.dir_text);
                }
            });
            ui.add_space(4.0);
        });

        egui::TopBottomPanel::bottom("bottom").show(ctx, |ui| {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!(
                        "Activas: {active}   En cola: {queued}   Completadas: {done}   Velocidad: {}/s",
                        fmt_bytes(speed)
                    ))
                    .small(),
                );
                if let Some(n) = self.core.current_notice() {
                    ui.label(RichText::new(format!("  |  {n}")).small().color(SKY));
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.button("Limpiar completadas").clicked() {
                        self.core.clear_finished();
                    }
                    if ui.button("Reanudar todo").clicked() {
                        self.core.resume_all();
                    }
                    if ui.button("Pausar todo").clicked() {
                        self.core.pause_all();
                    }
                });
            });
            ui.add_space(4.0);
        });

        egui::CentralPanel::default().show(ctx, |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                if snaps.is_empty() {
                    ui.add_space(70.0);
                    ui.vertical_centered(|ui| {
                        ui.label(RichText::new("No hay descargas").size(20.0).strong());
                        ui.label(RichText::new("Copia un enlace (Ctrl+C) o pégalo arriba y pulsa Añadir").weak());
                    });
                }
                for s in &snaps {
                    self.card(ui, s);
                }
            });
        });

        self.about_window(ctx);

        ctx.request_repaint_after(Duration::from_millis(if active > 0 { 150 } else { 500 }));
    }
}
