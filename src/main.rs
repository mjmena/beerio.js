mod app;
mod draw;
mod lobby;
mod lobby_page;
mod model;
mod prototype;
mod shell;
mod state;
mod traitor;

const DEFAULT_PORT: u16 = 3000;

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt::init();

    let missions = std::fs::read_to_string("missions.json").expect("Failed to read missions.json");
    let missions = serde_json::from_str(&missions)
        .map_err(|e| e.to_string())
        .and_then(draw::Missions::new)
        .unwrap_or_else(|e| panic!("Mistake in missions.json: {e}"));

    let port = port();
    let listener = tokio::net::TcpListener::bind(("0.0.0.0", port))
        .await
        .unwrap_or_else(|e| panic!("Failed to listen on port {port}: {e}"));
    println!("Listening on http://0.0.0.0:{port}");
    axum::serve(listener, app::build(missions)).await.unwrap();
}

/// The port from `PORT`, or the default when it is unset. An invalid value
/// stops the server, since a proxy would be pointing at the wrong port.
fn port() -> u16 {
    match std::env::var_os("PORT") {
        None => DEFAULT_PORT,
        Some(value) => value
            .to_str()
            .and_then(|value| value.parse().ok())
            .unwrap_or_else(|| panic!("PORT must be a number from 0 to 65535, got {value:?}")),
    }
}
