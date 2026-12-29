use crate::lobby::Lobbies;
use crate::model::MissionsData;
use std::sync::Arc;

#[derive(Clone)]
pub struct AppState {
    pub missions: Arc<MissionsData>,
    pub lobbies: Lobbies,
}

impl AppState {
    pub fn new(missions: MissionsData) -> Self {
        Self {
            missions: Arc::new(missions),
            lobbies: Lobbies::default(),
        }
    }
}
