//! The control window: pick the output monitor and the game, Start. Below: settings (applied
//! live).

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::sync::mpsc;
use std::thread::JoinHandle;

use eframe::egui::{self, Color32, RichText, vec2};

use crate::chat;
use crate::config::{CaptureMode, Config, Corner, Idle};
use crate::cover::{self, Cover};
use crate::hud::{self, Hud};
use crate::layout::Scale;
use crate::projector::{self, Opts, Params, Shared};
use crate::song;
use crate::sys::{self, GameWindow, Monitor};
use crate::tray::{self, Tray};
use crate::twitch::{self, Phase, Twitch};
use crate::update::{self, Updater};

const WARN: Color32 = Color32::from_rgb(0xE0, 0x90, 0x20);
const OK: Color32 = Color32::from_rgb(0x2E, 0xCC, 0x71);

/// The control window's title (the tray finds the window by it).
pub const TITLE: &str = "Game Projector";

pub fn run() -> eframe::Result {
    let gpu_priority = sys::boost_priority();
    // Started at logon: go straight to the tray.
    let hidden = std::env::args().any(|a| a == "--tray");
    let mut viewport = egui::ViewportBuilder::default()
        .with_title(TITLE)
        .with_inner_size([480.0, 860.0])
        .with_min_inner_size([400.0, 600.0]);
    if let Ok(icon) = eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon.png")) {
        viewport = viewport.with_icon(icon);
    }
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    update::clean_up();
    eframe::run_native(
        TITLE,
        options,
        Box::new(move |cc| Ok(Box::new(App::new(gpu_priority, hidden, cc.egui_ctx.clone())))),
    )
}

struct App {
    cfg: Config,
    /// What's on disk (saved when `cfg` differs).
    saved: Config,
    gpu_priority: Option<&'static str>,
    windows: Vec<GameWindow>,
    monitors: Vec<Monitor>,
    /// Chosen window (HWND as integer) and output monitor (device name).
    game: Option<usize>,
    output: Option<String>,
    filter: String,
    last_refresh: f64,
    shared: Arc<Shared>,
    worker: Option<JoinHandle<()>>,
    /// What's being shown, for the status line.
    showing: String,
    tray: Option<Tray>,
    hud: Option<Hud>,
    /// Over the output's desktop, and what it was made for.
    cover: Option<Cover>,
    covered: Option<(Monitor, Option<PathBuf>)>,
    /// The open "choose a picture" dialog answers here.
    picking: Option<mpsc::Receiver<Option<PathBuf>>>,
    twitch: Arc<Twitch>,
    /// Connect on the first frame (needs the egui context).
    twitch_autostart: bool,
    /// Hide (or minimise) on the first frame.
    start_hidden: bool,
    /// Start projecting on the first frame.
    start_now: bool,
    /// The logon task exists (and the error from changing it).
    autostart: bool,
    autostart_err: Option<String>,
    updater: Arc<Updater>,
    song: Arc<song::Sender>,
}

impl App {
    fn new(gpu_priority: Option<&'static str>, start_hidden: bool, ctx: egui::Context) -> App {
        let cfg = Config::load();
        let shared = Arc::new(Shared::default());
        let updater = update::spawn(cfg.auto_update, cfg.github_token.clone(), shared.clone(), ctx);
        let tray = if cfg.tray { tray::spawn(shared.clone()) } else { None };
        let twitch = Arc::new(Twitch::default());
        let twitch_autostart = cfg.twitch_auto;
        let hud = if cfg.hud {
            hud::spawn(shared.clone(), twitch.clone())
        } else {
            None
        };
        let song = song::spawn(&cfg.song_to, twitch.orders.clone());
        let start_now = cfg.start_on_launch && cfg.last_exe.is_some();
        let mut app = App {
            saved: cfg.clone(),
            cfg,
            gpu_priority,
            windows: Vec::new(),
            monitors: Vec::new(),
            game: None,
            output: None,
            filter: String::new(),
            last_refresh: f64::NEG_INFINITY,
            shared,
            worker: None,
            showing: String::new(),
            tray,
            hud,
            cover: None,
            covered: None,
            picking: None,
            twitch,
            twitch_autostart,
            start_hidden,
            start_now,
            autostart: sys::autostart_enabled(),
            autostart_err: None,
            updater,
            song,
        };
        app.refresh();
        app
    }

    fn running(&self) -> bool {
        self.shared.running.load(Ordering::SeqCst)
    }

    fn refresh(&mut self) {
        self.windows = sys::list_windows(self.cfg.last_exe.as_deref());
        self.monitors = sys::list_monitors();
        // Keep the choice while it exists; else the last game; else nothing.
        if self.game.is_none_or(|g| !self.windows.iter().any(|w| w.hwnd == g)) {
            self.game = self
                .windows
                .iter()
                .find(|w| Some(&w.exe) == self.cfg.last_exe.as_ref())
                .map(|w| w.hwnd);
        }
        // Output: the remembered monitor; else the first one that isn't the main screen.
        if self.output.as_ref().is_none_or(|o| !self.monitors.iter().any(|m| &m.device == o)) {
            self.output = self
                .monitors
                .iter()
                .find(|m| Some(&m.device) == self.cfg.output_device.as_ref())
                .or_else(|| self.monitors.iter().find(|m| !m.primary))
                .or(self.monitors.first())
                .map(|m| m.device.clone());
        }
    }

    /// Black or the owner's picture or animation over the output's desktop, as the settings say.
    fn cover_output(&mut self) {
        let picture = match self.cfg.idle {
            Idle::Picture => self.cfg.picture.clone(),
            _ => None,
        };
        // Only the monitor the owner chose, never the main one: with the capture card unplugged
        // `refresh` falls back to another monitor, which may be in use.
        let monitor = self
            .monitors
            .iter()
            .find(|m| Some(&m.device) == self.cfg.output_device.as_ref())
            .filter(|m| self.cfg.idle != Idle::Desktop && !m.primary);
        let wanted = monitor.map(|m| (m.clone(), picture));
        if wanted == self.covered {
            return;
        }
        self.shared.cover.store(false, Ordering::Relaxed);
        // The old one goes first.
        self.cover = None;
        self.cover = wanted.as_ref().and_then(|(m, p)| cover::spawn(m, p.clone()));
        self.shared.cover.store(self.cover.is_some(), Ordering::Relaxed);
        self.covered = wanted;
    }

    fn idle_ui(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label("Išvestis be žaidimo");
            egui::ComboBox::from_id_salt("idle")
                .width(ui.available_width())
                .selected_text(self.cfg.idle.label())
                .show_ui(ui, |ui| {
                    for i in Idle::ALL {
                        ui.selectable_value(&mut self.cfg.idle, i, i.label());
                    }
                });
        })
        .response
        .on_hover_text("Ką rodo išvesties ekranas, kol žaidimo nėra arba jis sumažintas. Veikia, kol programa įjungta (ir tray'uje).");
        if self.cfg.idle == Idle::Picture {
            if let Some(answer) = self.picking.as_ref().map(|p| p.try_recv()) {
                match answer {
                    Err(mpsc::TryRecvError::Empty) => {}
                    Ok(Some(path)) => {
                        self.cfg.picture = Some(path);
                        self.picking = None;
                    }
                    _ => self.picking = None,
                }
            }
            ui.horizontal(|ui| {
                let button = egui::Button::new("Pasirinkti failą…");
                if ui.add_enabled(self.picking.is_none(), button).clicked() {
                    let (tx, rx) = mpsc::channel();
                    let ctx = ui.ctx().clone();
                    // Its own thread: the dialog waits for the owner.
                    std::thread::spawn(move || {
                        let _ = tx.send(sys::pick_picture());
                        ctx.request_repaint();
                    });
                    self.picking = Some(rx);
                }
                let name = self.cfg.picture.as_ref().and_then(|p| p.file_name());
                ui.add(egui::Label::new(name.map_or("nepasirinktas".into(), |n| n.to_string_lossy())).truncate());
            });
            if self.cover.as_ref().is_some_and(|c| c.failed()) {
                ui.colored_label(WARN, "Nepavyko atidaryti failo – rodomas juodas ekranas.");
            }
        }
        if self.cfg.idle != Idle::Desktop && self.covered.is_none() {
            ui.colored_label(WARN, "Neveikia: pasirink išvesties ekraną (ne pagrindinį).");
        }
    }

    fn opts(&self) -> Opts {
        Opts {
            // Monitor capture would show the in-game box to the viewers: Auto stays on the window.
            mode: match self.cfg.capture_mode {
                CaptureMode::Auto if self.cfg.hud => CaptureMode::Window,
                mode => mode,
            },
            client_only: self.cfg.client_only,
            hdr: self.cfg.hdr,
            cursor: self.cfg.cursor,
            scale: self.cfg.scale,
            crop: self.cfg.crop,
            hud_corner: self.cfg.hud_corner,
            hud_offset: self.cfg.hud_offset,
            hud_people: self.cfg.hud_people,
            chat_secs: self.cfg.chat_secs,
        }
    }

    /// Start with the picked window, or wait for the last game when none is picked.
    fn start(&mut self, ctx: &egui::Context) {
        let picked = self.windows.iter().find(|w| Some(w.hwnd) == self.game).cloned();
        let Some(exe) = picked.as_ref().map(|w| w.exe.clone()).or_else(|| self.cfg.last_exe.clone()) else {
            return;
        };
        let Some(out) = self.monitors.iter().find(|m| Some(&m.device) == self.output.as_ref()).cloned() else {
            return;
        };
        self.cfg.output_device = Some(out.device.clone());
        self.now_showing(&exe);
        if let Ok(mut p) = self.shared.pick.lock() {
            *p = None;
        }
        if let Ok(mut o) = self.shared.opts.lock() {
            *o = self.opts();
        }
        let params = Params {
            exe,
            hint: picked.map(|w| w.hwnd),
            left: out.left,
            top: out.top,
            width: out.width,
            height: out.height,
        };
        self.worker = Some(projector::spawn(params, self.shared.clone(), ctx.clone()));
        if self.cfg.minimize_on_start {
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
        }
    }

    /// Remember the game and name it in the status line.
    fn now_showing(&mut self, exe: &str) {
        self.cfg.last_exe = Some(exe.into());
        let out = self.output.as_deref().unwrap_or_default();
        self.showing = format!("{exe} → {}", out.trim_start_matches(r"\\.\"));
    }

    /// While running: show this window instead, without a restart.
    fn switch_to(&mut self, w: &GameWindow) {
        let shown = self.shared.game.load(Ordering::Relaxed) == w.hwnd;
        if let Ok(mut p) = self.shared.pick.lock() {
            // Already on: only take back a pick that hasn't been acted on yet.
            *p = (!shown).then(|| (w.exe.clone(), w.hwnd));
        }
        self.now_showing(&w.exe);
    }

    fn stop(&mut self) {
        self.shared.stop.store(true, Ordering::SeqCst);
        if let Some(w) = self.worker.take() {
            let _ = w.join();
        }
    }

    fn settings_ui(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label("Fiksavimas");
            egui::ComboBox::from_id_salt("capture_mode")
                .width(ui.available_width())
                .selected_text(self.cfg.capture_mode.label())
                .show_ui(ui, |ui| {
                    for m in CaptureMode::ALL {
                        ui.selectable_value(&mut self.cfg.capture_mode, m, m.label());
                    }
                });
        })
        .response
        .on_hover_text("Auto: kai žaidimas užima visą ekraną, fiksuojamas monitorius (patikimiau). Monitoriaus fiksavimas rodo ir kitus langus tame ekrane.");
        ui.checkbox(&mut self.cfg.client_only, "Be lango rėmelio (tik žaidimo vaizdas)");
        ui.checkbox(&mut self.cfg.hdr, "HDR žaidimus rodyti kaip SDR (kai HDR įjungtas)");
        ui.horizontal(|ui| {
            ui.label("Mastelis");
            egui::ComboBox::from_id_salt("scale")
                .width(ui.available_width())
                .selected_text(self.cfg.scale.label())
                .show_ui(ui, |ui| {
                    for s in Scale::ALL {
                        ui.selectable_value(&mut self.cfg.scale, s, s.label());
                    }
                });
        });
        ui.horizontal(|ui| {
            ui.label("Apkirpti px");
            let c = &mut self.cfg.crop;
            ui.add(egui::DragValue::new(&mut c.left).prefix("K ").range(0..=4000))
                .on_hover_text("Kairė");
            ui.add(egui::DragValue::new(&mut c.top).prefix("V ").range(0..=4000))
                .on_hover_text("Viršus");
            ui.add(egui::DragValue::new(&mut c.right).prefix("D ").range(0..=4000))
                .on_hover_text("Dešinė");
            ui.add(egui::DragValue::new(&mut c.bottom).prefix("A ").range(0..=4000))
                .on_hover_text("Apačia");
            if ui.small_button("0").on_hover_text("Be apkirpimo").clicked() {
                *c = Default::default();
            }
        });
        ui.horizontal(|ui| {
            ui.checkbox(&mut self.cfg.cursor, "Rodyti kursorių");
            ui.checkbox(&mut self.cfg.minimize_on_start, "Sumažinti po Start");
        });
        ui.horizontal(|ui| {
            if ui
                .checkbox(&mut self.cfg.hud, "Langelis virš žaidimo")
                .on_hover_text(
                    "Matai tik tu: Auto režime tada fiksuojamas tik žaidimo langas. Su „Visas monitorius“ langelį matys ir žiūrovai.",
                )
                .changed()
            {
                self.hud = if self.cfg.hud {
                    hud::spawn(self.shared.clone(), self.twitch.clone())
                } else {
                    None
                };
            }
            ui.add_enabled_ui(self.cfg.hud, |ui| {
                egui::ComboBox::from_id_salt("hud_corner")
                    .width(ui.available_width())
                    .selected_text(if self.cfg.hud_offset.is_some() {
                        "Nutempta vieta"
                    } else {
                        self.cfg.hud_corner.label()
                    })
                    .show_ui(ui, |ui| {
                        for c in Corner::ALL {
                            let here = self.cfg.hud_offset.is_none() && self.cfg.hud_corner == c;
                            if ui.selectable_label(here, c.label()).clicked() {
                                self.cfg.hud_corner = c;
                                self.cfg.hud_offset = None;
                            }
                        }
                    });
            });
        });
        ui.add_enabled_ui(self.cfg.hud, |ui| {
            let editing = self.shared.hud_edit.load(Ordering::Relaxed);
            let label = if editing {
                "✔ Palikti čia"
            } else {
                "Nutempti langelį į kitą vietą"
            };
            if ui
                .add(egui::Button::selectable(editing, label))
                .on_hover_text("Langelis pasirodo žaidimo ekrane. Nutempk jį pele, tada spausk „Palikti čia“.")
                .clicked()
            {
                self.shared.hud_edit.store(!editing, Ordering::Relaxed);
            }
            ui.horizontal(|ui| {
                ui.label("Chat'o žinutė matosi");
                ui.add(egui::DragValue::new(&mut self.cfg.chat_secs).suffix(" s").range(3..=300));
                ui.checkbox(&mut self.cfg.hud_people, "Rodyti, kas chat'e");
            });
        });
        self.idle_ui(ui);
        self.song_ui(ui);
        ui.checkbox(&mut self.cfg.start_on_launch, "Atsidarius programai iškart Start (laukia žaidimo)");
        if ui.checkbox(&mut self.cfg.tray, "Ikona tray'uje (sumažinus slepiasi ten)").changed() {
            self.tray = if self.cfg.tray { tray::spawn(self.shared.clone()) } else { None };
        }
        let mut autostart = self.autostart;
        if ui.checkbox(&mut autostart, "Paleisti kartu su Windows (į tray)").changed() {
            match sys::set_autostart(autostart) {
                Ok(()) => {
                    self.autostart = autostart;
                    self.autostart_err = None;
                }
                Err(e) => self.autostart_err = Some(e),
            }
        }
        if let Some(e) = &self.autostart_err {
            ui.small(RichText::new(e).color(WARN));
        }
        ui.separator();
        self.update_ui(ui);
    }

    fn song_ui(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label("Kas groja – į stream kompiuterį");
            ui.add(
                egui::TextEdit::singleline(&mut self.cfg.song_to)
                    .hint_text("vardas.local arba IP")
                    .desired_width(ui.available_width()),
            )
            .on_hover_text(
                "Dainos pavadinimas iš naršyklės ar grotuvo siunčiamas ten veikiančiam „Apex Watcher“, ir tik kol atidaryta scena „Music“. \
                 Ten pat siunčiami žiūrovų pirkimai už „Twitch“ taškus. Tuščia – išjungta.",
            );
        });
        let (text, color) = match self.song.state() {
            song::State::Off => return,
            song::State::Searching => ("Ieškoma stream kompiuterio…", WARN),
            song::State::Connected => ("Stream kompiuteris prijungtas", OK),
        };
        ui.small(RichText::new(text).color(color));
    }

    fn update_ui(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Versija").strong());
            ui.label(update::version());
        });
        let ci = update::REPO.is_some() && update::BUILD.is_some();
        ui.add_enabled(
            ci,
            egui::Checkbox::new(&mut self.cfg.auto_update, "Atnaujinti automatiškai iš GitHub"),
        )
        .on_hover_text("Tikrina kas 6 val. Naują versiją įdiegia, kai projektorius neveikia ir langas paslėptas tray'uje.");
        let phase = self.updater.phase();
        let (text, color) = match &phase {
            update::Phase::Off(why) => (format!("Atnaujinimai: {why}"), Color32::GRAY),
            update::Phase::Checking => ("Tikrinama…".into(), Color32::GRAY),
            update::Phase::UpToDate => ("Naujausia versija".into(), OK),
            update::Phase::Downloading(t) => (format!("Parsisiunčiama {t}…"), Color32::GRAY),
            update::Phase::Ready(t) => (format!("{t} paruošta – įsijungs persikrovus"), OK),
            update::Phase::Error(e) => (format!("Atnaujinimas: {e}"), WARN),
        };
        ui.small(RichText::new(text).color(color));
        ui.horizontal(|ui| {
            let busy = matches!(phase, update::Phase::Checking | update::Phase::Downloading(_));
            if ui
                .add_enabled(ci && !busy && self.cfg.auto_update, egui::Button::new("Tikrinti dabar"))
                .clicked()
            {
                self.updater.poke.store(true, Ordering::SeqCst);
            }
            if matches!(phase, update::Phase::Ready(_)) {
                let can = !self.running();
                if ui
                    .add_enabled(can, egui::Button::new("Perkrauti dabar"))
                    .on_disabled_hover_text("Pirma sustabdyk projektorių")
                    .clicked()
                {
                    self.cfg.save();
                    update::restart(false);
                }
            }
        });
        if ci {
            ui.horizontal(|ui| {
                ui.label("GitHub token");
                ui.add(
                    egui::TextEdit::singleline(&mut self.cfg.github_token)
                        .password(true)
                        .hint_text("tik privačiam repo")
                        .desired_width(ui.available_width()),
                );
            });
        }
    }

    fn twitch_running(&self) -> bool {
        self.twitch.running.load(Ordering::SeqCst)
    }

    fn twitch_connect(&mut self, ctx: &egui::Context) {
        if !self.twitch_running() {
            // The thread runs on its own; stopping it only sets a flag (it notices within seconds).
            let _ = twitch::spawn(self.twitch.clone(), ctx.clone());
        }
    }

    fn twitch_ui(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let phase = self.twitch.phase();
        // Remember to reconnect next time once it works.
        if matches!(phase, Phase::Live { .. }) && !self.twitch.stop.load(Ordering::SeqCst) {
            self.cfg.twitch_auto = true;
        }
        match &phase {
            Phase::Off => {
                ui.label("Neprisijungta. Chat'as ir žiūrovai rodomi langelyje virš žaidimo.");
            }
            Phase::Code { user_code, uri } => {
                ui.label("Patvirtink naršyklėje (atsidarė automatiškai) šiuo kodu:");
                ui.label(RichText::new(user_code).size(26.0).strong().monospace());
                if ui.link("Atidaryti dar kartą").clicked() {
                    sys::open_url(uri);
                }
            }
            Phase::Connecting => {
                ui.label("Jungiamasi…");
            }
            Phase::Live { login, problem } => {
                ui.colored_label(OK, format!("● {login} · {}", self.twitch.feed.summary()));
                let people = self.twitch.feed.people(30);
                if !people.is_empty() {
                    ui.small(people);
                }
                if let Some(p) = problem {
                    ui.small(RichText::new(format!("⚠ {p}")).color(WARN));
                }
            }
            Phase::Error(e) => {
                ui.colored_label(WARN, e);
            }
        }
        for l in self.twitch.feed.recent(self.cfg.chat_secs, 3) {
            ui.horizontal_wrapped(|ui| {
                let [r, g, b] = l.color;
                ui.label(RichText::new(&l.name).strong().color(Color32::from_rgb(r, g, b)));
                ui.label(&l.text);
            });
        }
        ui.horizontal(|ui| {
            if self.twitch_running() {
                if ui.button("Atsijungti").clicked() {
                    self.twitch.stop.store(true, Ordering::SeqCst);
                    self.cfg.twitch_auto = false;
                }
            } else {
                if ui.button("Prisijungti su Twitch").clicked() {
                    self.twitch_connect(&ctx);
                }
                if ui
                    .button("Pamiršti paskyrą")
                    .on_hover_text("Ištrina išsaugotą prisijungimą")
                    .clicked()
                {
                    twitch::sign_out();
                    self.cfg.twitch_auto = false;
                }
            }
            if ui.button("Bandomoji žinutė").clicked() {
                self.twitch.feed.push(chat::line(
                    "GMark",
                    "#1E88E5",
                    "Bandomoji žinutė 😀 taip atrodys chat'as virš žaidimo",
                ));
                let follow = serde_json::json!({ "user_name": "GMark" });
                if let Some(event) = chat::from_event("channel.follow", &follow) {
                    self.twitch.feed.push(event);
                }
            }
        });
    }
}

impl Drop for App {
    fn drop(&mut self) {
        self.twitch.stop.store(true, Ordering::SeqCst);
        self.stop();
        if self.cfg != self.saved {
            self.cfg.save();
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if std::mem::take(&mut self.twitch_autostart) {
            self.twitch_connect(&ctx);
        }
        if std::mem::take(&mut self.start_hidden) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
        }
        // Minimised with a tray icon: hide to the tray (the icon brings it back).
        if self.tray.is_some() && ctx.input(|i| i.viewport().minimized) == Some(true) {
            sys::hide_main_window();
        }
        if std::mem::take(&mut self.start_now) && !self.running() {
            self.start(&ctx);
        }
        // The in-game box was dragged somewhere: into the settings, and only then forgotten.
        let spot = self.shared.hud_spot.lock().ok().and_then(|s| *s);
        if let Some((corner, offset)) = spot {
            self.cfg.hud_corner = corner;
            self.cfg.hud_offset = Some(offset);
        }
        // Settings apply live; remember them.
        if let Ok(mut o) = self.shared.opts.lock() {
            *o = self.opts();
        }
        if spot.is_some()
            && let Ok(mut s) = self.shared.hud_spot.lock()
            && *s == spot
        {
            *s = None;
        }
        self.cover_output();
        // The button to finish dragging is gone: back to clicks going through the box.
        if ctx.input(|i| i.viewport().minimized) == Some(true) || !self.cfg.hud {
            self.shared.hud_edit.store(false, Ordering::Relaxed);
        }
        if self.cfg != self.saved {
            self.cfg.save();
            self.saved = self.cfg.clone();
        }
        self.song.set_address(&self.cfg.song_to);
        self.updater.enabled.store(self.cfg.auto_update, Ordering::SeqCst);
        if let Ok(mut t) = self.updater.token.lock()
            && *t != self.cfg.github_token
        {
            t.clone_from(&self.cfg.github_token);
        }
        let running = self.running();
        let now = ctx.input(|i| i.time);
        // While running only when the window is in use: nothing extra during the game.
        let in_use = !running || ctx.input(|i| i.viewport().focused) == Some(true);
        if in_use && now - self.last_refresh > 2.0 {
            self.refresh();
            self.last_refresh = now;
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(if running { 500 } else { 2000 }));

        // Bottom: options, the button, status.
        egui::Panel::bottom("controls").show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
            ui.add_space(6.0);
            if let (Some(g), Some(o)) = (self.game, &self.output)
                && sys::monitor_of(g).as_ref() == Some(o)
            {
                ui.colored_label(WARN, "⚠ Žaidimas yra tame pačiame ekrane kaip išvestis – jis bus uždengtas.");
            }
            egui::CollapsingHeader::new(RichText::new("Nustatymai").strong())
                .default_open(false)
                .show(ui, |ui| self.settings_ui(ui));

            let can_start = (self.game.is_some() || self.cfg.last_exe.is_some()) && self.output.is_some();
            let (label, fill) = if running {
                ("■  Stop", Color32::from_rgb(0xC0, 0x39, 0x2B))
            } else {
                ("▶  Start", Color32::from_rgb(0x1E, 0x88, 0xE5))
            };
            let button = egui::Button::new(RichText::new(label).size(20.0).color(Color32::WHITE))
                .fill(fill)
                .min_size(vec2(ui.available_width(), 48.0));
            if ui.add_enabled(running || can_start, button).clicked() {
                if running {
                    self.stop();
                } else {
                    self.start(&ctx);
                }
            }

            let status = self.shared.status.lock().map(|s| s.clone()).unwrap_or_default();
            let line = if running {
                format!("● {} · {}", status, self.showing)
            } else if status.is_empty() {
                "Pasirink žaidimą ir spausk Start (arba dukart spustelk žaidimą).".into()
            } else {
                status
            };
            ui.label(line);
            if running {
                ui.label(RichText::new(self.shared.stats()).monospace()).on_hover_text(
                    "fps: nauji žaidimo kadrai per sekundę. Praleista: kadrai, kuriuos pakeitė naujesnis dar nenupiešus. \
                         Vėlavimas: nuo kadro užfiksavimo iki jo nupiešimo išvestyje.",
                );
            }
            let prio = match self.gpu_priority {
                Some(p) => format!("GPU prioritetas: {p}"),
                None => "GPU prioritetas nenustatytas – paleisk kaip administratorius".into(),
            };
            ui.small(RichText::new(prio).color(if self.gpu_priority.is_some() { Color32::GRAY } else { WARN }));

            ui.separator();
            egui::CollapsingHeader::new(RichText::new("Twitch chat'as").strong())
                .default_open(true)
                .show(ui, |ui| self.twitch_ui(ui));
            ui.add_space(4.0);
        });

        // Top: output monitor and the game list (fills the rest).
        egui::CentralPanel::default().show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
            ui.label(RichText::new("Išvestis (į capture kortą)").strong());
            let out_label = self
                .monitors
                .iter()
                .enumerate()
                .find(|(_, m)| Some(&m.device) == self.output.as_ref())
                .map(|(i, m)| m.label(i))
                .unwrap_or_else(|| "—".into());
            ui.add_enabled_ui(!running, |ui| {
                egui::ComboBox::from_id_salt("output")
                    .width(ui.available_width())
                    .selected_text(out_label)
                    .show_ui(ui, |ui| {
                        for (i, m) in self.monitors.iter().enumerate() {
                            if ui.selectable_value(&mut self.output, Some(m.device.clone()), m.label(i)).clicked() {
                                self.cfg.output_device = Some(m.device.clone());
                            }
                        }
                    });
            });

            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new("Žaidimas").strong());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("⟳").on_hover_text("Atnaujinti sąrašą").clicked() {
                        self.refresh();
                    }
                    ui.add(
                        egui::TextEdit::singleline(&mut self.filter)
                            .hint_text("Ieškoti…")
                            .desired_width(160.0),
                    );
                });
            });
            let filter = self.filter.to_lowercase();
            let mut start_now = false;
            let mut clicked: Option<GameWindow> = None;
            egui::Frame::group(ui.style()).show(ui, |ui| {
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    for w in &self.windows {
                        if !filter.is_empty() && !w.title.to_lowercase().contains(&filter) && !w.exe.to_lowercase().contains(&filter) {
                            continue;
                        }
                        let selected = self.game == Some(w.hwnd);
                        let last = Some(&w.exe) == self.cfg.last_exe.as_ref();
                        let text = RichText::new(format!("{}{}\n{}", if last { "★ " } else { "" }, w.title, w.exe));
                        // `min_size`, not `add_sized`: that one centres the text.
                        let r = ui.add(egui::Button::selectable(selected, text).min_size(vec2(ui.available_width(), 34.0)));
                        if r.clicked() {
                            clicked = Some(w.clone());
                        }
                        start_now |= r.double_clicked();
                    }
                    if self.windows.is_empty() {
                        ui.label("Nerasta langų. Paleisk žaidimą ir spausk ⟳.");
                    }
                });
            });
            if let Some(w) = clicked {
                self.game = Some(w.hwnd);
                if running {
                    self.switch_to(&w);
                }
            }
            if start_now && !running {
                self.start(&ctx);
            }
        });
    }
}
