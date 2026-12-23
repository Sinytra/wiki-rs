use std::collections::HashMap;

use serde::Serialize;

use crate::pages::links::ResolvedLink;
use crate::tree::FileType;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
pub enum HomepageSectionType {
    Description,
    Navigation,
    Links,
    Custom,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
pub struct HomepageSection {
    pub id: String,
    pub r#type: HomepageSectionType,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
pub struct HomepageLink {
    pub id: String,
    pub url: String,
    /// Always present unless the link is a preset
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
pub struct HomepageContentEntry {
    pub name: String,
    pub path: String,
    pub r#type: FileType,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub r#ref: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    pub page_count: u32,
}

#[derive(Debug, Clone, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
pub struct Homepage {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    pub gallery: bool,
    pub sections: Vec<HomepageSection>,
    pub links: Vec<HomepageLink>,
    pub featured: Vec<ResolvedLink>,
    pub content: Vec<HomepageContentEntry>,
    /// Resolved wiki links used in section bodies
    pub resolved_links: HashMap<String, ResolvedLink>,
}
