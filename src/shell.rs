//! The frame around every page: its tab, its navigation links and its styles. Also the notice
//! page, for when there is nothing else to show.

use askama::Template;
use axum::{
    http::StatusCode,
    response::{Html, IntoResponse, Response},
};
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::LazyLock;

use crate::draw::random_seed;

/// The tab a page belongs to.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Solo,
    Coop,
    Loadout,
    Traitor,
    Everything,
    /// PROTOTYPE
    Home,
}

/// What `base.html` needs. Every page template holds one in a field called `shell`.
/// Pages only make one: the rest is public because templates compile in their page's module.
pub struct Shell {
    tab: Tab,
    /// Carried by the links to the other tabs.
    pub seed: String,
}

impl Shell {
    /// For a page without a seed of its own. The links to seeded pages get a fresh one.
    pub fn new(tab: Tab) -> Self {
        Self::seeded(tab, random_seed())
    }

    /// For a page about a seed, which stays the same when switching tabs.
    pub fn seeded(tab: Tab, seed: String) -> Self {
        Self { tab, seed }
    }

    pub fn is(&self, tab: Tab) -> bool {
        self.tab == tab
    }

    /// The class on `<body>`, which style.css and app.js go by.
    pub fn class(&self) -> &'static str {
        match self.tab {
            Tab::Solo => "solo",
            Tab::Coop => "coop",
            Tab::Loadout => "randomizer",
            Tab::Traitor => "traitor",
            Tab::Everything => "all",
            Tab::Home => "home",
        }
    }

    /// PROTOTYPE
    pub fn variant(&self) -> &'static str {
        crate::prototype::variant()
    }

    /// PROTOTYPE: variant A or one of its versions.
    pub fn front_door(&self) -> bool {
        self.variant().starts_with('A')
    }

    /// PROTOTYPE
    pub fn label(&self) -> &'static str {
        match self.tab {
            Tab::Solo => "Solo",
            Tab::Coop => "Co-op",
            Tab::Loadout => "Loadout",
            Tab::Traitor => "Traitor",
            Tab::Everything => "Everything",
            Tab::Home => "Home",
        }
    }

    /// Goes in the stylesheet and script URLs. Files in the Nix store all carry the same
    /// modification time, so without it browsers would keep old copies after a deploy.
    pub fn asset_version(&self) -> &'static str {
        static VERSION: LazyLock<String> = LazyLock::new(|| {
            let mut hasher = DefaultHasher::new();
            include_str!("../assets/style.css").hash(&mut hasher);
            include_str!("../assets/app.js").hash(&mut hasher);
            format!("{:x}", hasher.finish())
        });
        &VERSION
    }
}

pub fn page(template: impl Template) -> Response {
    Html(template.render().unwrap()).into_response()
}

#[derive(Template)]
#[template(path = "notice.html")]
struct NoticeTemplate {
    shell: Shell,
    title: String,
    text: &'static str,
}

pub fn notice(status: StatusCode, tab: Tab, title: impl ToString, text: &'static str) -> Response {
    let template = NoticeTemplate { shell: Shell::new(tab), title: title.to_string(), text };
    (status, page(template)).into_response()
}
