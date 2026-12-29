mod app;
mod lobby;
mod model;
mod state;
mod traitor;
mod view;

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt::init();

    let missions = std::fs::read_to_string("missions.json").expect("Failed to read missions.json");
    let missions = serde_json::from_str(&missions).expect("Failed to parse missions.json");

    let listener = tokio::net::TcpListener::bind("0.0.0.0:3000").await.unwrap();
    println!("Listening on http://0.0.0.0:3000");
    axum::serve(listener, app::build(missions)).await.unwrap();
}
