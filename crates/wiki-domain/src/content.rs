use serde::de::Visitor;
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::HashMap;
use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
pub struct ResourceLocation {
    pub namespace: String,
    pub path: String,
}

impl ResourceLocation {
    pub const DEFAULT_NAMESPACE: &'static str = "minecraft";
    pub const COMMON_NAMESPACE: &'static str = "c";
    pub const NEOFORGE_NAMESPACE: &'static str = "neoforge";
    pub const FORGE_NAMESPACE: &'static str = "forge";
    pub const FABRIC_NAMESPACE: &'static str = "fabric";

    pub const BUILTIN_NAMESPACES: &'static [&'static str] = &[
        ResourceLocation::DEFAULT_NAMESPACE,
        ResourceLocation::COMMON_NAMESPACE,
        ResourceLocation::NEOFORGE_NAMESPACE,
        ResourceLocation::FORGE_NAMESPACE,
        ResourceLocation::FABRIC_NAMESPACE,
    ];

    pub fn new(namespace: impl Into<String>, path: impl Into<String>) -> Self {
        Self {
            namespace: namespace.into(),
            path: path.into(),
        }
    }

    pub fn minecraft(path: impl Into<String>) -> Self {
        Self::new(Self::DEFAULT_NAMESPACE, path)
    }

    pub fn parse(s: &str) -> Option<Self> {
        if !Self::validate(s) {
            return None;
        }
        let (namespace, path) = match s.split_once(':') {
            Some((ns, p)) => (ns.to_owned(), p.to_owned()),
            None => (Self::DEFAULT_NAMESPACE.to_owned(), s.to_owned()),
        };
        Some(Self { namespace, path })
    }

    pub fn parse_in_project(s: &str, modid: Option<&str>) -> Option<Self> {
        match s.strip_prefix(':') {
            Some(path) => Self::parse(&format!("{}:{path}", modid?)),
            None => Self::parse(s),
        }
    }

    fn validate(s: &str) -> bool {
        if s.is_empty() {
            return false;
        }
        let (namespace, path) = match s.split_once(':') {
            Some((ns, p)) => (ns, p),
            None => (Self::DEFAULT_NAMESPACE, s),
        };
        Self::is_valid_namespace(namespace) && Self::is_valid_path(path)
    }

    fn is_valid_namespace(s: &str) -> bool {
        !s.is_empty()
            && s.chars().all(|c| {
                c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-' || c == '.'
            })
    }

    fn is_valid_path(s: &str) -> bool {
        !s.is_empty()
            && s.chars().all(|c| {
                c.is_ascii_lowercase()
                    || c.is_ascii_digit()
                    || c == '_'
                    || c == '-'
                    || c == '.'
                    || c == '/'
            })
    }

    pub fn with_path_prefix(&self, prefix: &str) -> Self {
        ResourceLocation {
            namespace: self.namespace.clone(),
            path: prefix.to_owned() + &self.path,
        }
    }
}

impl<'de> Deserialize<'de> for ResourceLocation {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct ResourceLocationVisitor;

        impl<'de> Visitor<'de> for ResourceLocationVisitor {
            type Value = ResourceLocation;

            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("a resource location string such as \"namespace:path\" or \"path\"")
            }

            fn visit_str<E: serde::de::Error>(self, v: &str) -> Result<ResourceLocation, E> {
                ResourceLocation::parse(v)
                    .ok_or_else(|| E::custom(format!("invalid resource location: {v:?}")))
            }
        }

        deserializer.deserialize_str(ResourceLocationVisitor)
    }
}

impl fmt::Display for ResourceLocation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.namespace, self.path)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
pub struct ItemSlot {
    pub x: i32,
    pub y: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
pub struct GameRecipeType {
    pub id: String,
    pub localized_name: Option<String>,
    pub background: String,
    pub input_slots: HashMap<String, ItemSlot>,
    pub output_slots: HashMap<String, ItemSlot>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
pub struct ResolvedItem {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub project: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page_ref: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
pub struct ResolvedSlot {
    pub input: bool,
    pub slot: String,
    pub count: i32,
    pub items: Vec<ResolvedItem>,
    pub tag: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
pub struct RecipeIngredientSummary {
    pub count: i32,
    pub item: ResolvedItem,
    pub tag: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
pub struct RecipeSummary {
    pub inputs: Vec<RecipeIngredientSummary>,
    pub outputs: Vec<RecipeIngredientSummary>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
pub struct ResolvedGameRecipe {
    pub id: String,
    pub r#type: String,
    pub inputs: Vec<ResolvedSlot>,
    pub outputs: Vec<ResolvedSlot>,
    pub summary: RecipeSummary,
}
