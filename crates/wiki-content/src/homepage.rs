use std::collections::{HashMap, HashSet};
use std::fmt;

use indexmap::IndexMap;
use serde::de::value::MapAccessDeserializer;
use serde::de::{self, DeserializeOwned, MapAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};
use url::Url;
use wiki_domain::pages::homepage::{Homepage, HomepageLink, HomepageSection, HomepageSectionType};
use wiki_domain::pages::links::ResolvedLink;

use crate::fs::ContentFs;
use crate::json::strip_bom;
use crate::layout::{HOMEPAGE_FILE, HomepageFile, Layout};
use crate::links::{LinkTarget, is_special_link, parse_link};
use crate::markdown::{collect_links, parse_mdast};

pub const MAX_FEATURED: usize = 4;

const DESCRIPTION: &str = "description";
const GALLERY: &str = "gallery";
const NAVIGATION: &str = "navigation";
const LINKS: &str = "links";
const LICENSES: &str = "licenses";

const LINK_PRESETS: &[&str] = &["discord", "source", "issues", "kofi", "patreon", "youtube"];
const PLATFORM_LINKS: &[&str] = &["curseforge", "modrinth"];

const PLACEHOLDER_MODID: &str = "project";

#[derive(Debug, thiserror::Error)]
pub enum HomepageError {
    #[error("{0}")]
    Toml(String),
    #[error("{}", .0.join("\n"))]
    Validate(Vec<String>),
}

#[derive(Debug, Clone, Serialize)]
pub struct HomepageIssue {
    pub path: String,
    pub message: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawHomepage {
    summary: Option<String>,
    layout: Option<Vec<String>>,
    #[serde(default)]
    featured: Vec<String>,
    #[serde(default, deserialize_with = "deserialize_links")]
    links: IndexMap<String, RawLink>,
    #[serde(default)]
    sections: IndexMap<String, RawSection>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawLink {
    name: Option<String>,
    url: String,
    icon: Option<String>,
    color: Option<String>,
}

struct LinkOrUrl(RawLink);

impl<'de> Deserialize<'de> for LinkOrUrl {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct LinkVisitor;

        impl<'de> Visitor<'de> for LinkVisitor {
            type Value = RawLink;

            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("a URL or a table with 'url'")
            }

            fn visit_str<E: de::Error>(self, url: &str) -> Result<RawLink, E> {
                Ok(RawLink {
                    name: None,
                    url: url.to_owned(),
                    icon: None,
                    color: None,
                })
            }

            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<RawLink, A::Error> {
                RawLink::deserialize(MapAccessDeserializer::new(map))
            }
        }

        deserializer.deserialize_any(LinkVisitor).map(Self)
    }
}

fn deserialize_links<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<IndexMap<String, RawLink>, D::Error> {
    let links = IndexMap::<String, LinkOrUrl>::deserialize(deserializer)?;
    Ok(links.into_iter().map(|(id, link)| (id, link.0)).collect())
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawSection {
    body: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HomepageTranslation {
    summary: Option<String>,
    #[serde(default)]
    links: HashMap<String, LinkTranslation>,
    #[serde(default)]
    sections: HashMap<String, SectionTranslation>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct LinkTranslation {
    name: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct SectionTranslation {
    body: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HomepageConfig {
    pub summary: Option<String>,
    pub sections: Vec<HomepageSection>,
    pub links: Vec<HomepageLink>,
    pub featured: Vec<String>,
}

impl Default for HomepageConfig {
    fn default() -> Self {
        Self {
            summary: None,
            sections: ordered_sections(IndexMap::new(), None),
            links: Vec::new(),
            featured: Vec::new(),
        }
    }
}

fn parse_toml<T: DeserializeOwned>(text: &str) -> Result<T, HomepageError> {
    toml::from_str(strip_bom(text)).map_err(|e| HomepageError::Toml(e.to_string()))
}

fn non_blank(value: Option<String>) -> Option<String> {
    value.filter(|v| !v.trim().is_empty())
}

fn single_line(value: Option<String>) -> Option<String> {
    non_blank(value).map(|v| v.split_whitespace().collect::<Vec<_>>().join(" "))
}

pub fn parse_homepage(text: &str) -> Result<HomepageConfig, HomepageError> {
    let raw: RawHomepage = parse_toml(text)?;
    let layout = raw.layout.as_deref();

    let mut errors = Vec::new();
    check_sections(&raw.sections, &mut errors);
    check_layout(layout.unwrap_or_default(), &raw.sections, &mut errors);
    check_featured(&raw.featured, &mut errors);
    check_links(&raw.links, &mut errors);
    if !errors.is_empty() {
        return Err(HomepageError::Validate(errors));
    }

    Ok(HomepageConfig {
        summary: single_line(raw.summary),
        sections: ordered_sections(raw.sections, layout),
        links: raw
            .links
            .into_iter()
            .map(|(id, link)| HomepageLink {
                id,
                url: link.url,
                name: single_line(link.name),
                icon: non_blank(link.icon),
                color: link.color,
            })
            .collect(),
        featured: raw.featured,
    })
}

pub fn parse_homepage_translation(text: &str) -> Result<HomepageTranslation, HomepageError> {
    parse_toml(text)
}

pub fn validate_homepage_file(file: HomepageFile, text: &str) -> Result<(), HomepageError> {
    match file {
        HomepageFile::Main => parse_homepage(text).map(|_| ()),
        HomepageFile::Translation => parse_homepage_translation(text).map(|_| ()),
    }
}

fn is_valid_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
}

fn check_id(table: &str, id: &str, errors: &mut Vec<String>) {
    if !is_valid_id(id) {
        errors.push(format!(
            "{table}.{id:?}: ID may only contain lowercase letters, numbers, '-' and '_'"
        ));
    }
}

fn check_sections(sections: &IndexMap<String, RawSection>, errors: &mut Vec<String>) {
    for (id, section) in sections {
        match id.as_str() {
            DESCRIPTION => {}
            GALLERY | NAVIGATION | LINKS => {
                errors.push(format!(
                    "sections.{id}: this section is built in and can't be customized"
                ));
            }
            LICENSES => errors.push(format!(
                "sections.{id}: licenses are set in 'sinytra-wiki.json' and are always shown last"
            )),
            _ => {
                check_id("sections", id, errors);
                if section.body.as_ref().is_none_or(|b| b.trim().is_empty()) {
                    errors.push(format!("sections.{id}: 'body' is required"));
                }
            }
        }
    }
}

fn check_layout(
    layout: &[String],
    sections: &IndexMap<String, RawSection>,
    errors: &mut Vec<String>,
) {
    let mut seen = HashSet::new();
    for id in layout {
        if !seen.insert(id) {
            errors.push(format!("layout: '{id}' is listed more than once"));
        } else if id == LICENSES {
            errors.push("layout: licenses are always shown last and can't be moved".to_owned());
        } else if !matches!(id.as_str(), DESCRIPTION | GALLERY | NAVIGATION | LINKS)
            && !sections.contains_key(id)
        {
            errors.push(format!("layout: section '{id}' doesn't exist"));
        }
    }
}

fn check_featured(featured: &[String], errors: &mut Vec<String>) {
    if featured.len() > MAX_FEATURED {
        errors.push(format!(
            "featured: at most {MAX_FEATURED} pages are allowed, found {}",
            featured.len()
        ));
    }

    let mut seen = HashSet::new();
    for link in featured {
        if !seen.insert(link) {
            errors.push(format!("featured: '{link}' is listed more than once"));
            continue;
        }
        match parse_link(link, Some(PLACEHOLDER_MODID)).map(|l| l.target) {
            Some(LinkTarget::Vanilla { location }) => errors.push(format!(
                "featured: '{link}' is a vanilla item, use '@:{}' for an item from your project",
                location.path
            )),
            Some(LinkTarget::Content { .. }) => {}
            Some(LinkTarget::Docs { slug: target } | LinkTarget::Ref { r#ref: target })
                if !target.is_empty() => {}
            _ => errors.push(format!(
                "featured: '{link}' is not a valid link, expected '$page', '@:item' or '+ref'"
            )),
        }
    }
}

fn is_https_url(url: &str) -> bool {
    url.starts_with("https://") && Url::parse(url).is_ok()
}

fn is_hex_color(color: &str) -> bool {
    color
        .strip_prefix('#')
        .is_some_and(|hex| hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit()))
}

fn check_links(links: &IndexMap<String, RawLink>, errors: &mut Vec<String>) {
    for (id, link) in links {
        if PLATFORM_LINKS.contains(&id.as_str()) {
            errors.push(format!(
                "links.{id}: platform links are set in 'sinytra-wiki.json'"
            ));
            continue;
        }
        check_id("links", id, errors);
        if !LINK_PRESETS.contains(&id.as_str())
            && link.name.as_ref().is_none_or(|n| n.trim().is_empty())
        {
            errors.push(format!("links.{id}: 'name' is required"));
        }
        if !is_https_url(&link.url) {
            errors.push(format!(
                "links.{id}: 'url' must be a valid https:// address"
            ));
        }
        if link.color.as_ref().is_some_and(|c| !is_hex_color(c)) {
            errors.push(format!(
                "links.{id}: 'color' must be in the format '#rrggbb'"
            ));
        }
    }
}

fn section_type(id: &str) -> HomepageSectionType {
    match id {
        DESCRIPTION => HomepageSectionType::Description,
        GALLERY => HomepageSectionType::Gallery,
        NAVIGATION => HomepageSectionType::Navigation,
        LINKS => HomepageSectionType::Links,
        _ => HomepageSectionType::Custom,
    }
}

fn ordered_sections(
    mut sections: IndexMap<String, RawSection>,
    layout: Option<&[String]>,
) -> Vec<HomepageSection> {
    let mut order = layout.unwrap_or_default().to_vec();
    let gallery = layout.is_none().then_some(GALLERY);
    let default_order = std::iter::once(DESCRIPTION)
        .chain(gallery)
        .chain(
            sections
                .keys()
                .map(String::as_str)
                .filter(|id| *id != DESCRIPTION),
        )
        .chain([NAVIGATION, LINKS]);
    for id in default_order {
        if !order.iter().any(|o| o == id) {
            order.push(id.to_owned());
        }
    }

    order
        .into_iter()
        .map(|id| {
            let body = sections.shift_remove(&id).and_then(|s| s.body);
            HomepageSection {
                r#type: section_type(&id),
                id,
                body: non_blank(body),
            }
        })
        .collect()
}

impl HomepageConfig {
    pub fn translate(&mut self, translation: HomepageTranslation) {
        let HomepageTranslation {
            summary,
            mut links,
            mut sections,
        } = translation;

        if let Some(summary) = single_line(summary) {
            self.summary = Some(summary);
        }
        for link in &mut self.links {
            if let Some(name) = links.remove(&link.id).and_then(|t| single_line(t.name)) {
                link.name = Some(name);
            }
        }
        for section in &mut self.sections {
            let Some(translated) = sections.remove(&section.id) else {
                continue;
            };
            if !matches!(
                section.r#type,
                HomepageSectionType::Description | HomepageSectionType::Custom
            ) {
                continue;
            }
            if let Some(body) = non_blank(translated.body) {
                section.body = Some(body);
            }
        }
    }

    fn body_links(&self) -> HashSet<String> {
        self.sections
            .iter()
            .filter_map(|s| parse_mdast(s.body.as_deref()?).ok())
            .flat_map(|tree| collect_links(&tree))
            .filter(|link| is_special_link(link))
            .collect()
    }

    pub fn wiki_links(&self) -> Vec<String> {
        let mut links = self.body_links();
        links.extend(self.featured.iter().cloned());
        links.into_iter().collect()
    }

    pub fn build(self, links: &HashMap<String, ResolvedLink>) -> Homepage {
        let resolved_links = self
            .body_links()
            .into_iter()
            .filter_map(|link| links.get(&link).cloned().map(|resolved| (link, resolved)))
            .collect();
        Homepage {
            summary: self.summary,
            sections: self.sections,
            links: self.links,
            featured: self
                .featured
                .iter()
                .filter_map(|link| links.get(link).cloned())
                .collect(),
            resolved_links,
        }
    }
}

pub fn read_homepage(
    fs: &impl ContentFs,
    layout: Layout,
    locale: Option<&str>,
) -> (HomepageConfig, Vec<HomepageIssue>) {
    let mut issues = Vec::new();
    let mut issue = |path: &str, e: HomepageError| {
        issues.push(HomepageIssue {
            path: path.to_owned(),
            message: e.to_string(),
        });
    };

    let mut config = fs
        .read_to_string(HOMEPAGE_FILE)
        .and_then(|text| {
            parse_homepage(&text)
                .map_err(|e| issue(HOMEPAGE_FILE, e))
                .ok()
        })
        .unwrap_or_default();

    if let Some(locale) = locale {
        let path = layout.localized_path(HOMEPAGE_FILE, locale);
        if let Some(text) = fs.read_to_string(&path) {
            match parse_homepage_translation(&text) {
                Ok(translation) => config.translate(translation),
                Err(e) => issue(&path, e),
            }
        }
    }

    (config, issues)
}
