//! Follows the live lobby page in a real browser, against the real server. Needs Chromium, so
//! these only run when asked for:
//!
//! nix develop .#browser -c cargo test --test lobby_page -- --ignored

use fantoccini::{Client, ClientBuilder, Locator};
use hyper_util::client::legacy::connect::HttpConnector;
use serde_json::{json, Value};
use std::future::Future;
use std::io::{BufRead, BufReader};
use std::net::{TcpListener, TcpStream};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};
use tokio::time::sleep;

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

struct Server {
    port: u16,
    process: Option<Process>,
}

impl Server {
    async fn start() -> Self {
        let free = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = free.local_addr().unwrap().port();
        drop(free);
        let mut server = Self { port, process: None };
        server.restart().await;
        server
    }

    /// Lobbies are only kept in memory, so this loses them all.
    async fn restart(&mut self) {
        self.process = None;
        let child = Command::new(env!("CARGO_BIN_EXE_beerio"))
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

/// Runs a test with a server and some browsers that share nothing, one per person. Closes the
/// browsers even when the test fails.
async fn with_browsers<const N: usize, F>(test: impl FnOnce(Server, [Client; N]) -> F)
where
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

    let options = json!({
        "binary": std::env::var("CHROMIUM").expect("CHROMIUM, which the browser dev shell sets"),
        // Only the server under test can be reached, so the web fonts cannot slow a test down.
        "args": ["--headless=new", "--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE 127.0.0.1"],
    });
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

    let server = Server::start().await;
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

async fn wait_for_text(browser: &Client, text: &str) {
    wait_until(browser, &format!("return document.body.innerText.includes({})", json!(text))).await;
}

/// The names of the players, as the live part of the page lists them.
async fn wait_for_players(browser: &Client, names: &[&str]) {
    let script = format!(
        "return JSON.stringify([...document.querySelectorAll('.players li')]
            .map((li) => li.firstChild.textContent.trim())) === JSON.stringify({})",
        json!(names)
    );
    wait_until(browser, &script).await;
}

async fn enter_name(browser: &Client, name: &str) {
    let field = browser.find(Locator::Css("#name")).await.unwrap();
    field.clear().await.unwrap();
    field.send_keys(name).await.unwrap();
    // The first one on both pages with a name field. It is not always inside the form.
    click(browser, "button[type=submit]").await;
}

async fn click(browser: &Client, selector: &str) {
    loop {
        match browser.find(Locator::Css(selector)).await.unwrap().click().await {
            // A live update replaced it before the click.
            Err(error) if error.is_stale_element_reference() => continue,
            result => return result.unwrap(),
        }
    }
}

/// Opens a lobby and returns its address.
async fn create(server: &Server, browser: &Client, name: &str) -> String {
    browser.goto(&server.url("/traitor/create")).await.unwrap();
    enter_name(browser, name).await;
    wait_for_players(browser, &[name]).await;
    browser.current_url().await.unwrap().to_string()
}

async fn join(browser: &Client, lobby: &str, name: &str) {
    browser.goto(lobby).await.unwrap();
    enter_name(browser, name).await;
}

#[tokio::test]
#[ignore = "needs a browser"]
async fn starting_the_game_shows_every_player_their_role() {
    with_browsers(|server, [ann, bob, cat]| async move {
        let lobby = create(&server, &ann, "Ann").await;
        join(&bob, &lobby, "Bob").await;
        join(&cat, &lobby, "Cat").await;
        for browser in [&ann, &bob, &cat] {
            wait_for_players(browser, &["Ann", "Bob", "Cat"]).await;
        }
        click(&ann, "form[action$='/start'] button").await;
        for browser in [&ann, &bob, &cat] {
            wait_until(browser, "return document.querySelector('#role') !== null").await;
            assert_eq!(browser.current_url().await.unwrap().as_str(), lobby);
        }
    })
    .await;
}

#[tokio::test]
#[ignore = "needs a browser"]
async fn a_kicked_player_is_told_and_can_join_again() {
    with_browsers(|server, [ann, bob]| async move {
        let lobby = create(&server, &ann, "Ann").await;
        join(&bob, &lobby, "Bob").await;
        wait_for_players(&ann, &["Ann", "Bob"]).await;
        click(&ann, "form[action*='/kick/'] button").await;
        wait_for_text(&bob, "The owner removed you").await;
        wait_for_players(&ann, &["Ann"]).await;
        enter_name(&bob, "Bob").await;
        wait_for_players(&ann, &["Ann", "Bob"]).await;
    })
    .await;
}

#[tokio::test]
#[ignore = "needs a browser"]
async fn a_page_whose_lobby_was_lost_in_a_restart_says_so() {
    with_browsers(|mut server, [ann]| async move {
        create(&server, &ann, "Ann").await;
        server.restart().await;
        wait_for_text(&ann, "Lobby not found").await;
    })
    .await;
}

/// Browsers differ in which pages they keep for the back button, so the events of leaving and
/// returning are made up here. This page is the answer to a form, which a reload sends again.
#[tokio::test]
#[ignore = "needs a browser"]
async fn returning_to_a_rejected_name_reconnects_without_sending_it_again() {
    with_browsers(|server, [ann, bob, cat]| async move {
        let lobby = create(&server, &ann, "Ann").await;
        join(&bob, &lobby, "Ann").await;
        wait_for_text(&bob, "That name is taken").await;
        let event = |name: &str| {
            format!("dispatchEvent(new PageTransitionEvent('{name}', {{ persisted: true }}))")
        };
        bob.execute(&format!("window.kept = true; {}", event("pagehide")), vec![]).await.unwrap();

        // Bob's page has let go of its connection, so it misses Cat.
        join(&cat, &lobby, "Cat").await;
        wait_for_players(&ann, &["Ann", "Cat"]).await;
        sleep(Duration::from_millis(300)).await;
        wait_for_players(&bob, &["Ann"]).await;

        bob.execute(&event("pageshow"), vec![]).await.unwrap();
        wait_for_players(&bob, &["Ann", "Cat"]).await;
        wait_until(&bob, "return window.kept === true").await;
        wait_for_text(&bob, "That name is taken").await;
    })
    .await;
}
