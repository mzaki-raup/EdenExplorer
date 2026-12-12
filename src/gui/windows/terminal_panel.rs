//! The terminal pane docked under the file view: one or more shells per
//! tab (Command Prompt, PowerShell, PowerShell 7, Git Bash, WSL distros,
//! ...), each in its own session tab, drawn from `core::terminal`'s screen
//! grid. Inside a WSL distribution (`\\wsl$\Ubuntu`) it moves beside the
//! files instead, running that distribution's shell, which can follow the
//! folder shown on the left (the WSL layout). While it has keyboard focus every key goes to the shell (the main
//! window hands it the frame's key events before anything else sees them).

use crate::core::terminal::{Mods, TermKey, TerminalSession, default_color, key_bytes};
use crate::core::terminal_shells::{self, ShellKind, ShellProfile};
use crate::gui::i18n::I18n;
use crate::gui::theme::ThemePalette;
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Line, Point, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::term::TermMode;
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::color::Colors;
use alacritty_terminal::vte::ansi::{Color, CursorShape, NamedColor, Rgb};
use eframe::egui;
use egui_phosphor::regular;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

const MIN_HEIGHT: f32 = 120.0;
const MIN_WIDTH: f32 = 260.0;
const SPLITTER: f32 = 6.0;
const HEADER: f32 = 30.0;
const PAD: f32 = 6.0;

/// The shells running in one tab's pane.
#[derive(Default)]
struct Panel {
    sessions: Vec<TerminalSession>,
    active: usize,
    error: Option<String>,
    /// Wheel movement not yet turned into whole lines.
    scroll: f32,
    /// Auto-scroll from a selection dragged past the edge, not yet whole lines.
    drag_scroll: f32,
}

/// What the pane asks the main window to do.
#[derive(Default)]
pub struct PanelAction {
    /// The pane is being resized to this height.
    pub new_height: Option<f32>,
    /// The side pane (WSL layout) is being resized to this width.
    pub new_width: Option<f32>,
    /// Turn Follow Folder on or off.
    pub toggle_follow: bool,
    /// Save the settings (a resize ended or the default shell changed).
    pub persist: bool,
    /// Make this shell the one new terminals start with.
    pub set_default_shell: Option<String>,
    pub open_external: bool,
}

/// Where the pane goes and what it runs.
#[derive(Clone, Debug, Default)]
pub struct PaneLayout {
    /// Beside the files (on the right) instead of under them.
    pub side: bool,
    /// The WSL distribution the folder is in (WSL layout).
    pub wsl: Option<String>,
    /// The shell changes to each folder opened on the left.
    pub follow: bool,
}

#[derive(Default)]
pub struct TerminalPanels {
    panels: HashMap<u64, Panel>,
    /// Tabs whose pane is showing (shells keep running while hidden).
    open: HashSet<u64>,
    /// The terminal had keyboard focus at the end of the last frame.
    focused: bool,
    /// Key events taken for the terminal at the start of this frame.
    input: Vec<egui::Event>,
    /// The toggle shortcut was pressed while the terminal had focus.
    pub toggle_requested: bool,
    /// Focus the terminal once it's drawn (just opened).
    focus_next: bool,
    /// Fingerprint of the open tabs when shells were last matched to them.
    tabs_seen: u64,
    /// The fonts already hold the terminal font family.
    family_ready: bool,
    /// The WSL distribution each tab's folder was in, last frame.
    wsl: HashMap<u64, String>,
    /// The server whose shell each tab's folder belongs to, last frame.
    remote_shell: HashMap<u64, u64>,
    /// Tabs whose pane opened by itself on entering WSL (and closes again
    /// on leaving it, unless the user toggled it meanwhile).
    auto_opened: HashSet<u64>,
    /// Shell (profile id) to bring up in a tab's pane once shells are known.
    want_profile: HashMap<u64, String>,
    /// The folder each tab's shell was last sent to (Follow Folder).
    followed: HashMap<u64, PathBuf>,
    /// The folder last drawn for, and where shells start for it.
    start_dir: Option<StartDir>,
    /// A shell asked for in a tab while that was still being found out.
    pending_start: HashMap<u64, ShellProfile>,
}

/// Where shells start for the folder on the left: the folder itself when the
/// local filesystem can open it, else the home folder.
///
/// Found on its own thread. Whether a path is a folder is one question to the
/// disk - a network round trip for a folder on a share, and seconds when the
/// server is slow to answer - and it was asked from here at every navigation
/// with the pane open, freezing the window for exactly that long.
struct StartDir {
    for_dir: PathBuf,
    /// `None` until the answer is in.
    usable: Option<PathBuf>,
    rx: crossbeam_channel::Receiver<PathBuf>,
}

impl StartDir {
    fn ask(dir: &Path) -> Self {
        let (tx, rx) = crossbeam_channel::bounded(1);
        let probe = dir.to_path_buf();
        std::thread::spawn(move || {
            if tx.send(usable_dir(&probe)).is_ok() {
                crate::gui::windows::windowsoverrides::request_repaint();
            }
        });
        Self { for_dir: dir.to_path_buf(), usable: None, rx }
    }

    fn known(&mut self) -> Option<PathBuf> {
        if self.usable.is_none() {
            self.usable = self.rx.try_recv().ok();
        }
        self.usable.clone()
    }
}

impl TerminalPanels {
    pub fn is_open(&self, tab: u64) -> bool {
        self.open.contains(&tab)
    }

    pub fn toggle(&mut self, tab: u64) {
        self.auto_opened.remove(&tab);
        if !self.open.remove(&tab) {
            self.open.insert(tab);
            self.focus_next = true;
        } else {
            self.focused = false;
        }
    }

    /// Called each frame with the WSL distribution the active tab's folder
    /// is in (`None` when it isn't, or the WSL layout is off). Entering one
    /// opens the pane with that distribution's shell; leaving it closes a
    /// pane that opened by itself (its shells keep running).
    pub fn track_wsl(&mut self, tab: u64, distro: Option<&str>) {
        if self.wsl.get(&tab).map(String::as_str) == distro {
            return;
        }
        match distro {
            Some(distro) => {
                self.wsl.insert(tab, distro.to_string());
                if self.open.insert(tab) {
                    self.auto_opened.insert(tab);
                }
                self.want_profile.insert(tab, format!("wsl:{distro}"));
            }
            None => {
                self.wsl.remove(&tab);
                self.want_profile.remove(&tab);
                if self.auto_opened.remove(&tab) {
                    self.open.remove(&tab);
                    self.focused = false;
                }
            }
        }
    }

    /// Called each frame with the connection id of the server whose shell
    /// this tab's folder belongs to (`None` when it is not on one, or the
    /// location has no shell). Entering one opens the pane beside the files;
    /// leaving closes a pane that opened by itself. Mirrors `track_wsl`,
    /// which does the same for a WSL distribution.
    pub fn track_remote_shell(&mut self, tab: u64, connection: Option<u64>) {
        if self.remote_shell.get(&tab).copied() == connection {
            return;
        }
        match connection {
            Some(id) => {
                self.remote_shell.insert(tab, id);
                if self.open.insert(tab) {
                    self.auto_opened.insert(tab);
                }
            }
            None => {
                self.remote_shell.remove(&tab);
                if self.auto_opened.remove(&tab) {
                    self.open.remove(&tab);
                    self.focused = false;
                }
            }
        }
    }

    /// Whether any tab has (or had) a terminal; nothing to maintain if not.
    pub fn has_sessions(&self) -> bool {
        !self.panels.is_empty()
    }

    /// Called each frame: ends the shells of closed tabs, handles what
    /// every shell reported (not just the one on screen, so nothing piles
    /// up), and tells each whether it's on screen (only those ask for
    /// repaints).
    pub fn maintain(&mut self, tabs: &[u64], active_tab: u64) {
        if self.panels.is_empty() {
            return;
        }
        // Tab ids are never reused, so a changed sum means tabs closed.
        let seen = tabs.iter().fold(tabs.len() as u64, |acc, id| acc.wrapping_mul(31).wrapping_add(*id));
        if seen != self.tabs_seen {
            self.tabs_seen = seen;
            self.panels.retain(|id, _| tabs.contains(id));
            self.open.retain(|id| tabs.contains(id));
            self.pending_start.retain(|id, _| tabs.contains(id));
            self.wsl.retain(|id, _| tabs.contains(id));
            self.auto_opened.retain(|id| tabs.contains(id));
            self.want_profile.retain(|id, _| tabs.contains(id));
            self.followed.retain(|id, _| tabs.contains(id));
        }
        for (&tab, panel) in self.panels.iter_mut() {
            let shown = tab == active_tab && self.open.contains(&tab);
            for (i, session) in panel.sessions.iter_mut().enumerate() {
                session.set_visible(shown && i == panel.active);
                session.poll_events(|text| {
                    crate::core::utils::clipboard::copy_text_to_clipboard(&text);
                });
            }
        }
    }

    /// Called first thing each frame: while the terminal has focus, takes
    /// the frame's keyboard events so no app shortcut or the file list
    /// reacts to them.
    pub fn capture_input(&mut self, ctx: &egui::Context) {
        if !self.focused {
            return;
        }
        use crate::core::keymap::{ShortcutAction, pressed};
        if ctx.input(|i| pressed(i, ShortcutAction::TerminalPane)) {
            self.toggle_requested = true;
        }
        ctx.input_mut(|i| {
            let mut kept = Vec::with_capacity(i.events.len());
            for event in i.events.drain(..) {
                match event {
                    egui::Event::Text(_)
                    | egui::Event::Key { .. }
                    | egui::Event::Copy
                    | egui::Event::Cut
                    | egui::Event::Paste(_)
                    | egui::Event::Ime(_) => self.input.push(event),
                    other => kept.push(other),
                }
            }
            i.events = kept;
            i.keys_down.clear();
        });
    }

    /// Height to keep for `tab`'s pane out of `available`, if it's open.
    pub fn reserved_height(&self, tab: u64, height: f32, available: f32) -> Option<f32> {
        self.is_open(tab).then(|| height.clamp(MIN_HEIGHT, (available - 160.0).max(MIN_HEIGHT)))
    }

    /// Width to keep for `tab`'s side pane out of `available`, if it's open.
    pub fn reserved_width(&self, tab: u64, width: f32, available: f32) -> Option<f32> {
        self.is_open(tab).then(|| width.clamp(MIN_WIDTH, (available - 320.0).max(MIN_WIDTH)))
    }

    /// Draws `tab`'s pane in `rect`. `dir` is where new shells start and
    /// where "Go To Current Folder" goes; `size` is the pane's height (or
    /// width beside the files); `wheel_lines` is how many lines one wheel
    /// notch scrolls (see `core::wheel`).
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &mut self,
        ui: &mut egui::Ui,
        rect: egui::Rect,
        tab: u64,
        dir: &Path,
        size: f32,
        layout: &PaneLayout,
        prefs: &crate::core::ui_prefs::TerminalPrefs,
        wheel_lines: u32,
        palette: &ThemePalette,
        i18n: &I18n,
    ) -> PanelAction {
        let mut action = PanelAction::default();
        let ctx = ui.ctx().clone();
        let shells = terminal_shells::shells({
            let ctx = ctx.clone();
            move || ctx.request_repaint()
        });
        let input = std::mem::take(&mut self.input);
        let panel = self.panels.entry(tab).or_default();
        let dark = ui.visuals().dark_mode;
        // Asked once per folder, in the background; `None` until it answers.
        if self.start_dir.as_ref().is_none_or(|start| start.for_dir != dir) {
            self.start_dir = Some(StartDir::ask(dir));
        }
        let start_dir = self.start_dir.as_mut().and_then(StartDir::known);

        // --- Splitter: drag to resize (the top edge, or the left one beside the files) ---
        let splitter = if layout.side {
            egui::Rect::from_min_size(rect.min, egui::vec2(SPLITTER, rect.height()))
        } else {
            egui::Rect::from_min_size(rect.min, egui::vec2(rect.width(), SPLITTER))
        };
        let resp = ui.interact(splitter, ui.id().with(("terminal_splitter", tab)), egui::Sense::drag());
        if resp.hovered() || resp.dragged() {
            ctx.set_cursor_icon(if layout.side {
                egui::CursorIcon::ResizeHorizontal
            } else {
                egui::CursorIcon::ResizeVertical
            });
        }
        let stroke = egui::Stroke::new(
            1.5,
            if resp.hovered() || resp.dragged() { palette.borders_active } else { palette.borders_default },
        );
        if layout.side {
            ui.painter().vline(splitter.center().x, rect.y_range(), stroke);
        } else {
            ui.painter().hline(rect.x_range(), splitter.center().y, stroke);
        }
        if resp.dragged() {
            if layout.side {
                action.new_width = Some(size - resp.drag_delta().x);
            } else {
                action.new_height = Some(size - resp.drag_delta().y);
            }
        }
        action.persist |= resp.drag_stopped();
        let content = if layout.side {
            egui::Rect::from_min_max(egui::pos2(splitter.right(), rect.top()), rect.max)
        } else {
            egui::Rect::from_min_max(egui::pos2(rect.left(), splitter.bottom()), rect.max)
        };

        // --- Header: session tabs, new shell, actions ---
        let header = egui::Rect::from_min_size(content.min, egui::vec2(content.width(), HEADER));
        let mut close_session = None;
        let mut start_profile: Option<ShellProfile> = None;
        let mut go_to_folder = false;
        let mut hide = false;
        let shell_waiting = self.pending_start.contains_key(&tab);
        ui.scope_builder(egui::UiBuilder::new().max_rect(header.shrink2(egui::vec2(6.0, 3.0))), |ui| {
            ui.horizontal_centered(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                ui.label(egui::RichText::new(regular::TERMINAL_WINDOW).color(palette.text_header_section));
                for (i, session) in panel.sessions.iter().enumerate() {
                    let selected = i == panel.active;
                    let label = format!("{} {}", session.profile.icon(), session.profile.name);
                    let mut text = egui::RichText::new(label).size(palette.text_size);
                    if session.exited.is_some() {
                        text = text.weak();
                    }
                    let tab_resp = ui.selectable_label(selected, text);
                    let tab_resp = match &session.title {
                        Some(title) => tab_resp.on_hover_text(title.as_str()),
                        None => tab_resp,
                    };
                    if tab_resp.clicked() {
                        panel.active = i;
                        self.focus_next = true;
                    }
                    if ui
                        .add(egui::Button::new(egui::RichText::new(regular::X).size(palette.tooltip_text_size)).frame(false))
                        .on_hover_text(i18n.tr("terminal_close_shell"))
                        .clicked()
                    {
                        close_session = Some(i);
                    }
                    ui.add_space(4.0);
                }
                let menu = egui::containers::menu::MenuButton::new(
                    egui::RichText::new(regular::PLUS).size(palette.text_size),
                )
                .ui(ui, |ui| match shells {
                    None => {
                        ui.weak(i18n.tr("terminal_finding_shells"));
                    }
                    Some([]) => {
                        ui.weak(i18n.tr("terminal_no_shells"));
                    }
                    Some(list) => {
                        let default_id = terminal_shells::default_shell(list, prefs.default_shell.as_deref()).map(|s| s.id.clone());
                        for profile in list {
                            let is_default = default_id.as_deref() == Some(profile.id.as_str());
                            let label = if is_default {
                                format!("{}  {}  ({})", profile.icon(), profile.name, i18n.tr("terminal_default"))
                            } else {
                                format!("{}  {}", profile.icon(), profile.name)
                            };
                            let item = ui.button(label);
                            if item.clicked() {
                                start_profile = Some(profile.clone());
                                ui.close();
                            }
                        }
                        ui.separator();
                        ui.menu_button(i18n.tr("terminal_set_default"), |ui| {
                            for profile in list {
                                let checked = default_id.as_deref() == Some(profile.id.as_str());
                                if ui.radio(checked, format!("{}  {}", profile.icon(), profile.name)).clicked() {
                                    action.set_default_shell = Some(profile.id.clone());
                                    action.persist = true;
                                    ui.close();
                                }
                            }
                        });
                    }
                });
                menu.0.on_hover_text(i18n.tr("terminal_new_shell"));
                // A shell that was asked for and is waiting for its start folder:
                // without this, choosing one on a slow share shows nothing at all
                // until the share answers.
                if shell_waiting {
                    ui.add(egui::Spinner::new().size(palette.text_size)).on_hover_text(i18n.tr("status_loading"));
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let icon_button = |ui: &mut egui::Ui, icon: &str, tip: String| {
                        ui.add(egui::Button::new(egui::RichText::new(icon).size(palette.text_size + 1.0)).frame(false))
                            .on_hover_text(tip)
                            .clicked()
                    };
                    let hide_icon = if layout.side { regular::CARET_RIGHT } else { regular::CARET_DOWN };
                    if icon_button(ui, hide_icon, i18n.tr("terminal_hide")) {
                        hide = true;
                    }
                    if icon_button(ui, regular::ARROW_SQUARE_OUT, i18n.tr("tooltip_open_terminal")) {
                        action.open_external = true;
                    }
                    if icon_button(ui, regular::FOLDER_OPEN, i18n.tr("terminal_go_to_folder")) {
                        go_to_folder = true;
                    }
                    if layout.wsl.is_some() {
                        let (icon, tip) = if layout.follow {
                            (regular::LINK, "terminal_follow_on")
                        } else {
                            (regular::LINK_BREAK, "terminal_follow_off")
                        };
                        if icon_button(ui, icon, i18n.tr(tip)) {
                            action.toggle_follow = true;
                            action.persist = true;
                        }
                    }
                });
            });
        });
        if hide {
            self.open.remove(&tab);
            self.focused = false;
            return action;
        }
        if let Some(i) = close_session {
            panel.sessions.remove(i);
            panel.active = panel.active.min(panel.sessions.len().saturating_sub(1));
            if panel.sessions.is_empty() {
                // The last shell closed: hide the pane too.
                self.open.remove(&tab);
                self.focused = false;
                return action;
            }
        }

        // --- Terminal body ---
        let body = egui::Rect::from_min_max(egui::pos2(content.left(), header.bottom()), content.max);
        let bg = term_background(dark, palette);
        ui.painter().rect_filled(body.shrink(2.0), palette.medium_radius, bg);
        // The terminal font family (see `fonts::apply_custom_font_definitions`);
        // plain monospace until the fonts have been rebuilt with it.
        let terminal_family = egui::FontFamily::Name(crate::core::utils::fonts::TERMINAL_FAMILY.into());
        // (`families()` builds a list, so ask only until it's there.)
        self.family_ready = self.family_ready || ui.fonts_mut(|f| f.families().contains(&terminal_family));
        let family = if self.family_ready {
            terminal_family
        } else {
            egui::FontFamily::Monospace
        };
        let font = egui::FontId::new(prefs.font_size.clamp(8.0, 32.0), family);
        let cell_w = ui.fonts_mut(|f| f.glyph_width(&font, 'M')).max(1.0);
        let cell_h = ui.fonts_mut(|f| f.row_height(&font)).max(1.0);
        let inner = body.shrink(PAD);
        let cols = ((inner.width() / cell_w).floor() as u16).max(2);
        let rows = ((inner.height() / cell_h).floor() as u16).max(1);
        let cell = (cell_w.round() as u16, cell_h.round() as u16);
        let repaint: Arc<dyn Fn() + Send + Sync> = {
            let ctx = ctx.clone();
            Arc::new(move || ctx.request_repaint())
        };

        // Entering a WSL distribution brings up its shell (switching to it
        // if it's already running here).
        if start_profile.is_none()
            && let Some(list) = shells
            && let Some(id) = self.want_profile.remove(&tab)
        {
            match panel.sessions.iter().position(|s| s.profile.id == id && s.exited.is_none()) {
                Some(i) => panel.active = i,
                None => start_profile = list.iter().find(|p| p.id == id).cloned(),
            }
        }
        // A shell that was waiting for its start folder.
        if start_profile.is_none() && start_dir.is_some() {
            start_profile = self.pending_start.remove(&tab);
        }
        // A folder on a server that offers a shell runs *that server's*
        // shell, not a local one. Checked before the default below so
        // opening the pane on a remote folder never starts cmd.exe instead.
        // Only the id each frame; the connection itself is cloned once, and
        // only when a shell actually has to be started.
        let remote_shell = crate::core::remote::shell_connection_of(dir);
        if let Some(conn_id) = remote_shell {
            let id = format!("ssh:{conn_id}");
            match panel.sessions.iter().position(|s| s.profile.id == id) {
                // Already running (or ended, and waiting for Enter to be
                // restarted - not restarted from here, or a server that
                // refuses to connect would be retried every frame).
                Some(i) => panel.active = i,
                None => {
                    let Some(conn) = crate::core::remote::connection(conn_id) else {
                        return action;
                    };
                    let secret =
                        crate::core::remote::credentials::load(conn.id).unwrap_or_default();
                    let session = TerminalSession::start_ssh(
                        &conn,
                        secret,
                        cols,
                        rows,
                        cell,
                        repaint.clone(),
                        i18n.tr("terminal_ssh_connecting"),
                    );
                    panel.sessions.push(session);
                    panel.active = panel.sessions.len() - 1;
                    panel.error = None;
                    self.focus_next = true;
                }
            }
            start_profile = None;
            self.pending_start.remove(&tab);
        }

        // Start a shell: the picked one, or the default when the pane is empty.
        if remote_shell.is_none()
            && start_profile.is_none()
            && panel.sessions.is_empty()
            && panel.error.is_none()
            && let Some(list) = shells
        {
            start_profile = terminal_shells::default_shell(list, prefs.default_shell.as_deref()).cloned();
        }
        if let Some(profile) = start_profile {
            match &start_dir {
                // Where it starts isn't known yet: it starts when it is.
                None => {
                    self.pending_start.insert(tab, profile);
                }
                Some(start_dir) => {
                    self.followed.remove(&tab);
                    match TerminalSession::start(&profile, start_dir, cols, rows, cell, repaint.clone()) {
                        Ok(session) => {
                            panel.sessions.push(session);
                            panel.active = panel.sessions.len() - 1;
                            panel.error = None;
                            self.focus_next = true;
                        }
                        Err(err) => panel.error = Some(err),
                    }
                }
            }
        }

        let view_id = ui.id().with(("terminal_view", tab));
        let Some(session) = panel.sessions.get_mut(panel.active) else {
            let message = match (&panel.error, shells) {
                (Some(err), _) => err.clone(),
                (None, None) => i18n.tr("terminal_finding_shells"),
                (None, Some(_)) if self.pending_start.contains_key(&tab) => i18n.tr("status_loading"),
                (None, Some(_)) => i18n.tr("terminal_no_shells"),
            };
            ui.painter().text(
                inner.left_top(),
                egui::Align2::LEFT_TOP,
                message,
                egui::FontId::proportional(palette.text_size),
                ui.visuals().weak_text_color(),
            );
            if panel.error.is_some() {
                let retry = egui::Rect::from_min_size(inner.left_top() + egui::vec2(0.0, 24.0), egui::vec2(90.0, 24.0));
                if ui.put(retry, egui::Button::new(i18n.tr("terminal_try_again"))).clicked() {
                    panel.error = None;
                }
            }
            self.focused = false;
            return action;
        };
        session.resize(cols, rows, cell);

        // Follow Folder: the shell changes to each folder opened on the left
        // (not while a full-screen program like vim or less runs).
        //
        // A server's shell follows the *remote* path, which `start_dir` is
        // not: `usable_dir` turns a location the local filesystem cannot
        // open into the home folder, which would send the shell somewhere
        // unrelated on every navigation.
        let follows = matches!(
            session.profile.kind,
            ShellKind::Wsl(_) | ShellKind::Ssh(_)
        );
        let is_wsl = matches!(session.profile.kind, ShellKind::Wsl(_));
        // (A WSL shell follows once the folder has been checked.)
        let follow_dir = if is_wsl { start_dir.clone() } else { Some(dir.to_path_buf()) };
        if follows
            && session.exited.is_none()
            && let Some(follow_dir) = follow_dir
        {
            let last = self.followed.insert(tab, follow_dir.clone());
            if layout.follow
                && (!is_wsl || layout.wsl.is_some())
                && last.as_ref().is_some_and(|last| *last != follow_dir)
                && !session.term.lock().mode().contains(TermMode::ALT_SCREEN)
            {
                // Empty when the folder belongs to some other connection:
                // better to stay put than send the shell somewhere random.
                let cd = session.profile.cd_command(&follow_dir);
                if !cd.is_empty() {
                    session.write(cd.into_bytes());
                }
            }
        }

        // Focus: click to focus, click elsewhere to leave.
        let resp = ui.interact(body, view_id, egui::Sense::click_and_drag());
        if self.focus_next || resp.clicked() || resp.drag_started() {
            ui.memory_mut(|m| m.request_focus(view_id));
            self.focus_next = false;
        }
        let pressed_outside = ui.input(|i| {
            i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|p| !body.contains(p))
        });
        if pressed_outside && ui.memory(|m| m.has_focus(view_id)) {
            ui.memory_mut(|m| m.surrender_focus(view_id));
        }
        let focused = ui.memory(|m| m.has_focus(view_id));
        if focused {
            ui.memory_mut(|m| {
                m.set_focus_lock_filter(
                    view_id,
                    egui::EventFilter { tab: true, horizontal_arrows: true, vertical_arrows: true, escape: true },
                )
            });
        }
        self.focused = focused;

        // Keys.
        if focused {
            if session.exited.is_some() {
                // Enter restarts an ended shell.
                let enter = input.iter().any(|e| matches!(e, egui::Event::Key { key: egui::Key::Enter, pressed: true, .. }));
                if enter {
                    let profile = session.profile.clone();
                    // A server's shell has no local program to launch, so it
                    // cannot go through `start` - that would try to run an
                    // empty path.
                    if let ShellKind::Ssh(id) = profile.kind {
                        if let Some(conn) = crate::core::remote::connection(id) {
                            let secret =
                                crate::core::remote::credentials::load(id).unwrap_or_default();
                            *session = TerminalSession::start_ssh(
                                &conn,
                                secret,
                                cols,
                                rows,
                                cell,
                                repaint,
                                i18n.tr("terminal_ssh_connecting"),
                            );
                        }
                    } else {
                        // (Enter pressed before the folder has been
                        // checked restarts it in the home folder.)
                        let start_dir = start_dir.clone().unwrap_or_else(home_dir);
                        match TerminalSession::start(&profile, &start_dir, cols, rows, cell, repaint)
                        {
                            Ok(new) => *session = new,
                            Err(err) => panel.error = Some(err),
                        }
                    }
                    return action;
                }
            } else {
                handle_keys(session, input);
            }
        }
        if go_to_folder && session.exited.is_none() {
            // Not checked yet: go where was asked, and let the shell say so
            // if it can't.
            let target = start_dir.as_deref().unwrap_or(dir);
            session.write(session.profile.cd_command(target).into_bytes());
            ui.memory_mut(|m| m.request_focus(view_id));
        }

        // Mouse: wheel scrolls back, drag selects, right-click menu.
        handle_mouse(ui, &resp, session, &mut panel.scroll, &mut panel.drag_scroll, inner, cell_w, cell_h, wheel_lines);

        let exited_text = session
            .exited
            .map(|code| format!("{} {code}. {}", i18n.tr("terminal_exited"), i18n.tr("terminal_restart_hint")));
        draw_grid(ui, &session.term, exited_text, inner, &font, cell_w, cell_h, dark, focused, palette);
        action
    }
}

fn usable_dir(dir: &Path) -> PathBuf {
    if dir.is_dir() { dir.to_path_buf() } else { home_dir() }
}

fn home_dir() -> PathBuf {
    dirs::home_dir().unwrap_or_else(|| PathBuf::from(r"C:\"))
}

fn term_background(dark: bool, palette: &ThemePalette) -> egui::Color32 {
    if dark { egui::Color32::from_rgb(12, 12, 14) } else { palette.input_field_bg }
}

fn to_color32(rgb: Rgb) -> egui::Color32 {
    egui::Color32::from_rgb(rgb.r, rgb.g, rgb.b)
}

fn resolve(color: Color, colors: &Colors, dark: bool) -> Rgb {
    match color {
        Color::Spec(rgb) => rgb,
        Color::Named(name) => colors[name].unwrap_or_else(|| default_color(name as usize, dark)),
        Color::Indexed(i) => colors[i as usize].unwrap_or_else(|| default_color(i as usize, dark)),
    }
}

fn map_key(key: egui::Key) -> Option<TermKey> {
    use egui::Key as K;
    Some(match key {
        K::Enter => TermKey::Enter,
        K::Backspace => TermKey::Backspace,
        K::Tab => TermKey::Tab,
        K::Escape => TermKey::Escape,
        K::ArrowUp => TermKey::Up,
        K::ArrowDown => TermKey::Down,
        K::ArrowRight => TermKey::Right,
        K::ArrowLeft => TermKey::Left,
        K::Home => TermKey::Home,
        K::End => TermKey::End,
        K::Insert => TermKey::Insert,
        K::Delete => TermKey::Delete,
        K::PageUp => TermKey::PageUp,
        K::PageDown => TermKey::PageDown,
        K::Space => TermKey::Space,
        K::F1 => TermKey::F(1),
        K::F2 => TermKey::F(2),
        K::F3 => TermKey::F(3),
        K::F4 => TermKey::F(4),
        K::F5 => TermKey::F(5),
        K::F6 => TermKey::F(6),
        K::F7 => TermKey::F(7),
        K::F8 => TermKey::F(8),
        K::F9 => TermKey::F(9),
        K::F10 => TermKey::F(10),
        K::F11 => TermKey::F(11),
        K::F12 => TermKey::F(12),
        other => {
            let name = other.name();
            let c = name.chars().next()?;
            if name.len() == 1 && c.is_ascii_alphabetic() {
                TermKey::Letter(c.to_ascii_lowercase())
            } else {
                return None;
            }
        }
    })
}

fn copy_selection(session: &TerminalSession) -> bool {
    match session.term.lock().selection_to_string() {
        Some(text) if !text.is_empty() => crate::core::utils::clipboard::copy_text_to_clipboard(&text),
        _ => false,
    }
}

fn handle_keys(session: &mut TerminalSession, input: Vec<egui::Event>) {
    let app_cursor = session.term.lock().mode().contains(TermMode::APP_CURSOR);
    let to_bottom = |session: &TerminalSession| session.term.lock().scroll_display(Scroll::Bottom);
    for event in input {
        match event {
            egui::Event::Text(text) => {
                to_bottom(session);
                session.write(text.into_bytes());
            }
            egui::Event::Ime(egui::ImeEvent::Commit(text)) => {
                to_bottom(session);
                session.write(text.into_bytes());
            }
            // Ctrl+C copies the selection if there is one, otherwise it
            // interrupts the program as usual.
            egui::Event::Copy => {
                if !copy_selection(session) {
                    session.write(&b"\x03"[..]);
                }
                session.term.lock().selection = None;
            }
            egui::Event::Cut => session.write(&b"\x18"[..]),
            egui::Event::Paste(text) => {
                to_bottom(session);
                session.paste(&text);
            }
            egui::Event::Key { key, pressed: true, modifiers, .. } => {
                let mods = Mods { shift: modifiers.shift, alt: modifiers.alt, ctrl: modifiers.ctrl };
                // Ctrl+Shift+C / Ctrl+Shift+V: copy / paste, as in Windows Terminal.
                if mods.ctrl && mods.shift && key == egui::Key::C {
                    copy_selection(session);
                    continue;
                }
                if mods.ctrl && mods.shift && key == egui::Key::V {
                    if let Some(text) = crate::core::utils::clipboard::read_text_from_clipboard() {
                        session.paste(&text);
                    }
                    continue;
                }
                // Select All and Clear Scrollback used to live in the right-
                // click menu, which the right button now has better uses for.
                // Without these they would have no way in at all.
                if mods.ctrl && mods.shift && key == egui::Key::A {
                    let mut term = session.term.lock();
                    let top = Point::new(term.topmost_line(), Column(0));
                    let bottom = Point::new(term.bottommost_line(), term.last_column());
                    let mut selection = Selection::new(SelectionType::Simple, top, Side::Left);
                    selection.update(bottom, Side::Right);
                    term.selection = Some(selection);
                    continue;
                }
                // Ctrl+L on its own clears the screen (the shell handles it);
                // this also drops the scrollback, which nothing else does.
                if mods.ctrl && mods.shift && key == egui::Key::K {
                    let mut term = session.term.lock();
                    term.grid_mut().clear_history();
                    term.selection = None;
                    drop(term);
                    session.write(&b"\x0c"[..]);
                    continue;
                }
                // Shift+PageUp/PageDown scroll the history.
                if mods.shift && matches!(key, egui::Key::PageUp | egui::Key::PageDown) {
                    let lines = session.term.lock().screen_lines() as i32 - 1;
                    let delta = if key == egui::Key::PageUp { lines } else { -lines };
                    session.term.lock().scroll_display(Scroll::Delta(delta));
                    continue;
                }
                // Already sent as Copy/Cut/Paste events.
                let clipboard_key = (mods.ctrl && !mods.shift && matches!(key, egui::Key::C | egui::Key::X | egui::Key::V))
                    || (matches!(key, egui::Key::Insert) && (mods.shift || mods.ctrl));
                if clipboard_key {
                    continue;
                }
                let Some(term_key) = map_key(key) else { continue };
                // Letters only with Ctrl (typed letters arrive as text;
                // Ctrl+Alt is AltGr, which also types text).
                if matches!(term_key, TermKey::Letter(_)) && (!mods.ctrl || mods.alt) {
                    continue;
                }
                let mods = if matches!(term_key, TermKey::Letter(_)) { Mods { alt: false, ..mods } } else { mods };
                if let Some(bytes) = key_bytes(term_key, mods, app_cursor) {
                    to_bottom(session);
                    session.write(bytes);
                }
            }
            _ => {}
        }
    }
}

/// The grid cell under `pos`, and which half of it.
fn cell_at(pos: egui::Pos2, inner: egui::Rect, cell_w: f32, cell_h: f32, session: &TerminalSession) -> (Point, Side) {
    let term = session.term.lock();
    let cols = term.columns();
    let rows = term.screen_lines();
    let offset = term.grid().display_offset() as i32;
    drop(term);
    let x = ((pos.x - inner.left()) / cell_w).max(0.0);
    let y = ((pos.y - inner.top()) / cell_h).max(0.0);
    let col = (x.floor() as usize).min(cols.saturating_sub(1));
    let row = (y.floor() as usize).min(rows.saturating_sub(1));
    let side = if x.fract() < 0.5 { Side::Left } else { Side::Right };
    (Point::new(Line(row as i32 - offset), Column(col)), side)
}

#[allow(clippy::too_many_arguments)]
fn handle_mouse(
    ui: &mut egui::Ui,
    resp: &egui::Response,
    session: &mut TerminalSession,
    scroll: &mut f32,
    drag_scroll: &mut f32,
    inner: egui::Rect,
    cell_w: f32,
    cell_h: f32,
    wheel_lines: u32,
) {
    // Wheel: history, or arrow keys in full-screen programs that ask for it.
    // egui reports the wheel in points, `line_scroll_speed` of them per
    // notch (the file list's rows-per-notch, set in `MainWindow::ui`), so
    // the notches are recovered first and the terminal's own count applied.
    if resp.hovered() {
        let delta = ui.input(|i| i.smooth_scroll_delta.y);
        if delta != 0.0 {
            let per_notch = ui.ctx().options(|o| o.input_options.line_scroll_speed).max(1.0);
            *scroll += delta / per_notch * wheel_lines as f32;
            let lines = scroll.trunc() as i32;
            *scroll -= lines as f32;
            if lines != 0 {
                let mode = *session.term.lock().mode();
                if mode.contains(TermMode::ALT_SCREEN) && mode.contains(TermMode::ALTERNATE_SCROLL) {
                    let key = if lines > 0 { TermKey::Up } else { TermKey::Down };
                    let app_cursor = mode.contains(TermMode::APP_CURSOR);
                    for _ in 0..lines.unsigned_abs() {
                        if let Some(bytes) = key_bytes(key, Mods::default(), app_cursor) {
                            session.write(bytes);
                        }
                    }
                } else {
                    session.term.lock().scroll_display(Scroll::Delta(lines));
                }
            }
        }
    }

    // Selection: drag for characters, double-click a word, triple-click a line.
    // Shift moves the end of an existing selection to the pointer instead of
    // starting a new one, so it can be grown or shrunk from either a click
    // or a drag.
    let pointer = ui.input(|i| i.pointer.interact_pos());
    if let Some(pos) = pointer {
        let (point, side) = cell_at(pos, inner, cell_w, cell_h, session);
        let shift = ui.input(|i| i.modifiers.shift);
        let clicks = ui.input(|i| {
            if i.pointer.button_triple_clicked(egui::PointerButton::Primary) {
                3
            } else if i.pointer.button_double_clicked(egui::PointerButton::Primary) {
                2
            } else {
                0
            }
        });
        if resp.hovered() && clicks > 0 {
            let ty = if clicks == 3 { SelectionType::Lines } else { SelectionType::Semantic };
            session.term.lock().selection = Some(Selection::new(ty, point, side));
        } else if resp.drag_started_by(egui::PointerButton::Primary) {
            *drag_scroll = 0.0;
            let mut term = session.term.lock();
            match term.selection.as_mut() {
                Some(selection) if shift => selection.update(point, side),
                _ => {
                    drop(term);
                    // From where the button went down, not where the drag was noticed.
                    let origin = ui.input(|i| i.pointer.press_origin()).unwrap_or(pos);
                    let (start, start_side) = cell_at(origin, inner, cell_w, cell_h, session);
                    let mut selection = Selection::new(SelectionType::Simple, start, start_side);
                    selection.update(point, side);
                    session.term.lock().selection = Some(selection);
                }
            }
        } else if resp.dragged_by(egui::PointerButton::Primary) {
            // Dragged past the top or bottom: scroll the history so the
            // selection can keep going, faster the further out the pointer is.
            let past = if pos.y < inner.top() {
                inner.top() - pos.y
            } else if pos.y > inner.bottom() {
                inner.bottom() - pos.y
            } else {
                0.0
            };
            let (point, side) = if past != 0.0 {
                let dt = ui.input(|i| i.stable_dt).min(0.1);
                let lines_per_sec = 6.0 + past.abs() / cell_h * 10.0;
                *drag_scroll += past.signum() * lines_per_sec * dt;
                let lines = drag_scroll.trunc() as i32;
                *drag_scroll -= lines as f32;
                if lines != 0 {
                    session.term.lock().scroll_display(Scroll::Delta(lines));
                }
                // Keep frames coming while the pointer is held still out there.
                ui.ctx().request_repaint();
                // The edge row now shows different text than when `point`
                // was worked out.
                cell_at(pos, inner, cell_w, cell_h, session)
            } else {
                *drag_scroll = 0.0;
                (point, side)
            };
            if let Some(selection) = session.term.lock().selection.as_mut() {
                selection.update(point, side);
            }
        } else if resp.clicked() {
            let mut term = session.term.lock();
            match term.selection.as_mut() {
                Some(selection) if shift => selection.update(point, side),
                _ => term.selection = None,
            }
        }
    }

    // Right-click copies a selection, and pastes when there is none - what
    // PuTTY and most Windows terminals do, and the reason there is no
    // context menu here: in a terminal the right button earns more as a
    // one-press copy/paste than as a menu nobody reads twice.
    //
    // The selection survives to this point because every branch above only
    // reacts to the *primary* button.
    if resp.secondary_clicked() {
        if copy_selection(session) {
            // Dropping the highlight is the only sign the copy happened,
            // and it leaves the very next right-click free to paste.
            session.term.lock().selection = None;
        } else if let Some(text) = crate::core::utils::clipboard::read_text_from_clipboard() {
            session.term.lock().scroll_display(Scroll::Bottom);
            session.paste(&text);
        }
    }
}

/// Paints the visible screen: backgrounds, text in runs of the same style,
/// the selection, and the cursor.
#[allow(clippy::too_many_arguments)]
fn draw_grid<T: alacritty_terminal::event::EventListener>(
    ui: &mut egui::Ui,
    term: &alacritty_terminal::sync::FairMutex<alacritty_terminal::Term<T>>,
    exited_text: Option<String>,
    inner: egui::Rect,
    font: &egui::FontId,
    cell_w: f32,
    cell_h: f32,
    dark: bool,
    focused: bool,
    palette: &ThemePalette,
) {
    let painter = ui.painter().with_clip_rect(inner.expand(1.0));
    let term = term.lock();
    let content = term.renderable_content();
    let colors = content.colors;
    let offset = content.display_offset as i32;
    let selection = content.selection;
    let default_fg = to_color32(resolve(Color::Named(NamedColor::Foreground), colors, dark));
    let selection_bg = palette.row_selected_bg;
    let selection_fg = palette.item_viewer_row_text_selected;

    struct Run {
        row: i32,
        col: usize,
        text: String,
        fg: egui::Color32,
        italic: bool,
        underline: bool,
        strike: bool,
    }
    let flush = |run: &mut Option<Run>| {
        let Some(run) = run.take() else { return };
        if run.text.trim().is_empty() && !run.underline && !run.strike {
            return;
        }
        let stroke = |on: bool| if on { egui::Stroke::new(1.0, run.fg) } else { egui::Stroke::NONE };
        let mut job = egui::text::LayoutJob::default();
        job.append(
            &run.text,
            0.0,
            egui::TextFormat {
                font_id: font.clone(),
                color: run.fg,
                italics: run.italic,
                underline: stroke(run.underline),
                strikethrough: stroke(run.strike),
                ..Default::default()
            },
        );
        let galley = painter.layout_job(job);
        let pos = egui::pos2(inner.left() + run.col as f32 * cell_w, inner.top() + run.row as f32 * cell_h);
        painter.galley(pos, galley, run.fg);
    };
    let mut run: Option<Run> = None;

    for indexed in content.display_iter {
        let cell = indexed.cell;
        let point = indexed.point;
        let row = point.line.0 + offset;
        let col = point.column.0;
        if cell.flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) {
            continue;
        }
        let width = if cell.flags.contains(Flags::WIDE_CHAR) { 2 } else { 1 };
        let mut fg_color = cell.fg;
        // Bold text uses the bright variant of the 8 basic colors.
        if cell.flags.contains(Flags::BOLD)
            && let Color::Named(name) = fg_color
            && (name as usize) < 8
        {
            fg_color = Color::Indexed(name as u8 + 8);
        }
        let mut fg = to_color32(resolve(fg_color, colors, dark));
        let default_bg = matches!(cell.bg, Color::Named(NamedColor::Background)) && colors[NamedColor::Background].is_none();
        let mut bg = (!default_bg).then(|| to_color32(resolve(cell.bg, colors, dark)));
        if cell.flags.contains(Flags::DIM) {
            fg = fg.gamma_multiply(0.66);
        }
        if cell.flags.contains(Flags::INVERSE) {
            let old_bg = bg.unwrap_or_else(|| term_background(dark, palette));
            bg = Some(fg);
            fg = old_bg;
        }
        if selection.is_some_and(|s| s.contains(point)) {
            bg = Some(selection_bg);
            fg = selection_fg;
        }
        if cell.flags.contains(Flags::HIDDEN) {
            fg = egui::Color32::TRANSPARENT;
        }
        let cell_rect = egui::Rect::from_min_size(
            egui::pos2(inner.left() + col as f32 * cell_w, inner.top() + row as f32 * cell_h),
            egui::vec2(cell_w * width as f32, cell_h),
        );
        if let Some(bg) = bg {
            painter.rect_filled(cell_rect, 0.0, bg);
        }
        let italic = cell.flags.contains(Flags::ITALIC);
        let underline = cell.flags.intersects(Flags::ALL_UNDERLINES);
        let strike = cell.flags.contains(Flags::STRIKEOUT);
        let c = if cell.c == '\t' { ' ' } else { cell.c };
        let zerowidth = cell.zerowidth();
        // ASCII runs keep their columns in a monospace font; anything
        // wider (CJK, emoji, combining marks) is placed cell by cell.
        if c.is_ascii() && width == 1 && zerowidth.is_none() {
            let joins = run.as_ref().is_some_and(|r| {
                r.row == row
                    && r.col + r.text.len() == col
                    && r.fg == fg
                    && (r.italic, r.underline, r.strike) == (italic, underline, strike)
            });
            if joins {
                if let Some(r) = run.as_mut() {
                    r.text.push(c);
                }
            } else {
                flush(&mut run);
                run = Some(Run { row, col, text: c.to_string(), fg, italic, underline, strike });
            }
        } else {
            flush(&mut run);
            let mut text = c.to_string();
            if let Some(marks) = zerowidth {
                text.extend(marks.iter());
            }
            run = Some(Run { row, col, text, fg, italic, underline, strike });
            flush(&mut run);
        }
    }
    flush(&mut run);

    // Cursor.
    let cursor = content.cursor;
    let cursor_row = cursor.point.line.0 + offset;
    if cursor.shape != CursorShape::Hidden && exited_text.is_none() && cursor_row >= 0 {
        let rect = egui::Rect::from_min_size(
            egui::pos2(
                inner.left() + cursor.point.column.0 as f32 * cell_w,
                inner.top() + cursor_row as f32 * cell_h,
            ),
            egui::vec2(cell_w, cell_h),
        );
        let color = colors[NamedColor::Cursor].map(to_color32).unwrap_or(default_fg);
        match (cursor.shape, focused) {
            (CursorShape::Beam, _) => {
                painter.rect_filled(egui::Rect::from_min_size(rect.min, egui::vec2(2.0, cell_h)), 0.0, color);
            }
            (CursorShape::Underline, _) => {
                painter.rect_filled(
                    egui::Rect::from_min_size(egui::pos2(rect.left(), rect.bottom() - 2.0), egui::vec2(cell_w, 2.0)),
                    0.0,
                    color,
                );
            }
            (_, true) => {
                painter.rect_filled(rect, 0.0, color.gamma_multiply(0.75));
            }
            _ => {
                painter.rect_stroke(rect, 0.0, egui::Stroke::new(1.0, color), egui::StrokeKind::Inside);
            }
        }
    }
    drop(term);

    if let Some(text) = exited_text {
        let pos = egui::pos2(inner.left(), inner.bottom() - cell_h);
        painter.rect_filled(egui::Rect::from_min_size(pos, egui::vec2(inner.width(), cell_h)), 0.0, palette.sidebar_bg_color);
        painter.text(pos, egui::Align2::LEFT_TOP, text, font.clone(), ui.visuals().weak_text_color());
    }
}
