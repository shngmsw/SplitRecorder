//! Goes through the window as a person does and counts the presses.

use std::os::unix::fs::PermissionsExt;
use std::sync::Mutex;

use egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use recorder_core::demo::DemoClock;
use recorder_words::{Button, Words};

use super::*;
use crate::transcriber::State as Written;

/// How many presses after the end of a take each of these may cost.
const TRANSCRIBE: usize = 1;
const TRANSCRIBE_WITHOUT_MODEL: usize = 2;
const OPEN_TRANSCRIPT: usize = 1;
const RECORD_AGAIN: usize = 1;
const LISTEN: usize = 1;
const SETTINGS: usize = 1;
const RENAME: usize = 2;
const OPEN_FOLDER: usize = 2;

/// Stands in for the real program. It takes long enough for something else to be pressed.
const PROGRAM: &str = "#!/bin/sh
if [ $1 = gpus ]; then exit; fi
echo gpu
echo 0.4
while [ -e \"$1/hold\" ]; do sleep 0.02; done
echo done > \"$2/transcript.txt\"
";

static OPENED: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

struct Person {
    folder: PathBuf,
    harness: Harness<'static, Window>,
    presses: usize,
}

impl Person {
    fn new(name: &str) -> Self {
        let folder = std::env::temp_dir().join(format!("{name}-{}", std::process::id()));
        std::fs::remove_dir_all(&folder).ok();
        std::fs::create_dir_all(folder.join("takes")).unwrap();
        std::fs::create_dir_all(folder.join("model")).unwrap();
        let program = folder.join("program");
        std::fs::write(&program, PROGRAM).unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        let (takes, model) = (folder.join("takes"), folder.join("model"));
        let context = egui::Context::default();
        let mut window = Window::new(
            &context,
            Sound::Demo(DemoClock::default()),
            Doorbell::new(),
            Arc::new(AtomicBool::new(false)),
        );
        window.settings.set_folder(takes);
        window.read_takes();
        window.transcriber = Transcriber::new(Some(program), model);
        window.open = |path| OPENED.lock().unwrap().push(path.to_owned());
        let harness = Harness::builder()
            .with_size(vec2(look::WINDOW_WIDTH + 200.0, 900.0))
            .allow_missing_glyphs()
            .with_accessibility_check(false)
            .with_context_setup(|context| drop(Look::install(context)))
            .build_ui_state(
                |ui, window: &mut Window| {
                    let mut frame = eframe::Frame::_new_kittest();
                    eframe::App::logic(window, ui.ctx(), &mut frame);
                    eframe::App::ui(window, ui, &mut frame);
                },
                window,
            );
        Self {
            folder,
            harness,
            presses: 0,
        }
    }

    fn window(&mut self) -> &mut Window {
        self.harness.state_mut()
    }

    fn wait(&mut self, what: &str, done: impl Fn(&Self) -> bool) {
        let started = Instant::now();
        while !done(self) {
            assert!(started.elapsed() < Duration::from_secs(20), "{what}");
            std::thread::sleep(Duration::from_millis(5));
            self.harness.step();
        }
    }

    fn sees(&self, button: &Button) -> usize {
        let all = self.harness.query_all_by_label(button.text());
        all.filter(|node| !node.accesskit_node().is_disabled())
            .count()
    }

    /// The first one from the top, which belongs to the newest take.
    fn press(&mut self, button: &Button) {
        self.wait(button.text(), |person| person.sees(button) > 0);
        let all = self.harness.query_all_by_label(button.text());
        let top = |node: &egui_kittest::Node<'_>| node.rect().top();
        let first = all
            .filter(|node| !node.accesskit_node().is_disabled())
            .min_by(|a, b| top(a).total_cmp(&top(b)));
        first.unwrap().click();
        self.presses += 1;
        self.harness.run_steps(4);
    }

    fn escape(&mut self) {
        self.harness.key_press(egui::Key::Escape);
        self.harness.run_steps(4);
    }

    fn record(&mut self) {
        // The name of a take is the second it began in.
        std::thread::sleep(Duration::from_millis(1_100));
        self.press(&words::START);
        self.wait("a take", |person| person.sees(&words::STOP_SHORT) > 0);
        std::thread::sleep(Duration::from_millis(100));
    }

    fn stop(&mut self) {
        let before = self.takes();
        self.press(&words::STOP_SHORT);
        // The list moves down once the devices are open again, and a press just then would miss.
        self.wait("the take in the list", |person| {
            let session = &person.harness.state().session;
            person.takes() > before && !matches!(session, Session::Saving(_) | Session::Opening(_))
        });
        self.presses = 0;
    }

    fn takes(&self) -> usize {
        let takes = &self.harness.state().takes;
        takes.items.as_ref().map_or(0, Vec::len)
    }

    fn newest(&self) -> PathBuf {
        self.harness.state().newest.clone().unwrap()
    }

    fn has_opened(&self, path: &Path) -> bool {
        OPENED.lock().unwrap().iter().any(|opened| opened == path)
    }
}

impl Drop for Person {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.folder).ok();
    }
}

#[test]
fn everything_after_a_take_is_as_near_as_promised() {
    let mut person = Person::new("recorder-clicks");
    person.wait("a ready app", |person| person.sees(&words::START) > 0);
    assert_eq!(person.sees(&words::TRANSCRIBE_NOW), 0);

    person.record();
    person.stop();
    let take = person.newest();
    let hold = person.folder.join("model").join("hold");
    std::fs::write(&hold, "").unwrap();
    person.press(&words::TRANSCRIBE_NOW);
    assert_ne!(person.window().transcriber.state(&take), Written::Idle);
    assert_eq!(person.presses, TRANSCRIBE);

    // The settings are there meanwhile, and lead back to the same place.
    person.presses = 0;
    person.press(&words::SETTINGS);
    assert_eq!(person.window().page, Page::Settings);
    assert_eq!(person.presses, SETTINGS);
    person.press(&words::BACK);
    assert!(person.window().is_home() && person.sees(&words::MENU) == 1);

    // So is the next take.
    person.presses = 0;
    person.record();
    assert_eq!(person.presses, RECORD_AGAIN);
    person.stop();
    assert_eq!(person.sees(&words::MENU), 2);
    std::fs::remove_file(&hold).unwrap();
    person.wait("a transcript", |person| {
        person.sees(&words::OPEN_TRANSCRIPT) > 0
    });
    let done = person.window().transcriber.done(&take);
    assert_eq!(done.unwrap().by, recorder_core::speed::Processor::Gpu);
    person.presses = 0;
    person.press(&words::OPEN_TRANSCRIPT);
    assert!(person.has_opened(&take.join("transcript.txt")));
    assert_eq!(person.presses, OPEN_TRANSCRIPT);

    let newest = person.newest();
    person.presses = 0;
    person.press(&words::PLAY);
    assert!(person.window().takes.player(&newest).is_some());
    assert_eq!(person.presses, LISTEN);

    person.presses = 0;
    person.press(&words::MENU);
    person.press(&words::OPEN_FOLDER);
    assert!(person.has_opened(&newest));
    assert_eq!(person.presses, OPEN_FOLDER);

    person.presses = 0;
    person.press(&words::MENU);
    person.press(&words::RENAME);
    assert!(person.window().takes.renaming.is_some());
    assert_eq!(person.presses, RENAME);
    // A press elsewhere keeps the name that was typed.
    person.window().takes.renaming.as_mut().unwrap().text = "meeting".into();
    person.press(&words::SETTINGS);
    assert_eq!(person.newest(), newest.with_file_name("meeting"));
    assert!(person.newest().is_dir());
}

#[test]
fn a_take_from_the_notification_area_is_transcribed_in_the_strip() {
    let mut person = Person::new("recorder-strip");
    person.record();
    person.window().back_to_tray = true;
    person.stop();
    let take = person.newest();
    assert!(matches!(person.window().session, Session::Done(_)));
    assert!(person.window().wanted_form() == Form::Strip);
    person.press(&words::TRANSCRIBE_NOW);
    assert_eq!(person.presses, TRANSCRIBE);
    person.wait("a transcript", |person| {
        person.sees(&words::OPEN_TRANSCRIPT) > 0
    });
    person.press(&words::OPEN_TRANSCRIPT);
    assert!(person.has_opened(&take.join("transcript.txt")));
    assert!(person.window().wanted_form() == Form::Strip);
}

#[test]
fn the_question_about_the_model_leads_back_to_the_list() {
    let mut person = Person::new("recorder-question");
    std::fs::remove_dir(person.folder.join("model")).unwrap();
    person.record();
    person.stop();
    let take = person.newest();
    person.press(&words::TRANSCRIBE_NOW);
    assert_eq!(person.window().page, Page::AskModel(take));
    person.press(&words::CANCEL);
    assert!(person.window().is_home() && person.sees(&words::MENU) == 1);
    // The second press would be this one. Nothing is fetched here.
    person.presses = 0;
    person.press(&words::TRANSCRIBE_NOW);
    assert_eq!(person.sees(&words::DOWNLOAD), 1);
    assert_eq!(person.presses + 1, TRANSCRIBE_WITHOUT_MODEL);
}

#[test]
fn esc_leads_back_and_ends_nothing() {
    let mut person = Person::new("recorder-esc");
    person.wait("a ready app", |person| person.sees(&words::START) > 0);
    person.press(&words::SETTINGS);
    // What waits for keys, and an open list, are left before the settings are.
    person.window().shortcut = ShortcutState::WaitingForKeys;
    person.harness.run_steps(2);
    person.escape();
    assert!(person.window().shortcut != ShortcutState::WaitingForKeys);
    assert_eq!(person.window().page, Page::Settings);
    let format = person.harness.get_all_by_role(Role::ComboBox).next();
    format.unwrap().click();
    person.harness.run_steps(4);
    assert!(egui::Popup::is_any_open(&person.harness.ctx));
    person.escape();
    assert!(!egui::Popup::is_any_open(&person.harness.ctx));
    assert_eq!(person.window().page, Page::Settings);
    person.escape();
    assert!(person.window().is_home());

    for page in [Page::AskClose, Page::AskModel(PathBuf::new())] {
        person.window().page = page;
        person.harness.run_steps(2);
        person.escape();
        assert!(person.window().is_home());
    }

    // A take goes on, with and without the question.
    person.record();
    person.window().page = Page::AskStop;
    person.harness.run_steps(2);
    person.escape();
    assert_eq!(person.window().page, Page::Main);
    person.escape();
    assert!(matches!(person.window().session, Session::Recording(_)));
    assert!(!person.window().quitting && !person.window().quit_when_saved);
    person.stop();

    // While a name is typed, Esc gives up on the name alone.
    let take = person.newest();
    person.press(&words::MENU);
    person.press(&words::RENAME);
    person.window().takes.renaming.as_mut().unwrap().text = "meeting".into();
    person.escape();
    assert!(person.window().takes.renaming.is_none());
    assert!(person.window().is_home() && take.is_dir());

    person.window().page = Page::Update;
    person.harness.run_steps(2);
    person.escape();
    assert_eq!(person.window().page, Page::Update);
}

#[test]
fn a_take_that_was_cut_short_is_in_the_list_with_the_reason() {
    let mut person = Person::new("recorder-cut-short");
    person.record();
    person.stop();
    let dir = person.newest();
    person.window().newest = None;
    person.window().session = Session::Saving(std::thread::spawn(move || Last::Damaged {
        dir,
        error: "the disk is full".into(),
    }));
    person.wait("the reason", |person| {
        person.harness.state().cut_short.is_some() && person.sees(&words::START) > 0
    });
    let reason = person.window().cut_short.clone().unwrap();
    assert!(reason.contains("the disk is full"));
    assert_eq!(person.sees(&words::TRANSCRIBE_NOW), 1);
    person.record();
    assert_eq!(person.window().cut_short, None);
}

#[test]
fn many_takes_and_a_small_screen_leave_every_button_in_reach() {
    let mut person = Person::new("recorder-screen");
    person.record();
    person.stop();
    let first = person.newest();
    for number in 0..30 {
        let copy = first.with_file_name(format!("a rather long name of a weekly meeting {number}"));
        std::fs::create_dir(&copy).unwrap();
        for file in std::fs::read_dir(&first).unwrap() {
            let file = file.unwrap();
            std::fs::copy(file.path(), copy.join(file.file_name())).unwrap();
        }
    }
    person.window().read_takes();
    person.wait("all takes", |person| person.takes() == 31);
    let highest = |person: &Person| {
        let buttons = person
            .harness
            .query_all_by_label(words::TRANSCRIBE_NOW.text());
        buttons.fold(f32::INFINITY, |top, node| top.min(node.rect().top()))
    };
    let start = person.harness.get_by_label(words::START.text()).rect();
    person.harness.hover_at(start.center() + vec2(0.0, 120.0));
    person.harness.event(egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: vec2(0.0, -400.0),
        phase: egui::TouchPhase::Move,
        modifiers: egui::Modifiers::NONE,
        source: egui::MouseWheelSource::Unknown,
    });
    person.wait("a scrolled list", |person| highest(person) < start.bottom());
    // The new take is in sight all the same.
    person.record();
    person.stop();
    person.harness.run_steps(4);
    assert!(highest(&person) > start.bottom());

    // 1920 x 1080 as it is, at 125 and 150 percent, and a small laptop at 125 and 150.
    for (height, scale) in [
        (1080.0, 1.0),
        (1080.0, 1.25),
        (1080.0, 1.5),
        (768.0, 1.25),
        (768.0, 1.5),
    ] {
        let screen = vec2(1920.0, height) / scale;
        let input = person.harness.input_mut();
        let viewport = input.viewports.get_mut(&input.viewport_id).unwrap();
        viewport.monitor_size = Some(screen);
        person.harness.run_steps(4);
        let lowest = screen.y - TASKBAR;
        let bottom = |person: &Person, button: &Button| {
            let node = person.harness.get_by_label(button.text());
            node.rect().bottom()
        };
        assert!(bottom(&person, &words::FOLDER) <= lowest, "{screen}");
        assert!(person.sees(&words::TRANSCRIBE_NOW) >= 1);
        person.press(&words::SETTINGS);
        assert!(bottom(&person, &words::BACK) <= lowest, "{screen}");
        person.press(&words::BACK);
    }
}
