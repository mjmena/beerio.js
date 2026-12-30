//! Tests in a real browser, against the real server. They need Chromium, so they only run when
//! asked for:
//!
//! nix develop .#browser -c cargo test --test browser -- --ignored

mod home;
mod lobby_page;
mod reveal;

use axum::http::Method;
use fantoccini::wd::WebDriverCompatibleCommand;
use fantoccini::{Client, ClientBuilder};
use hyper_util::client::legacy::connect::HttpConnector;
use serde_json::{json, Value};
use std::fs;
use std::future::Future;
use std::io::{BufRead, BufReader};
use std::net::{TcpListener, TcpStream};
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};
use tokio::time::sleep;
use url::{ParseError, Url};

/// Long enough for a browser to reconnect by itself, which takes a few seconds.
const PATIENCE: Duration = Duration::from_secs(20);

/// Killed even when an assertion fails.
struct Process(Child);

impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Deleted even when an assertion fails.
struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct Server {
    port: u16,
    /// Where the server finds its missions and assets.
    directory: PathBuf,
    process: Option<Process>,
}

impl Server {
    async fn start(directory: PathBuf) -> Self {
        let free = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = free.local_addr().unwrap().port();
        drop(free);
        let mut server = Self { port, directory, process: None };
        server.restart().await;
        server
    }

    /// Lobbies are only kept in memory, so this loses them all.
    async fn restart(&mut self) {
        self.process = None;
        let child = Command::new(env!("CARGO_BIN_EXE_beerio"))
            .current_dir(&self.directory)
            .env("PORT", self.port.to_string())
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        self.process = Some(Process(child));
        let deadline = Instant::now() + PATIENCE;
        while TcpStream::connect(("127.0.0.1", self.port)).is_err() {
            assert!(Instant::now() < deadline, "nothing listening on {}", self.port);
            sleep(Duration::from_millis(20)).await;
        }
    }

    fn url(&self, path: &str) -> String {
        format!("http://127.0.0.1:{}{path}", self.port)
    }
}

/// Runs a test with a server and some browsers that share nothing, one per person.
async fn with_browsers<const N: usize, F>(test: impl FnOnce(Server, [Client; N]) -> F)
where
    F: Future<Output = ()> + Send + 'static,
{
    run(env!("CARGO_MANIFEST_DIR").into(), json!({}), test).await;
}

/// Like `with_browsers`, with a server that has these missions.
async fn with_browsers_and_missions<const N: usize, F>(
    missions: Value,
    test: impl FnOnce(Server, [Client; N]) -> F,
) where
    F: Future<Output = ()> + Send + 'static,
{
    let folder = folder_with(missions);
    run(folder.0.clone(), json!({}), test).await;
}

/// Runs a test with one browser the size of a small phone, and a server with these missions.
async fn with_phone<F>(missions: Value, test: impl FnOnce(Server, Client) -> F)
where
    F: Future<Output = ()> + Send + 'static,
{
    let folder = folder_with(missions);
    let screen = json!({ "width": 375, "height": 667, "pixelRatio": 1.0, "touch": true });
    let phone = json!({ "mobileEmulation": { "deviceMetrics": screen } });
    run(folder.0.clone(), phone, |server, [browser]| test(server, browser)).await;
}

/// What the server needs in its working directory.
fn folder_with(missions: Value) -> Folder {
    static COUNT: AtomicUsize = AtomicUsize::new(0);
    let count = COUNT.fetch_add(1, Ordering::Relaxed);
    let name = format!("missions-{}-{count}", std::process::id());
    let folder = Folder(Path::new(env!("CARGO_TARGET_TMPDIR")).join(name));
    // An earlier run that was cut short may have had the same process ID.
    let _ = fs::remove_dir_all(&folder.0);
    fs::create_dir(&folder.0).unwrap();
    fs::write(folder.0.join("missions.json"), missions.to_string()).unwrap();
    symlink(concat!(env!("CARGO_MANIFEST_DIR"), "/assets"), folder.0.join("assets")).unwrap();
    folder
}

/// Closes the browsers even when the test fails.
async fn run<const N: usize, F>(
    directory: PathBuf,
    extra_options: Value,
    test: impl FnOnce(Server, [Client; N]) -> F,
) where
    F: Future<Output = ()> + Send + 'static,
{
    let mut driver = Process(
        Command::new("chromedriver")
            .arg("--port=0")
            .stdout(Stdio::piped())
            .spawn()
            .expect("chromedriver, which the browser dev shell has"),
    );
    let mut output = BufReader::new(driver.0.stdout.take().unwrap());
    let mut said = String::new();
    let port: u16 = loop {
        let start = said.len();
        let length = output.read_line(&mut said).unwrap();
        assert!(length > 0, "chromedriver stopped: {said}");
        if let Some((_, port)) = said[start..].split_once("successfully on port ") {
            break port.trim_end().trim_end_matches('.').parse().unwrap();
        }
    };

    let mut options = json!({
        "binary": std::env::var("CHROMIUM").expect("CHROMIUM, which the browser dev shell sets"),
        // Only the server under test can be reached, so the web fonts cannot slow a test down.
        "args": ["--headless=new", "--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE 127.0.0.1"],
    });
    options.as_object_mut().unwrap().extend(extra_options.as_object().unwrap().clone());
    let capabilities = json!({ "goog:chromeOptions": options }).as_object().unwrap().clone();
    let mut browsers = vec![];
    for _ in 0..N {
        let browser = ClientBuilder::new(HttpConnector::new())
            .capabilities(capabilities.clone())
            .connect(&format!("http://127.0.0.1:{port}"))
            .await
            .unwrap();
        browsers.push(browser);
    }

    let server = Server::start(directory).await;
    let result = tokio::spawn(test(server, browsers.clone().try_into().unwrap())).await;
    for browser in browsers {
        let _ = browser.close().await;
    }
    if let Err(failure) = result {
        std::panic::resume_unwind(failure.into_panic());
    }
}

/// Waits until a script returns true. It may fail while the browser moves to another page.
async fn wait_until(browser: &Client, script: &str) {
    let deadline = Instant::now() + PATIENCE;
    while browser.execute(script, vec![]).await.ok() != Some(Value::Bool(true)) {
        if Instant::now() > deadline {
            let url = browser.current_url().await.unwrap();
            panic!("never true: {script}\n{url}\n{}", browser.source().await.unwrap());
        }
        sleep(Duration::from_millis(50)).await;
    }
}

/// Has the browser run a script in every page it opens from now on, before the page's own.
async fn run_in_every_page(browser: &Client, script: &str) {
    browser.issue_cmd(RunInEveryPage(script.to_string())).await.unwrap();
}

/// WebDriver has no command for this, but chromedriver passes on those of Chromium itself.
#[derive(Debug)]
struct RunInEveryPage(String);

impl WebDriverCompatibleCommand for RunInEveryPage {
    fn endpoint(&self, base: &Url, session: Option<&str>) -> Result<Url, ParseError> {
        base.join(&format!("session/{}/goog/cdp/execute", session.unwrap()))
    }

    fn method_and_body(&self, _: &Url) -> (Method, Option<String>) {
        let command = json!({
            "cmd": "Page.addScriptToEvaluateOnNewDocument",
            "params": { "source": self.0 },
        });
        (Method::POST, Some(command.to_string()))
    }
}
