//! Follows the live lobby page.

use super::{wait_until, with_browsers, with_browsers_and_missions, Server};
use fantoccini::{Client, Locator};
use serde_json::json;
use std::time::Duration;
use tokio::time::sleep;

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

/// Every co-op draw brings a race mission for each of four races.
fn missions() -> serde_json::Value {
    let named = |name: &str| json!({ "name": name, "description": "" });
    json!({
        "missions": [named("Fruit"), named("Kit")],
        "coop_granprix": [{
            "name": "Relay",
            "description": "",
            "extras": [{ "type": "random", "pick": "race_mission" }],
        }],
        "coop_race": [named("Hands"), named("Feet")],
    })
}

/// Starts a game of three, with everyone on the first race.
async fn start_game(server: &Server, [ann, bob, cat]: [&Client; 3]) {
    let lobby = create(server, ann, "Ann").await;
    join(bob, &lobby, "Bob").await;
    join(cat, &lobby, "Cat").await;
    wait_for_players(ann, &["Ann", "Bob", "Cat"]).await;
    click(ann, "form[action$='/start'] button").await;
    for browser in [ann, bob, cat] {
        wait_for_text(browser, "Race 1 of 4").await;
    }
}

#[tokio::test]
#[ignore = "needs a browser"]
async fn the_owner_moves_every_phone_on_to_the_next_race() {
    with_browsers_and_missions(missions(), |server, [ann, bob, cat]| async move {
        start_game(&server, [&ann, &bob, &cat]).await;
        assert!(bob.find(Locator::Css("#next-race")).await.is_err());
        click(&ann, "#next-race button").await;
        for browser in [&ann, &bob, &cat] {
            wait_for_text(browser, "Race 2 of 4").await;
        }

        // The other half of a double tap, on the button that took the place of the first.
        click(&ann, "#next-race button").await;
        sleep(Duration::from_secs(1)).await;
        for browser in [&ann, &bob, &cat] {
            wait_for_text(browser, "Race 2 of 4").await;
        }

        // Taps that keep coming until the page is replaced must not hold it back.
        sleep(Duration::from_secs(2)).await;
        let taps = "const button = document.querySelector('#next-race button');
            button.click();
            setInterval(() => button.click(), 2);";
        ann.execute(taps, vec![]).await.unwrap();
        for browser in [&ann, &bob, &cat] {
            wait_for_text(browser, "Race 3 of 4").await;
        }
    })
    .await;
}

#[tokio::test]
#[ignore = "needs a browser"]
async fn losing_the_lobby_takes_nobodys_role_away() {
    with_browsers_and_missions(missions(), |mut server, [ann, bob, cat]| async move {
        start_game(&server, [&ann, &bob, &cat]).await;
        for browser in [&ann, &bob, &cat] {
            browser.execute("window.kept = true", vec![]).await.unwrap();
        }
        server.restart().await;
        // This tap usually comes before the page has noticed.
        click(&ann, "#next-race button").await;
        wait_until(&ann, "return document.querySelector('#next-race') === null").await;
        // Long enough for every page to have reconnected.
        sleep(Duration::from_secs(5)).await;
        for browser in [&ann, &bob, &cat] {
            wait_until(browser, "return window.kept && document.querySelector('#role') !== null").await;
            wait_for_text(browser, "Race 1 of 4").await;
        }
    })
    .await;
}

/// The page notices on its own too, without a tap.
#[tokio::test]
#[ignore = "needs a browser"]
async fn the_next_race_is_not_offered_once_the_lobby_is_lost() {
    with_browsers_and_missions(missions(), |mut server, [ann, bob, cat]| async move {
        start_game(&server, [&ann, &bob, &cat]).await;
        server.restart().await;
        wait_until(&ann, "return document.querySelector('#next-race') === null").await;
        wait_for_text(&ann, "Race 1 of 4").await;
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
