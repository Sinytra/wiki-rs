use std::collections::HashMap;

use wiki_content::fs::{ContentFs, DirEntry};
use wiki_content::homepage::{
    HomepageConfig, content_preview, parse_homepage, parse_homepage_translation, read_homepage,
};
use wiki_content::layout::{HomepageFile, Layout};
use wiki_domain::metadata::ProjectSchemaVersion;
use wiki_domain::pages::homepage::HomepageSectionType;
use wiki_domain::pages::links::{ResolvedLink, ResolvedLinkType};
use wiki_domain::tree::{ContentFileTreeEntry, FileType};

const EXAMPLE: &str = r##"
summary = "A technology-focused mod"
layout = ["description", "support", "navigation", "links"]
featured = ["$getting_started", "@:wrench"]

[links.discord]
url = "https://discord.gg/example"

[links.forum]
name = "Forums"
url = "https://forum.example.com"
icon = "MessageCircle"
color = "#5c9de4"

[sections.description]
body = '''
Shown on the homepage. $\frac{1}{2}$
'''

[sections.support]
body = '''
## <LifeBuoyIcon /> Support

Read the [$getting_started] guide, then ask on [Discord](https://discord.gg/example).
'''
"##;

struct MapFs(HashMap<&'static str, &'static str>);

impl ContentFs for MapFs {
    fn read_to_string(&self, path: &str) -> Option<String> {
        self.0.get(path).map(|s| s.to_string())
    }

    fn read_dir(&self, _path: &str) -> Option<Vec<DirEntry>> {
        None
    }

    fn exists(&self, path: &str) -> bool {
        self.0.contains_key(path)
    }
}

fn ids(config: &HomepageConfig) -> Vec<&str> {
    config.sections.iter().map(|s| s.id.as_str()).collect()
}

fn error(text: &str) -> String {
    match parse_homepage(text) {
        Ok(config) => panic!("expected an error, got: {config:?}\ninput: {text}"),
        Err(e) => e.to_string(),
    }
}

fn assert_error(text: &str, expected: &str) {
    let message = error(text);
    assert!(message.contains(expected), "{message:?} for {text}");
}

fn page(name: &str, icon: Option<&str>) -> ContentFileTreeEntry {
    ContentFileTreeEntry {
        r#ref: Some(name.to_owned()),
        name: name.to_owned(),
        icon: icon.map(str::to_owned),
        path: name.to_owned(),
        r#type: FileType::File,
        item_ids: Vec::new(),
        children: Vec::new(),
    }
}

fn folder(name: &str, children: Vec<ContentFileTreeEntry>) -> ContentFileTreeEntry {
    ContentFileTreeEntry {
        r#ref: None,
        r#type: FileType::Dir,
        children,
        ..page(name, None)
    }
}

#[test]
fn parses_full_example() {
    let config = parse_homepage(EXAMPLE).unwrap();
    assert_eq!(config.summary.as_deref(), Some("A technology-focused mod"));
    assert!(config.gallery);
    assert_eq!(
        ids(&config),
        ["description", "support", "navigation", "links"]
    );
    assert_eq!(
        config.sections[0].body.as_deref(),
        Some("Shown on the homepage. $\\frac{1}{2}$\n")
    );
    assert_eq!(config.sections[1].r#type, HomepageSectionType::Custom);

    let links: Vec<_> = config.links.iter().map(|l| l.id.as_str()).collect();
    assert_eq!(links, ["discord", "forum"]);
}

#[test]
fn empty_file_matches_defaults() {
    let config = parse_homepage("").unwrap();
    assert_eq!(config, HomepageConfig::default());
    assert_eq!(ids(&config), ["description", "navigation", "links"]);
}

#[test]
fn orders_sections() {
    let sections = "[sections.zebra]\nbody='z'\n[sections.apple]\nbody='a'\n";
    assert_eq!(
        ids(&parse_homepage(sections).unwrap()),
        ["description", "zebra", "apple", "navigation", "links"]
    );
    assert_eq!(
        ids(&parse_homepage(&format!("layout=['links','apple']\n{sections}")).unwrap()),
        ["links", "apple", "description", "zebra", "navigation"]
    );
}

#[test]
fn rejects_misplaced_and_unknown_keys() {
    let message = error("[links.forum]\nname='a'\nurl='https://a.b'\nlayout=['description']\n");
    assert!(message.contains("line 4"), "{message}");
    assert!(message.contains("unknown field `layout`"), "{message}");

    assert_error("sumary = 'a'", "unknown field `sumary`");
    assert_error("summary = 'a", "line 1");
    assert_error("body = \"\"\"\n\\(x\\)\n\"\"\"", "line 2");
}

#[test]
fn rejects_invalid_sections() {
    assert_error("layout = ['missing']", "section 'missing' doesn't exist");
    assert_error(
        "layout = ['links', 'links']",
        "'links' is listed more than once",
    );
    assert_error("layout = ['licenses']", "can't be moved");
    assert_error("[sections.navigation]\nbody='a'", "can't be customized");
    assert_error("[sections.licenses]\nbody='a'", "sinytra-wiki.json");
    assert_error("[sections.a]\ntitle='a'\nbody='a'", "unknown field `title`");
    assert_error("[sections.a]\nbody=' '", "sections.a: 'body' is required");
    assert_error("[sections.'A b']\nbody='a'", "ID may only contain");
}

#[test]
fn rejects_invalid_links() {
    assert_error("[links.discord]\nname='a'", "missing field `url`");
    assert_error(
        "[links.forum]\nurl='https://a.b'",
        "links.forum: 'name' is required",
    );
    assert_error("[links.modrinth]\nurl='https://a.b'", "sinytra-wiki.json");
    for url in ["http://a.b", "javascript:alert(1)", "https://", "/docs", ""] {
        assert_error(&format!("[links.discord]\nurl='{url}'"), "https://");
    }
    for color in ["red", "#fff", "#gggggg", "#5c9de4;"] {
        assert_error(
            &format!("[links.discord]\nurl='https://a.b'\ncolor='{color}'"),
            "#rrggbb",
        );
    }
}

#[test]
fn rejects_invalid_featured_pages() {
    assert_error("featured = ['@wrench']", "use '@:wrench'");
    assert_error("featured = ['@minecraft:stone']", "vanilla item");
    for link in ["wrench", "$", "+", "@:", "https://a.b"] {
        assert_error(&format!("featured = ['{link}']"), "is not a valid link");
    }
    assert_error("featured = ['$a', '$a']", "listed more than once");
    assert_error("featured = ['$a','$b','$c','$d','$e']", "at most 4 pages");
    assert!(parse_homepage("featured = ['$a','@:b','@mymod:c','+d']").is_ok());
}

#[test]
fn reports_all_problems_at_once() {
    let message = error("layout=['x']\nfeatured=['y']\n[links.z]\nurl='http://a.b'\n");
    assert_eq!(message.lines().count(), 4, "{message}");
}

#[test]
fn merges_translation() {
    let fs = MapFs(HashMap::from([
        ("homepage.toml", EXAMPLE),
        (
            "translated/de_de/homepage.toml",
            "summary=''\n[links.forum]\nname='Foren'\n[sections.support]\nbody='## Hilfe'\n[sections.removed]\nbody='x'\n",
        ),
    ]));
    let layout = Layout::new(ProjectSchemaVersion::V1);

    let (config, issues) = read_homepage(&fs, layout, Some("de_de"));
    assert!(issues.is_empty(), "{issues:?}");
    assert_eq!(config.summary.as_deref(), Some("A technology-focused mod"));
    assert_eq!(config.links[1].name.as_deref(), Some("Foren"));
    assert_eq!(config.links[1].url, "https://forum.example.com");
    assert_eq!(config.sections[1].body.as_deref(), Some("## Hilfe"));
    assert_eq!(config.sections.len(), 4);

    let (config, _) = read_homepage(&fs, layout, Some("fr_fr"));
    assert_eq!(config, parse_homepage(EXAMPLE).unwrap());

    assert!(parse_homepage_translation("[links.forum]\nurl='https://a.b'").is_err());
    assert!(parse_homepage_translation("layout=['links']").is_err());
}

#[test]
fn falls_back_when_files_are_invalid() {
    let fs = MapFs(HashMap::from([
        ("homepage.toml", "nope"),
        ("translated/de_de/homepage.toml", "summary='Hallo'\n"),
    ]));
    let layout = Layout::new(ProjectSchemaVersion::V1);
    let (config, issues) = read_homepage(&fs, layout, Some("de_de"));
    assert_eq!(config.summary.as_deref(), Some("Hallo"));
    assert_eq!(issues.len(), 1);
    assert_eq!(issues[0].path, "homepage.toml");
}

#[test]
fn builds_homepage_with_known_links() {
    let config = parse_homepage(EXAMPLE).unwrap();
    let mut requested = config.wiki_links();
    requested.sort();
    assert_eq!(requested, ["$getting_started", "@:wrench"]);

    let resolved = ResolvedLink {
        r#type: ResolvedLinkType::Docs,
        r#ref: "getting_started".to_owned(),
        title: Some("Getting started".to_owned()),
        icon: None,
        options: None,
    };
    let links = HashMap::from([("$getting_started".to_owned(), resolved)]);
    let homepage = config.build(&links, &[]);
    assert_eq!(homepage.featured.len(), 1);
    assert_eq!(homepage.featured[0].r#ref, "getting_started");
    assert_eq!(homepage.resolved_links.len(), 1);
    assert!(homepage.content.is_empty());
}

#[test]
fn previews_content() {
    let tree = [
        folder("empty", vec![folder("nested", vec![])]),
        folder(
            "tools",
            vec![
                folder(
                    "basic",
                    vec![page("hammer", None), page("wrench", Some("a:b"))],
                ),
                page("saw", Some("c:d")),
            ],
        ),
        page("loose", None),
    ];
    let preview = content_preview(&tree);
    assert_eq!(preview.len(), 1);
    assert_eq!(preview[0].name, "tools");
    assert_eq!(preview[0].page_count, 3);
    assert_eq!(preview[0].icon.as_deref(), Some("a:b"));

    let pages: Vec<_> = (0..10).map(|i| page(&i.to_string(), None)).collect();
    let preview = content_preview(&pages);
    assert_eq!(preview.len(), 8);
    assert_eq!(preview[0].r#ref.as_deref(), Some("0"));
}

#[test]
fn finds_homepage_files() {
    let v1 = Layout::new(ProjectSchemaVersion::V1);
    let legacy = Layout::new(ProjectSchemaVersion::Legacy);
    assert_eq!(v1.homepage_file("homepage.toml"), Some(HomepageFile::Main));
    assert_eq!(
        v1.homepage_file("translated/de_de/homepage.toml"),
        Some(HomepageFile::Translation)
    );
    assert_eq!(
        legacy.homepage_file(".translated/de_de/homepage.toml"),
        Some(HomepageFile::Translation)
    );
    for path in [
        "docs/homepage.toml",
        "translated/homepage.toml",
        "translated/de_de/docs/homepage.toml",
        "gradle/libs.versions.toml",
    ] {
        assert_eq!(v1.homepage_file(path), None, "{path}");
    }
}
