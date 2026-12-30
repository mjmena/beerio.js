//! Gets around from the home page and between the modes.

use super::reveal::{missions, page};
use super::{wait_until, with_phone};
use fantoccini::{Client, Locator};

async fn tap(browser: &Client, selector: &str) {
    browser.find(Locator::Css(selector)).await.unwrap().click().await.unwrap();
}

/// What the home page offers to carry on with, or nothing.
async fn offer(browser: &Client) -> String {
    wait_until(browser, "return location.pathname === '/' && document.readyState === 'complete'").await;
    let script = "const resume = document.querySelector('#resume');
        return resume.checkVisibility() ? resume.innerText : ''";
    let text = browser.execute(script, vec![]).await;
    text.unwrap().as_str().unwrap().replace('\n', " ")
}

async fn open_lobby(browser: &Client) -> String {
    wait_until(browser, "return location.pathname === '/traitor/create'").await;
    browser.find(Locator::Css("#name")).await.unwrap().send_keys("Ann").await.unwrap();
    tap(browser, "button[form=create]").await;
    wait_until(browser, "return document.querySelector('.players .me') !== null").await;
    browser.current_url().await.unwrap().path().to_string()
}

#[tokio::test]
#[ignore = "needs a browser"]
async fn choosing_a_mode_draws_at_once_and_can_be_carried_on_with() {
    with_phone(missions(), |server, browser| async move {
        browser.goto(&server.url("/")).await.unwrap();
        assert_eq!(offer(&browser).await, "");
        tap(&browser, ".coop-mode").await;
        wait_until(&browser, "return document.querySelectorAll('.drawn.open').length === 1").await;
        let drawn = page(&browser).await;
        assert_eq!(drawn.1, "Next race");

        tap(&browser, ".modes [aria-label=Home]").await;
        let offer = offer(&browser).await;
        assert!(offer.starts_with("Carry on with Co-op Relay, "), "{offer}");
        tap(&browser, "#resume").await;
        wait_until(&browser, "return location.pathname.endsWith('/coop')").await;
        assert_eq!(page(&browser).await, drawn);
    })
    .await;
}

#[tokio::test]
#[ignore = "needs a browser"]
async fn switching_modes_keeps_each_draw() {
    with_phone(missions(), |server, browser| async move {
        browser.goto(&server.url("/")).await.unwrap();
        tap(&browser, ".band.solo-mode").await;
        wait_until(&browser, "return document.querySelectorAll('.drawn.open').length === 2").await;
        let solo = page(&browser).await;

        tap(&browser, ".modes .loadout-mode").await;
        wait_until(&browser, "return document.querySelectorAll('.parts .drawn.open').length === 4").await;
        assert_eq!(page(&browser).await.1, "Draw again");
        tap(&browser, ".modes .solo-mode").await;
        wait_until(&browser, "return location.pathname.endsWith('/solo')").await;
        assert_eq!(page(&browser).await, solo);
    })
    .await;
}

/// Someone else's link still starts out secret, and looking at it gives the home page nothing.
#[tokio::test]
#[ignore = "needs a browser"]
async fn a_secret_draw_is_not_given_away_on_the_home_page() {
    with_phone(missions(), |server, browser| async move {
        browser.goto(&server.url("/12/coop")).await.unwrap();
        assert_eq!(page(&browser).await.1, "Draw your mission");
        tap(&browser, ".modes [aria-label=Home]").await;
        assert_eq!(offer(&browser).await, "");
    })
    .await;
}

#[tokio::test]
#[ignore = "needs a browser"]
async fn traitor_leads_back_to_the_lobby_until_it_is_gone() {
    with_phone(missions(), |mut server, browser| async move {
        browser.goto(&server.url("/traitor/create")).await.unwrap();
        let lobby = open_lobby(&browser).await;
        let in_lobby = format!("return location.pathname === '{lobby}'");

        tap(&browser, ".modes .solo-mode").await;
        wait_until(&browser, "return location.pathname.endsWith('/solo')").await;
        page(&browser).await;
        tap(&browser, ".modes .traitor-mode").await;
        wait_until(&browser, &in_lobby).await;
        tap(&browser, ".modes [aria-label=Home]").await;
        assert_eq!(offer(&browser).await, format!("Carry on with Traitor Lobby {}", &lobby[9..]));

        // From inside a lobby, Traitor is the way to open another.
        tap(&browser, "#resume").await;
        wait_until(&browser, &in_lobby).await;
        tap(&browser, ".modes .traitor-mode").await;
        wait_until(&browser, "return location.pathname === '/traitor/create'").await;

        server.restart().await;
        browser.goto(&server.url(&lobby)).await.unwrap();
        tap(&browser, ".modes [aria-label=Home]").await;
        assert_eq!(offer(&browser).await, "");
        browser.goto(&server.url("/12/solo")).await.unwrap();
        page(&browser).await;
        tap(&browser, ".modes .traitor-mode").await;
        wait_until(&browser, "return location.pathname === '/traitor/create'").await;
    })
    .await;
}

/// A rejected name leaves the player at the address the form was sent to.
#[tokio::test]
#[ignore = "needs a browser"]
async fn traitor_leads_back_to_the_lobby_after_a_rejected_name() {
    with_phone(missions(), |server, browser| async move {
        browser.goto(&server.url("/traitor/create")).await.unwrap();
        let lobby = open_lobby(&browser).await;
        // Past the limit of the field, which would otherwise not let it be typed.
        let rename = "const name = document.querySelector('#name');
            name.value = 'a'.repeat(21);
            name.form.submit()";
        browser.execute(rename, vec![]).await.unwrap();
        wait_until(&browser, "return document.querySelector('.problem') !== null").await;

        tap(&browser, ".modes [aria-label=Home]").await;
        assert_eq!(offer(&browser).await, format!("Carry on with Traitor Lobby {}", &lobby[9..]));
        tap(&browser, "#resume").await;
        wait_until(&browser, &format!("return location.pathname === '{lobby}'")).await;
        tap(&browser, ".modes .solo-mode").await;
        wait_until(&browser, "return location.pathname.endsWith('/solo')").await;
        page(&browser).await;
        tap(&browser, ".modes .traitor-mode").await;
        wait_until(&browser, &format!("return location.pathname === '{lobby}'")).await;
    })
    .await;
}

/// Being refused says nothing about whether the player is still in the lobby. They are.
#[tokio::test]
#[ignore = "needs a browser"]
async fn traitor_leads_back_to_the_lobby_after_a_refused_start() {
    with_phone(missions(), |server, browser| async move {
        browser.goto(&server.url("/traitor/create")).await.unwrap();
        let lobby = open_lobby(&browser).await;
        // As when another player leaves just before the owner taps the button.
        let start = format!("const form = document.createElement('form');
            form.method = 'post';
            form.action = '{lobby}/start';
            document.body.append(form);
            form.submit()");
        browser.execute(&start, vec![]).await.unwrap();
        wait_until(&browser, "return document.body.innerText.includes('Not enough players')").await;

        tap(&browser, ".modes [aria-label=Home]").await;
        assert_eq!(offer(&browser).await, format!("Carry on with Traitor Lobby {}", &lobby[9..]));
    })
    .await;
}

#[tokio::test]
#[ignore = "needs a browser"]
async fn the_modes_and_home_page_fit_a_small_phone() {
    with_phone(missions(), |server, browser| async move {
        for path in ["/", "/12/solo", "/12/coop", "/12/randomizer", "/traitor/create", "/all_missions"] {
            browser.goto(&server.url(path)).await.unwrap();
            // Not whether each name fits its band: that takes the web font, which tests go without.
            let fits = "return document.documentElement.scrollWidth <= innerWidth";
            assert_eq!(browser.execute(fits, vec![]).await.unwrap(), true, "{path}");
        }
        browser.goto(&server.url("/")).await.unwrap();
        let fits = "return document.documentElement.scrollHeight <= innerHeight";
        assert_eq!(browser.execute(fits, vec![]).await.unwrap(), true);
    })
    .await;
}
