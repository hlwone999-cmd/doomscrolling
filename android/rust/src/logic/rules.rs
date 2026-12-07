//! Bundled detection rules (`assets/detectors/v1.json`, compiled into the library).
//! Nothing is fetched: a fix needs an app update.

use serde::Deserialize;

pub const RULES_JSON: &str = include_str!("../../detectors/v1.json");

#[derive(Clone, Debug, Deserialize)]
pub struct VersionRange {
    pub min: i64,
    #[serde(default = "max_i64")]
    pub max: i64,
}

fn max_i64() -> i64 {
    i64::MAX
}
fn yes() -> bool {
    true
}
fn default_settle() -> i64 {
    250
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppRule {
    #[serde(rename = "package")]
    pub package_name: String,
    pub name: String,
    pub surface: String,
    #[serde(default)]
    pub pager_id_hints: Vec<String>,
    #[serde(default = "yes")]
    pub generic_fallback: bool,
    #[serde(default)]
    pub verified_versions: Vec<VersionRange>,
    #[serde(default)]
    pub count_only_main_feed: bool,
}

impl AppRule {
    pub fn is_verified(&self, version_code: Option<i64>) -> bool {
        version_code.is_some_and(|v| self.verified_versions.iter().any(|r| v >= r.min && v <= r.max))
    }

    pub fn hint_matches(&self, view_id: Option<&str>) -> bool {
        let Some(v) = view_id else { return false };
        if self.pager_id_hints.is_empty() {
            return false;
        }
        let entry = v.split_once(":id/").map_or(v, |(_, e)| e).to_lowercase();
        self.pager_id_hints.iter().any(|h| entry.contains(&h.to_lowercase()))
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Rules {
    pub version: i32,
    #[serde(default = "default_settle")]
    pub settle_ms: i64,
    pub apps: Vec<AppRule>,
}

impl Rules {
    pub fn bundled() -> Rules {
        serde_json::from_str(RULES_JSON).expect("bundled rules parse")
    }
    pub fn for_package(&self, pkg: &str) -> Option<&AppRule> {
        self.apps.iter().find(|a| a.package_name == pkg)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bundled_rules_parse() {
        let r = Rules::bundled();
        assert_eq!(r.settle_ms, 250);
        let ig = r.for_package("com.instagram.android").unwrap();
        assert!(ig.hint_matches(Some("com.instagram.android:id/clips_viewer_pager")));
        assert!(!ig.hint_matches(Some("com.instagram.android:id/feed")));
        assert!(!ig.is_verified(Some(1)));
        assert!(r.for_package("com.zhiliaoapp.musically").unwrap().count_only_main_feed);
    }
}
