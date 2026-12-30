//! One window with two forms: the full window, and a strip that stays in front of a meeting.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use eframe::egui::{self, Pos2, Rect, Stroke, Ui, Vec2, ViewportCommand, WindowLevel, vec2};
use recorder_capture::{MicChoice, PcChoice};
use recorder_core::Track;
use recorder_core::convert::Wanted;
use recorder_core::file::Format;
use recorder_core::player::{OpenSpeaker, SilentSpeaker};
use recorder_system::{Event, Shortcut};
use recorder_words as words;

use crate::choices::Choices;
use crate::converter::{Converter, files};
use crate::list::Wish;
use crate::look::{self, Look};
use crate::outside::{Doorbell, Outside};
use crate::pages::{Choice, Page, ShortcutState};
use crate::places;
use crate::session::{self, Last, Session, Sound};
use crate::settings::{OnClose, Settings};
use crate::space::Space;
use crate::takes::Takes;
use crate::transcriber::Transcriber;
use crate::updates::Updates;

#[cfg(unix)]
#[cfg(test)]
mod clicks;
mod view;

pub const FIRST_SIZE: Vec2 = vec2(look::WINDOW_WIDTH, 250.0);
/// Less is not usable, so on a smaller screen the window is cut off.
const LOWEST: f32 = 400.0;
const REDRAW_EVERY: Duration = Duration::from_millis(50);
/// The taskbar of Windows 11, the higher one.
const TASKBAR: f32 = 48.0;
const LOOK_WHILE_HIDDEN: Duration = Duration::from_millis(500);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Form {
    Full,
    Strip,
}

pub struct Window {
    look: Look,
    sound: Sound,
    session: Session,
    settings: Settings,
    save_error: Option<String>,
    mic: MicChoice,
    pc: PcChoice,
    choices: Choices,
    list_is_open: bool,
    /// Since when there was nothing to hear from the PC, or nothing once there was.
    silent_since: Option<Instant>,
    levels: [f32; Track::ALL.len()],
    form: Form,
    /// The form a take is shown in.
    during_take: Form,
    full_at: Option<Pos2>,
    /// The upper right corner, since the strip changes its width.
    strip_corner: Option<Pos2>,
    page: Page,
    /// How far down the window may reach on this screen.
    lowest: f32,
    space: Space,
    outside: Outside,
    shortcut: ShortcutState,
    choosing_folder: Option<JoinHandle<Option<PathBuf>>>,
    /// Only in the notification area.
    hidden: bool,
    /// A take that was started from the notification area goes back there.
    back_to_tray: bool,
    /// The devices still open, and the take starts when they have.
    record_when_ready: bool,
    quit_when_saved: bool,
    quit_when_converted: bool,
    takes: Takes,
    /// The take of a moment ago.
    newest: Option<PathBuf>,
    /// Why the last take ended before it was stopped.
    cut_short: Option<String>,
    converter: Converter,
    transcriber: Transcriber,
    updates: Updates,
    /// Tells `main` to start the new version when this one has ended.
    updated: Arc<AtomicBool>,
    quitting: bool,
    /// Shows a folder or a file in the app that Windows has for it.
    open: fn(&Path),
}

/// What a click asks for. It is done after drawing, when nothing is borrowed.
enum Click {
    Record,
    Stop,
    Show(Form),
    /// Listen again: after a take, after an error, or with another microphone.
    Listen,
    Settings,
    Update,
    Chose(Choice),
    Wished(Wish),
    OpenFolder(PathBuf),
    Minimize,
    Close,
    /// After a take, back to where it was started from.
    Finish,
}

impl Window {
    pub fn new(
        context: &egui::Context,
        sound: Sound,
        bell: Doorbell,
        updated: Arc<AtomicBool>,
    ) -> Self {
        let settings = match sound {
            Sound::Real => Settings::load(&places::settings()),
            Sound::Demo(_) => Settings::default(),
        };
        let (mic, pc) = (settings.mic(), settings.pc());
        let choice = session::Choice {
            mic: mic.clone(),
            pc: pc.clone(),
        };
        let mut window = Self {
            look: Look::install(context),
            sound,
            session: Session::open(sound, choice),
            settings,
            save_error: None,
            mic,
            pc,
            choices: Choices::default(),
            list_is_open: false,
            silent_since: Some(Instant::now()),
            levels: [0.0; Track::ALL.len()],
            form: Form::Full,
            during_take: Form::Strip,
            full_at: None,
            strip_corner: None,
            page: Page::Main,
            lowest: f32::INFINITY,
            space: Space::new(),
            outside: bell.install(context),
            shortcut: ShortcutState::Off,
            choosing_folder: None,
            hidden: false,
            back_to_tray: false,
            record_when_ready: false,
            quit_when_saved: false,
            quit_when_converted: false,
            takes: Takes::default(),
            newest: None,
            cut_short: None,
            converter: Converter::default(),
            transcriber: Transcriber::default(),
            updates: Updates::default(),
            updated,
            quitting: false,
            open: places::open,
        };
        window.register(window.settings.shortcut());
        window.keep_tray();
        window.read_takes();
        if matches!(sound, Sound::Real) && window.settings.check_for_updates {
            window.updates.check();
        }
        window
    }

    fn click(&mut self, context: &egui::Context, click: Click) {
        // A click elsewhere ends the typing of a name.
        let goes_on = [Wish::FinishRenaming, Wish::CancelRenaming];
        if !matches!(&click, Click::Wished(wish) if goes_on.contains(wish))
            && self.takes.renaming.is_some()
        {
            self.finish_renaming();
        }
        match click {
            Click::Record => self.record(),
            Click::Stop => self.session.stop(),
            Click::Show(form) => self.during_take = form,
            Click::Listen => self.listen(),
            Click::Settings => {
                self.page = Page::Settings;
                self.transcriber.look_at_processors();
            }
            Click::Update => {
                self.page = Page::Update;
                self.updates.start();
            }
            Click::Chose(choice) => self.choose(context, choice),
            Click::Wished(wish) => self.grant(wish),
            Click::OpenFolder(folder) => (self.open)(&folder),
            Click::Minimize => context.send_viewport_cmd(ViewportCommand::Minimized(true)),
            Click::Close => self.close(context),
            Click::Finish if self.back_to_tray => self.hide(context),
            Click::Finish => self.listen(),
        }
    }

    fn choose(&mut self, context: &egui::Context, choice: Choice) {
        match choice {
            Choice::Back => self.leave_page(),
            Choice::ChooseFolder => {
                let start = self.settings.folder();
                self.choosing_folder = Some(std::thread::spawn(move || {
                    recorder_system::choose_folder(&start)
                }));
            }
            Choice::OpenFolder => (self.open)(&self.settings.folder()),
            Choice::AskForShortcut => {
                self.register(None);
                self.shortcut = ShortcutState::WaitingForKeys;
            }
            Choice::CancelShortcut => self.cancel_shortcut(),
            Choice::SetShortcut(shortcut) => {
                self.settings.set_shortcut(shortcut);
                self.save();
                self.register(shortcut);
            }
            Choice::Format(format) => {
                self.settings.set_format(format);
                self.save();
            }
            Choice::Mix(mix) => {
                self.settings.mix = mix;
                self.save();
            }
            Choice::Processor(processor) => {
                self.settings.set_processor(processor);
                self.save();
            }
            Choice::OnClose(on_close) => {
                self.settings.on_close = on_close;
                self.save();
                self.keep_tray();
            }
            Choice::CloseNow(on_close) => {
                self.choose(context, Choice::OnClose(on_close));
                self.page = Page::Main;
                self.close(context);
            }
            Choice::CheckForUpdates(check) => {
                self.settings.check_for_updates = check;
                self.save();
            }
            Choice::FetchModel(take) => {
                self.page = Page::Main;
                self.transcriber.add(&take);
            }
            Choice::CancelUpdate => self.leave_page(),
            Choice::StopAndQuit => {
                self.page = Page::Main;
                self.quit_when_saved = true;
                self.session.stop();
            }
        }
    }

    fn grant(&mut self, wish: Wish) {
        match wish {
            Wish::PlayOrPause(dir) => {
                let speaker: OpenSpeaker = match self.sound {
                    Sound::Real => recorder_capture::speaker(),
                    Sound::Demo(_) => Box::new(SilentSpeaker::open),
                };
                self.takes.play_or_pause(&dir, speaker);
            }
            Wish::Seek(dir, to) => self.takes.seek(&dir, to),
            Wish::StartRenaming(dir) => self.takes.start_renaming(&dir),
            Wish::FinishRenaming => self.finish_renaming(),
            Wish::CancelRenaming => self.takes.stop(),
            Wish::Open(dir) => (self.open)(&dir),
            Wish::Convert(dir, wanted) => {
                self.takes.stop();
                self.converter.add(&dir, wanted);
            }
            Wish::Transcribe(dir) if self.transcriber.has_model() => self.transcriber.add(&dir),
            Wish::Transcribe(dir) => self.page = Page::AskModel(dir),
            Wish::CancelTranscript(dir) => self.transcriber.cancel(&dir),
            Wish::Recycle(dir) => self.takes.recycle(&dir),
        }
    }

    /// Esc is the button that leads back, and nothing more. It never ends a take, the app, or
    /// an update. An open list and the wait for a shortcut take it first.
    fn escapes(&self, context: &egui::Context) -> bool {
        let leads_back = match self.page {
            Page::Settings | Page::AskClose | Page::AskStop | Page::AskModel(_) => true,
            Page::Main | Page::Update => false,
        };
        leads_back
            && self.shortcut != ShortcutState::WaitingForKeys
            && !egui::Popup::is_any_open(context)
            && context.input(|input| input.key_pressed(egui::Key::Escape))
    }

    fn leave_page(&mut self) {
        self.page = Page::Main;
        self.cancel_shortcut();
        self.updates.cancel();
    }

    fn finish_renaming(&mut self) {
        if let Some((from, to)) = self.takes.finish_renaming() {
            self.transcriber.renamed(&from, &to);
            if self.newest.as_ref() == Some(&from) {
                self.newest = Some(to);
            }
        }
    }

    fn read_takes(&mut self) {
        self.takes.read(&self.settings.folder());
    }

    /// The page with the button that records and the list of takes.
    fn is_home(&self) -> bool {
        self.page == Page::Main
            && matches!(
                self.session,
                Session::Opening(_) | Session::Ready(_) | Session::Failed(_)
            )
    }

    fn save(&mut self) {
        if matches!(self.sound, Sound::Real) {
            let saved = self.settings.save(&places::settings());
            self.save_error = saved.err().map(|error| error.to_string());
        }
    }

    fn register(&mut self, shortcut: Option<Shortcut>) {
        let registered = self.outside.set_shortcut(shortcut);
        self.shortcut = match (shortcut, registered) {
            (None, _) => ShortcutState::Off,
            (Some(shortcut), Ok(())) => ShortcutState::On(shortcut),
            (Some(shortcut), Err(_)) => ShortcutState::Taken(shortcut),
        };
    }

    fn cancel_shortcut(&mut self) {
        if self.shortcut == ShortcutState::WaitingForKeys {
            self.register(self.settings.shortcut());
        }
    }

    fn keep_tray(&mut self) {
        let stays = self.settings.on_close == OnClose::StayInTray;
        self.outside.set_tray(stays);
    }

    fn listen(&mut self) {
        let choice = session::Choice {
            mic: self.mic.clone(),
            pc: self.pc.clone(),
        };
        self.session.reopen(self.sound, choice);
        self.silent_since = Some(Instant::now());
    }

    fn record(&mut self) {
        self.record_when_ready = false;
        self.during_take = Form::Strip;
        self.leave_page();
        self.takes.stop();
        self.newest = None;
        self.cut_short = None;
        let folder = places::new_take(&self.settings.folder());
        self.session.record(&folder);
        self.silent_since = Some(Instant::now());
    }

    fn happened(&mut self, context: &egui::Context, event: Event) {
        match event {
            Event::ToggleRecording => match &self.session {
                Session::Recording(_) => self.session.stop(),
                Session::Saving(_) => {}
                Session::Ready(_) => self.record(),
                Session::Opening(_) => self.record_when_ready = true,
                Session::Closed(_) => {
                    self.reveal(context);
                    self.back_to_tray = true;
                    self.record_when_ready = true;
                }
                Session::Failed(_) | Session::Done(_) => {
                    self.listen();
                    self.record_when_ready = true;
                }
            },
            Event::Show => {
                self.reveal(context);
                // Whoever asks for the window is done with the strip of the last take.
                if matches!(self.session, Session::Done(_)) {
                    self.back_to_tray = false;
                    self.listen();
                }
                context.send_viewport_cmd(ViewportCommand::Focus);
            }
            Event::OpenFolder => (self.open)(&self.settings.folder()),
            Event::Quit => match &self.session {
                Session::Recording(_) => {
                    self.reveal(context);
                    self.page = Page::AskStop;
                }
                Session::Saving(_) => self.quit_when_saved = true,
                Session::Closed(_)
                | Session::Opening(_)
                | Session::Ready(_)
                | Session::Failed(_)
                | Session::Done(_) => self.quit(context),
            },
        }
    }

    fn close(&mut self, context: &egui::Context) {
        match (&self.session, self.settings.on_close) {
            // The strip has no close button, so a take is never out of sight.
            (Session::Recording(_), OnClose::StayInTray) => self.during_take = Form::Strip,
            (Session::Recording(_), OnClose::Ask | OnClose::Quit) => self.page = Page::AskStop,
            (Session::Saving(_), _) => {}
            (_, OnClose::Ask) => self.page = Page::AskClose,
            (_, OnClose::StayInTray) => self.hide(context),
            (_, OnClose::Quit) => self.quit(context),
        }
    }

    fn quit(&mut self, context: &egui::Context) {
        if self.is_working() {
            self.finish_out_of_sight(context);
            return;
        }
        self.quitting = true;
        // Windows does not tell a hidden window to close.
        self.reveal_window(context);
        context.send_viewport_cmd(ViewportCommand::Close);
    }

    fn is_working(&self) -> bool {
        self.converter.is_busy() || self.transcriber.is_busy()
    }

    /// Quits when nothing is left to do with the takes. Until then only the notification area shows the app,
    /// and opening it from there brings everything back.
    fn finish_out_of_sight(&mut self, context: &egui::Context) {
        self.outside.set_tray(true);
        self.hide(context);
        self.quit_when_converted = true;
    }

    fn hide(&mut self, context: &egui::Context) {
        if !self.outside.has_tray() {
            // Without the icon there would be no way back.
            context.send_viewport_cmd(ViewportCommand::Minimized(true));
            return;
        }
        self.leave_page();
        self.takes.stop();
        self.back_to_tray = false;
        self.record_when_ready = false;
        self.hidden = true;
        self.session.close();
        context.send_viewport_cmd(ViewportCommand::Visible(false));
    }

    fn reveal(&mut self, context: &egui::Context) {
        self.quit_when_converted = false;
        self.keep_tray();
        self.reveal_window(context);
        if matches!(self.session, Session::Closed(_)) {
            self.back_to_tray = false;
            self.listen();
        }
    }

    fn reveal_window(&mut self, context: &egui::Context) {
        if self.hidden {
            self.hidden = false;
            context.send_viewport_cmd(ViewportCommand::Visible(true));
        }
        if context.input(|input| input.viewport().minimized == Some(true)) {
            context.send_viewport_cmd(ViewportCommand::Minimized(false));
        }
    }

    fn continue_work(&mut self, context: &egui::Context) {
        let was_saving = matches!(self.session, Session::Saving(_));
        self.session.poll();
        if was_saving {
            self.saved();
        }
        if self.record_when_ready {
            match &self.session {
                Session::Ready(_) => self.record(),
                Session::Opening(_) => {}
                Session::Closed(_)
                | Session::Failed(_)
                | Session::Recording(_)
                | Session::Saving(_)
                | Session::Done(_) => self.record_when_ready = false,
            }
        }
        if self.quit_when_saved {
            match &self.session {
                Session::Saving(_) => {}
                // What went wrong must be seen first.
                Session::Failed(_) => self.quit_when_saved = false,
                Session::Closed(_)
                | Session::Opening(_)
                | Session::Ready(_)
                | Session::Recording(_)
                | Session::Done(_) => self.quit(context),
            }
        }
        self.convert(context);
        self.updates.poll();
        if self.page == Page::Update
            && self.updates.is_ready()
            && !self.is_working()
            && self.updates.install()
        {
            self.updated.store(true, Ordering::Relaxed);
            self.quit(context);
        }
        let recording = matches!(self.session, Session::Recording(_));
        if self.page == Page::AskStop && !recording {
            self.page = Page::Main;
        }
        self.outside.set_recording(recording);
        if self
            .choosing_folder
            .as_ref()
            .is_some_and(JoinHandle::is_finished)
            && let Some(Ok(Some(folder))) = self.choosing_folder.take().map(JoinHandle::join)
        {
            self.settings.set_folder(folder);
            self.save();
            self.read_takes();
        }
    }

    /// A take has ended. The list is the next thing the user needs, except when the take was
    /// started from the notification area, which it goes back to.
    fn saved(&mut self) {
        match &self.session {
            Session::Done(Last::Saved { dir, .. }) => {
                self.newest = Some(dir.clone());
                self.converter.add(dir, self.wanted());
                if !self.back_to_tray && !self.quit_when_saved {
                    self.listen();
                }
            }
            // What went wrong must be seen.
            Session::Done(Last::Damaged { dir, error }) => {
                self.newest = Some(dir.clone());
                self.cut_short = Some(words::cut_short(error).into());
                self.back_to_tray = false;
                self.quit_when_saved = false;
                self.listen();
            }
            Session::Closed(_)
            | Session::Opening(_)
            | Session::Ready(_)
            | Session::Failed(_)
            | Session::Recording(_)
            | Session::Saving(_) => return,
        }
        self.takes.to_top = true;
        self.read_takes();
    }

    fn convert(&mut self, context: &egui::Context) {
        let finished = |window: &Self| window.converter.finished() + window.transcriber.finished();
        let before = finished(self);
        self.converter.poll();
        let recording = matches!(self.session, Session::Recording(_));
        let converter = &self.converter;
        let is_changing = |dir: &Path| {
            use crate::converter::State;
            matches!(converter.state(dir), State::Waiting | State::Working(_))
        };
        self.transcriber
            .poll(recording, self.settings.processor(), is_changing);
        self.takes.poll();
        if finished(self) != before {
            self.read_takes();
        }
        if self.quit_when_converted && !self.is_working() {
            self.quit(context);
        }
    }

    /// What the user wants a new take to become.
    fn wanted(&self) -> Wanted {
        let format = self.settings.format();
        Wanted {
            format: if files().can(format) {
                format
            } else {
                Format::Wav
            },
            mix: self.settings.mix,
        }
    }

    fn wanted_form(&self) -> Form {
        if self.page != Page::Main {
            return Form::Full;
        }
        match &self.session {
            Session::Closed(_) | Session::Opening(_) | Session::Ready(_) | Session::Failed(_) => {
                Form::Full
            }
            Session::Recording(_) => self.during_take,
            Session::Saving(_) => self.form,
            Session::Done(_) => Form::Strip,
        }
    }

    /// The strip starts at the upper right corner of the window, so it stays on the same
    /// screen. After that each form remembers where it was left.
    fn change_form(&mut self, context: &egui::Context, form: Form, size: Vec2) {
        let now = context.input(|input| input.viewport().outer_rect);
        let corner = now.map(|rect| rect.right_top());
        let (target, level) = match form {
            Form::Strip => {
                self.full_at = now.map(|rect| rect.min);
                let corner = self.strip_corner.or(corner);
                let target = corner.map(|corner| {
                    let target = corner - vec2(size.x, 0.0);
                    // The strip is wider than the window. Screens to the left of the main
                    // one have negative positions, so only the main one is kept to.
                    let on_main = now.is_some_and(|rect| rect.min.x >= 0.0);
                    if on_main {
                        target.max(Pos2::ZERO)
                    } else {
                        target
                    }
                });
                (target, WindowLevel::AlwaysOnTop)
            }
            Form::Full => {
                self.strip_corner = corner;
                (self.full_at, WindowLevel::Normal)
            }
        };
        self.form = form;
        context.send_viewport_cmd(ViewportCommand::WindowLevel(level));
        context.send_viewport_cmd(ViewportCommand::InnerSize(size));
        if let Some(target) = target {
            context.send_viewport_cmd(ViewportCommand::OuterPosition(target));
        }
    }
}

/// The lower edge of what a window can use of the screen it is on.
fn lowest(context: &egui::Context) -> Option<f32> {
    let screen = context.input(|input| input.viewport().monitor_size)?;
    (screen.y > 0.0).then_some(screen.y - TASKBAR)
}

/// The list makes the window grow, and its buttons are at the lower end. Where other screens
/// are is not known, so this looks after the main one only.
fn stay_on_screen(context: &egui::Context) {
    let (Some(lowest), Some(now)) = (
        lowest(context),
        context.input(|input| input.viewport().outer_rect),
    ) else {
        return;
    };
    let on_main = (0.0..lowest).contains(&now.top()) && now.left() >= 0.0;
    let too_low = now.bottom() - lowest;
    if on_main && too_low > 1.0 && now.top() > 0.0 {
        let target = Pos2::new(now.left(), (now.top() - too_low).max(0.0));
        context.send_viewport_cmd(ViewportCommand::OuterPosition(target));
    }
}

impl eframe::App for Window {
    /// Whatever the app does not draw is see-through, so the corners can be round.
    fn clear_color(&self, _: &egui::Visuals) -> [f32; 4] {
        [0.0; 4]
    }

    /// Runs before every `ui`, and also while the app is only in the notification area.
    fn logic(&mut self, context: &egui::Context, _: &mut eframe::Frame) {
        while let Some(event) = self.outside.next() {
            self.happened(context, event);
        }
        if !self.quitting && context.input(|input| input.viewport().close_requested()) {
            context.send_viewport_cmd(ViewportCommand::CancelClose);
            self.close(context);
        }
        if self.escapes(context) {
            self.leave_page();
        }
        self.continue_work(context);
        if self.is_home() {
            self.choices.poll(self.sound, self.list_is_open);
        }
        if !self.hidden {
            context.request_repaint_after(REDRAW_EVERY);
        } else if self.is_working() {
            context.request_repaint_after(LOOK_WHILE_HIDDEN);
        }
    }

    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        let context = ui.ctx().clone();
        self.look.center_fonts(&context);

        self.lowest = lowest(&context).map_or(f32::INFINITY, |lowest| lowest.max(LOWEST));
        let form = self.wanted_form();
        let recording = matches!(self.session, Session::Recording(_));
        let (radius, stroke) = match (form, recording) {
            (Form::Full, _) => (look::WINDOW_RADIUS, Stroke::new(1.0, look::LINE)),
            (Form::Strip, true) => (look::STRIP_RADIUS, Stroke::new(1.5, look::RED)),
            (Form::Strip, false) => (look::STRIP_RADIUS, Stroke::new(1.0, look::LINE)),
        };
        // The frame is painted under content whose size is known only afterwards.
        let frame = ui.painter().add(egui::Shape::Noop);
        let room = match form {
            Form::Full => vec2(look::WINDOW_WIDTH, 2_000.0),
            Form::Strip => vec2(2_000.0, look::STRIP_HEIGHT),
        };
        let area = Rect::from_min_size(Pos2::ZERO, room);
        let drawn = ui.scope_builder(egui::UiBuilder::new().max_rect(area), |ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            match form {
                Form::Full => self.full(ui),
                Form::Strip => self.strip(ui),
            }
        });
        let size = match form {
            Form::Full => vec2(look::WINDOW_WIDTH, drawn.response.rect.height()).ceil(),
            Form::Strip => vec2(drawn.response.rect.width(), look::STRIP_HEIGHT).ceil(),
        };
        ui.painter().set(
            frame,
            egui::epaint::RectShape::new(
                Rect::from_min_size(Pos2::ZERO, size),
                radius,
                look::GROUND,
                stroke,
                egui::StrokeKind::Inside,
            ),
        );
        if form != self.form {
            self.change_form(&context, form, size);
        } else if (context.content_rect().size() - size).abs().max_elem() > 1.5 {
            let now = context.input(|input| input.viewport().outer_rect);
            if let (Form::Strip, Some(now)) = (form, now) {
                let target = now.right_top() - vec2(size.x, 0.0);
                context.send_viewport_cmd(ViewportCommand::OuterPosition(target));
            }
            context.send_viewport_cmd(ViewportCommand::InnerSize(size));
        } else if form == Form::Full {
            stay_on_screen(&context);
        }
        if let Some(click) = drawn.inner {
            self.click(&context, click);
        }
    }
}
