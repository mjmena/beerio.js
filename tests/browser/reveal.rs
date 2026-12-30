//! Keeps a draw secret on a first visit, then reveals it. What a seed draws is tested in `draw`,
//! so any draw will do here.

use super::{run_in_every_page, wait_until, with_phone};
use fantoccini::Client;
use serde_json::{json, Value};

/// Every co-op draw is Relay with a race mission, and has more rules than fit on a phone.
pub fn missions() -> Value {
    let rule = "A rule that is long enough to take up two lines on the screen of a small phone";
    json!({
        "missions": [
            { "name": "Fruit", "description": "" },
            { "name": "Kit", "description": "" },
            { "name": "Lap", "description": "" },
        ],
        "coop_granprix": [{
            "name": "Relay",
            "description": "",
            "details": vec![rule; 12],
            "extras": [{ "type": "random", "pick": "race_mission" }],
        }],
        "coop_race": [
            { "name": "Hands", "description": "" },
            { "name": "Feet", "description": "" },
        ],
    })
}

/// The path, what the button says, and the names of whatever is open, once the page has settled.
pub async fn page(browser: &Client) -> (String, String, Vec<String>) {
    let settled = "return document.readyState === 'complete'
        && !document.body.classList.contains('waiting')
        && !document.querySelector('.flash')";
    wait_until(browser, settled).await;
    let script = "return [
        location.pathname,
        document.querySelector('#draw').textContent,
        [...document.querySelectorAll('.open')]
            .filter((open) => open.checkVisibility())
            .map((open) => open.querySelector('.name, figcaption').textContent),
    ]";
    let state = browser.execute(script, vec![]).await.unwrap();
    serde_json::from_value(state).unwrap()
}

async fn tap_draw(browser: &Client) {
    browser.execute("document.querySelector('#draw').click()", vec![]).await.unwrap();
}

async fn reveal(browser: &Client) {
    tap_draw(browser).await;
    wait_until(browser, "return document.querySelector('#draw').textContent === 'Draw again'").await;
}

/// Checks that every drawn mission is above the button, with rules folded away to make room.
async fn check_fit(browser: &Client) {
    let fits = "const button = document.querySelector('#draw').getBoundingClientRect();
        return scrollY === 0 && [...document.querySelectorAll('.drawn')]
            .every((drawn) => drawn.getBoundingClientRect().bottom <= button.top)";
    assert_eq!(browser.execute(fits, vec![]).await.unwrap(), true);
    // Otherwise there was room to spare, and this proved nothing.
    let folded = "return document.querySelector('.folded') !== null";
    assert_eq!(browser.execute(folded, vec![]).await.unwrap(), true);
}

async fn visible_text(browser: &Client) -> String {
    let text = browser.execute("return document.body.innerText", vec![]).await.unwrap();
    text.as_str().unwrap().to_string()
}

#[tokio::test]
#[ignore = "needs a browser"]
async fn a_first_visit_gives_nothing_away() {
    with_phone(missions(), |server, browser| async move {
        browser.goto(&server.url("/12/coop")).await.unwrap();
        let (_, button, open) = page(&browser).await;
        assert_eq!(button, "Draw your mission");
        assert!(open.is_empty(), "{open:?}");
        let text = visible_text(&browser).await;
        assert!(text.contains("Relay"), "{text}");
        for secret in ["for this race", "Hands", "Feet"] {
            assert!(!text.contains(secret), "{text}");
        }
    })
    .await;
}

#[tokio::test]
#[ignore = "needs a browser"]
async fn the_reveal_shows_the_draw_of_this_link_above_the_button() {
    with_phone(missions(), |server, browser| async move {
        browser.goto(&server.url("/12/coop")).await.unwrap();
        page(&browser).await;
        // Eager taps: one right after the first, and one as soon as the draw is no longer secret,
        // while it is still being animated.
        let eager = "const button = document.querySelector('#draw');
            new MutationObserver((_, observer) => {
                if (document.body.classList.contains('secret')) return;
                observer.disconnect();
                window.tappedAt = button.textContent;
                button.click();
            }).observe(document.body, { attributeFilter: ['class'] });
            new MutationObserver((changes) => {
                if (changes.some((change) => change.target.matches('.flash'))) window.flashed = true;
            }).observe(document.body, { attributeFilter: ['class'], subtree: true });
            button.click();
            button.click();";
        browser.execute(eager, vec![]).await.unwrap();
        wait_until(&browser, "return document.querySelector('#draw').textContent === 'Draw again'")
            .await;

        let tapped = browser.execute("return window.tappedAt", vec![]).await.unwrap();
        assert_eq!(tapped, "Draw your mission", "the eager tap came too late, or never");
        let animated = browser.execute("return window.flashed === true", vec![]).await.unwrap();
        assert_eq!(animated, true, "the reveal was not animated");
        let (path, _, open) = page(&browser).await;
        assert_eq!(path, "/12/coop");
        assert_eq!(open.len(), 2, "{open:?}");
        assert_eq!(open[0], "Relay");
        assert!(visible_text(&browser).await.contains("And for this race"));

        check_fit(&browser).await;
    })
    .await;
}

#[tokio::test]
#[ignore = "needs a browser"]
async fn each_kind_of_draw_is_revealed_once() {
    with_phone(missions(), |server, browser| async move {
        browser.goto(&server.url("/12/coop")).await.unwrap();
        page(&browser).await;
        reveal(&browser).await;
        let revealed = page(&browser).await;

        browser.refresh().await.unwrap();
        assert_eq!(page(&browser).await, revealed);
        check_fit(&browser).await;

        browser.goto(&server.url("/12/solo")).await.unwrap();
        let (_, button, open) = page(&browser).await;
        assert_eq!(button, "Draw your missions");
        assert!(open.is_empty(), "{open:?}");
    })
    .await;
}

#[tokio::test]
#[ignore = "needs a browser"]
async fn drawing_again_shows_another_seed_without_a_secret() {
    with_phone(missions(), |server, browser| async move {
        browser.goto(&server.url("/12/coop")).await.unwrap();
        page(&browser).await;
        reveal(&browser).await;
        tap_draw(&browser).await;
        wait_until(&browser, "return location.pathname !== '/12/coop'").await;
        // The draw is open in the page as served, closes while it is animated, and opens again
        // when it lands. The animation starts in the same moment as `waiting` ends.
        let landed = "return document.readyState === 'complete'
            && !document.body.classList.contains('waiting')
            && document.querySelectorAll('.drawn.open').length === 2";
        wait_until(&browser, landed).await;

        let (path, button, open) = page(&browser).await;
        assert!(path.ends_with("/coop"), "{path}");
        assert_eq!(button, "Draw again");
        assert_eq!(open.len(), 2, "{open:?}");
        check_fit(&browser).await;
    })
    .await;
}

#[tokio::test]
#[ignore = "needs a browser"]
async fn a_loadout_reveals_all_four_parts() {
    with_phone(missions(), |server, browser| async move {
        browser.goto(&server.url("/12/randomizer")).await.unwrap();
        let (_, button, open) = page(&browser).await;
        assert_eq!(button, "Draw your loadout");
        assert!(open.is_empty(), "{open:?}");
        reveal(&browser).await;
        assert_eq!(page(&browser).await.2.len(), 4);
    })
    .await;
}

/// Holds the fonts back for a while, and notes what each frame shows: whether the page was seen
/// without its fonts, and whether the draw was seen before it was animated.
const SLOW_FONTS: &str = "
    let fontsIn = false;
    window.seen = { framesWithoutFonts: 0, pageWithoutFonts: false, drawTooEarly: false, animated: false };
    Object.defineProperty(document.fonts, 'ready', {
        value: new Promise((resolve) => setTimeout(() => { fontsIn = true; resolve(); }, 500)),
    });
    const visible = (element) => element.checkVisibility({ visibilityProperty: true });
    requestAnimationFrame(function look() {
        if (document.querySelector('.flash')) seen.animated = true;
        if (!fontsIn) {
            seen.framesWithoutFonts++;
            if (visible(document.querySelector('main'))) seen.pageWithoutFonts = true;
        }
        if (!seen.animated && [...document.querySelectorAll('.drawn.open')].some(visible)) {
            seen.drawTooEarly = true;
        }
        requestAnimationFrame(look);
    });";

/// What SLOW_FONTS noted on this page.
async fn seen(browser: &Client, what: &str) -> bool {
    let frames = browser.execute("return seen.framesWithoutFonts", vec![]).await.unwrap();
    // Otherwise the fonts were never waited for, and this proved nothing.
    assert!(frames.as_u64().unwrap() > 0, "no frame without fonts");
    let seen = browser.execute(&format!("return seen.{what}"), vec![]).await.unwrap();
    seen.as_bool().unwrap()
}

#[tokio::test]
#[ignore = "needs a browser"]
async fn pages_with_a_draw_or_missions_stay_hidden_until_the_fonts_are_in() {
    with_phone(missions(), |server, browser| async move {
        run_in_every_page(&browser, SLOW_FONTS).await;
        for path in ["/12/solo", "/12/coop", "/all_missions", "/12/randomizer"] {
            browser.goto(&server.url(path)).await.unwrap();
            let shown = "return document.querySelector('main')
                .checkVisibility({ visibilityProperty: true })";
            wait_until(&browser, shown).await;
            assert!(!seen(&browser, "pageWithoutFonts").await, "{path}");
        }
    })
    .await;
}

#[tokio::test]
#[ignore = "needs a browser"]
async fn drawing_again_shows_nothing_of_the_draw_before_it_is_animated() {
    with_phone(missions(), |server, browser| async move {
        run_in_every_page(&browser, SLOW_FONTS).await;
        for (kind, drawn) in [("solo", 2), ("coop", 2), ("randomizer", 4)] {
            let path = format!("/12/{kind}");
            browser.goto(&server.url(&path)).await.unwrap();
            page(&browser).await;
            reveal(&browser).await;
            tap_draw(&browser).await;
            wait_until(&browser, &format!("return location.pathname !== '{path}'")).await;
            let landed = format!(
                "return seen.animated && !document.querySelector('.flash')
                    && document.querySelectorAll('.drawn.open').length === {drawn}"
            );
            wait_until(&browser, &landed).await;
            assert!(!seen(&browser, "drawTooEarly").await, "{kind}");
        }
    })
    .await;
}
