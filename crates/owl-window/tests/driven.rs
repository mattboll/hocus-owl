//! The window driven as the user would, in the test's runtime: its link
//! to the bench's background process, the tasks its updates return run
//! here and their messages fed back, clicks and typing through iced's
//! simulator on its view. Between the window and the background process,
//! a recorder notes every request the window sends, in order.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use iced::futures::StreamExt;
use iced::widget::Id;
use iced::{Pixels, Settings};
use iced_test::Simulator;
use iced_test::runtime::Action;
use iced_test::runtime::task::into_stream;
use owl_config::Paths;
use owl_link::{ClientLine, Request};
use owl_window::desktop::{Desktop, Program};
use owl_window::reader::{
    self,
    process::{self, Hosted},
};
use owl_window::{Boot, Message, Window, fonts};
use owl_words::Lang;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::mpsc;

use crate::common::{Bench, Linked};

/// How long a flow may take: a sign-in and a survey on the bench.
pub const PATIENCE: Duration = Duration::from_secs(60);

/// A socket between the window and the background process's, noting the
/// window's requests.
pub struct Recorder {
    socket: PathBuf,
    requests: Arc<Mutex<Vec<Request>>>,
    task: tokio::task::JoinHandle<()>,
}

impl Recorder {
    /// Listens at `socket`, forwarding to `daemon`'s.
    pub fn start(socket: PathBuf, daemon: PathBuf) -> Recorder {
        let listener = UnixListener::bind(&socket).unwrap();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let noted = Arc::clone(&requests);
        let task = tokio::spawn(async move {
            while let Ok((client, _)) = listener.accept().await {
                let Ok(server) = UnixStream::connect(&daemon).await else {
                    continue;
                };
                let noted = Arc::clone(&noted);
                tokio::spawn(forward(client, server, noted));
            }
        });
        Recorder {
            socket,
            requests,
            task,
        }
    }

    pub fn socket(&self) -> &Path {
        &self.socket
    }

    /// The requests' names so far, those of `kinds` only, in order.
    pub fn asked(&self, kinds: &[&str]) -> Vec<String> {
        self.requests
            .lock()
            .unwrap()
            .iter()
            .map(name)
            .filter(|n| kinds.contains(&n.as_str()))
            .collect()
    }

    /// The requests of `kind`, in order.
    pub fn requests(&self, kind: &str) -> Vec<Request> {
        self.requests
            .lock()
            .unwrap()
            .iter()
            .filter(|r| name(r) == kind)
            .cloned()
            .collect()
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// A request's name, as the link writes it.
fn name(request: &Request) -> String {
    let line = ClientLine::Request {
        id: 0,
        request: Box::new(request.clone()),
    }
    .to_line();
    let value: serde_json::Value = serde_json::from_str(&line).unwrap();
    value["req"].as_str().unwrap_or_default().to_owned()
}

async fn forward(client: UnixStream, server: UnixStream, noted: Arc<Mutex<Vec<Request>>>) {
    let (client_read, mut client_write) = client.into_split();
    let (mut server_read, mut server_write) = server.into_split();
    let up = async move {
        let mut lines = BufReader::new(client_read).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            if let Ok((_, request)) = ClientLine::parse_request(&line) {
                noted.lock().unwrap().push(request);
            }
            if server_write
                .write_all(format!("{line}\n").as_bytes())
                .await
                .is_err()
            {
                break;
            }
        }
    };
    let down = async move {
        let _ = tokio::io::copy(&mut server_read, &mut client_write).await;
    };
    tokio::join!(up, down);
}

/// Programs that note they were started, in a file of the sandbox:
/// never GNOME's Settings nor a browser.
pub fn noting_desktop(bench: &Bench, noted: &Path) -> Desktop {
    let note = |what: &str| Program {
        program: "/bin/sh".into(),
        args: vec![
            "-c".into(),
            format!("echo \"{what} $*\" >> '{}'", noted.display()).into(),
            "sh".into(),
        ],
        env: Some(
            bench
                .sandbox
                .vars()
                .into_iter()
                .map(|(k, v)| (k.into(), v))
                .collect(),
        ),
        set: Vec::new(),
    };
    Desktop {
        home: Some(bench.sandbox.home()),
        portal: None,
        online_accounts: note("online-accounts"),
        browser: note("browser"),
        files: note("files"),
        opener: note("opener"),
        ..Desktop::none()
    }
}

/// What the noting programs noted.
pub fn noted(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_default()
}

/// The window, its link through `socket`, driven by the test; its reader
/// process run by the test as the window's subscription would.
pub struct Driven {
    pub window: Window,
    link: Option<Linked>,
    reader: Option<(
        iced::futures::channel::mpsc::Receiver<Hosted>,
        tokio::task::JoinHandle<()>,
    )>,
    outputs: mpsc::UnboundedSender<Message>,
    fed: mpsc::UnboundedReceiver<Message>,
    /// The window's tasks still running ([`Driven::settled`]).
    tasks: Vec<tokio::task::JoinHandle<()>>,
    /// The screen the simulator clicks on: a tall one shows a long sheet
    /// whole.
    pub size: (f32, f32),
}

impl Drop for Driven {
    fn drop(&mut self) {
        // The reader is killed with its task's child.
        if let Some((_, task)) = &self.reader {
            task.abort();
        }
    }
}

fn settings() -> Settings {
    Settings {
        fonts: fonts::all(),
        default_font: fonts::MANROPE,
        default_text_size: Pixels(14.0),
        ..Settings::default()
    }
}

const SIZE: (f32, f32) = (1280.0, 800.0);

impl Driven {
    pub fn start(bench: &Bench, socket: &Path, desktop: Desktop) -> Driven {
        let boot = Boot {
            lang: Lang::French,
            paths: Paths::from_lookup(|name| bench.sandbox.var(name)).unwrap(),
            daemon: bench.daemon(),
            account: None,
            conversation: None,
            activation_token: None,
            session_bus: None,
            desktop,
            clock: owl_window::clock::Clock::System,
            restart: Default::default(),
        };
        Driven::boot(bench, Some(socket), boot)
    }

    /// The window as `boot` says, linked through `socket` when there is
    /// one; its reader started when `boot`'s desktop names one there.
    pub fn boot(bench: &Bench, socket: Option<&Path>, boot: Boot) -> Driven {
        let program = boot.desktop.reader.clone();
        let (window, _) = Window::new(boot);
        let link = socket.map(|socket| {
            let mut setup = bench.setup();
            setup.socket = socket.to_owned();
            Linked::start(setup)
        });
        let reader = program.is_file().then(|| {
            let (tx, rx) = iced::futures::channel::mpsc::channel(64);
            (rx, tokio::spawn(process::run(program, Vec::new(), tx)))
        });
        let (outputs, fed) = mpsc::unbounded_channel();
        Driven {
            window,
            link,
            reader,
            outputs,
            fed,
            tasks: Vec::new(),
            size: SIZE,
        }
    }

    /// `message` to the window; what its task gives comes back later.
    pub fn update(&mut self, message: Message) {
        let task = self.window.update(message);
        let Some(mut stream) = into_stream(task) else {
            return;
        };
        let outputs = self.outputs.clone();
        self.tasks.retain(|task| !task.is_finished());
        self.tasks.push(tokio::spawn(async move {
            while let Some(action) = stream.next().await {
                if let Action::Output(message) = action {
                    let _ = outputs.send(message);
                }
            }
        }));
    }

    /// Feeds the tasks' messages until no task runs and none gave one not
    /// fed yet, within [`PATIENCE`]: all a message led to has happened
    /// (what the daemon was asked, it answered). A proof that nothing
    /// comes of it waits for this rather than for a while.
    pub async fn settled(&mut self) {
        let deadline = tokio::time::Instant::now() + PATIENCE;
        loop {
            while let Ok(message) = self.fed.try_recv() {
                self.update(message);
            }
            self.tasks.retain(|task| !task.is_finished());
            if self.tasks.is_empty() && self.fed.is_empty() {
                return;
            }
            assert!(
                tokio::time::Instant::now() < deadline,
                "the window's tasks never settled"
            );
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    /// Feeds the link's events and the tasks' messages until `done`
    /// holds, within [`PATIENCE`].
    pub async fn until(&mut self, what: &str, done: impl Fn(&Window) -> bool) {
        let deadline = tokio::time::Instant::now() + PATIENCE;
        while !done(&self.window) {
            assert!(tokio::time::Instant::now() < deadline, "never: {what}");
            let (link, hosting, fed) = (&mut self.link, &mut self.reader, &mut self.fed);
            let link = async {
                match link {
                    Some(link) => link.recv().await,
                    None => std::future::pending().await,
                }
            };
            let hosted = async {
                match hosting {
                    Some((events, _)) => events.next().await,
                    None => std::future::pending().await,
                }
            };
            let message = tokio::select! {
                event = link => match event {
                    Some(event) => Message::Link(event),
                    None => panic!("the link ended"),
                },
                Some(event) = hosted => Message::Reader(reader::Msg::Hosted(event)),
                Some(message) = fed.recv() => message,
                // What happens outside the window (a file a program
                // wrote) is looked at again.
                () = tokio::time::sleep(Duration::from_millis(20)) => continue,
            };
            self.update(message);
        }
    }

    /// The messages a simulator gives for what `act` does on the view.
    fn simulate(&mut self, act: impl FnOnce(&mut Simulator<'_, Message>)) {
        let messages: Vec<Message> = {
            let mut simulator = Simulator::with_size(settings(), self.size, self.window.view());
            act(&mut simulator);
            simulator.into_messages().collect()
        };
        for message in messages {
            self.update(message);
        }
    }

    /// Clicks the words `label` shows (a button's, a card's).
    pub fn click(&mut self, label: &str) {
        let label = label.to_owned();
        self.simulate(move |s| {
            s.click(label.as_str())
                .unwrap_or_else(|e| panic!("no \"{label}\" to click: {e}"));
        });
    }

    /// Clicks outside the sheet, at the window's bottom left.
    pub fn click_outside(&mut self) {
        self.simulate(|s| {
            s.point_at(iced::Point::new(8.0, 790.0));
            let _ = s.simulate(iced_test::simulator::click());
        });
    }

    /// Types `text` into the field `id`, after what it holds.
    pub fn type_into(&mut self, id: Id, text: &str) {
        let text = text.to_owned();
        self.simulate(move |s| {
            s.click(id).expect("the field");
            s.typewrite(&text);
        });
    }

    /// The view shows `words`.
    pub fn shows(&mut self, words: &str) -> bool {
        let mut simulator = Simulator::with_size(settings(), self.size, self.window.view());
        simulator.find(words).is_ok()
    }
}

/// `window`'s view shows `words`, whole, in one text.
pub fn shows(window: &Window, words: &str) -> bool {
    let mut simulator = Simulator::with_size(settings(), SIZE, window.view());
    simulator.find(words).is_ok()
}
