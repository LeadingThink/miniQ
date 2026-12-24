//! SKILL.md parsing and rendering.
//!
//! The same parser validates hand-written, installed and distilled skills,
//! so anything that parses here is guaranteed loadable everywhere.

use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum ParseError {
    #[error("SKILL.md must start with a `---` YAML frontmatter block")]
    MissingFrontmatter,
    #[error("frontmatter is not terminated with `---`")]
    UnterminatedFrontmatter,
    #[error("invalid frontmatter: {0}")]
    InvalidYaml(#[from] serde_yaml::Error),
    #[error(
        "invalid skill name: {0} (use lowercase Latin letters, Unicode letters, digits and dashes; Chinese names are supported)"
    )]
    InvalidName(String),
    #[error("description must not be empty")]
    EmptyDescription,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SkillOrigin {
    Bundled,
    #[default]
    User,
    Distilled,
    Installed,
}

fn default_version() -> u32 {
    1
}

/// Accept integer versions as well as semver-like strings (`"4.0.506"`,
/// common in third-party skill packs) by taking the leading major number;
/// anything unparseable falls back to 1 instead of rejecting the skill.
fn lenient_version<'de, D>(deserializer: D) -> Result<u32, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = serde_yaml::Value::deserialize(deserializer)?;
    Ok(match value {
        serde_yaml::Value::Number(n) => n
            .as_u64()
            .and_then(|v| u32::try_from(v).ok())
            .or_else(|| n.as_f64().filter(|f| *f >= 0.0).map(|f| f as u32))
            .unwrap_or(1),
        serde_yaml::Value::String(s) => s
            .trim()
            .trim_start_matches(['v', 'V'])
            .split('.')
            .next()
            .and_then(|major| major.parse().ok())
            .unwrap_or(1),
        _ => 1,
    })
}

/// Frontmatter of a SKILL.md.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillMeta {
    pub name: String,
    /// Optional human-facing label; `name` remains the stable directory and
    /// invocation identifier.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    pub description: String,
    #[serde(default = "default_version", deserialize_with = "lenient_version")]
    pub version: u32,
    #[serde(default)]
    pub origin: SkillOrigin,
    #[serde(default)]
    pub requires: SkillRequires,
    /// Empty = no extra restriction.
    #[serde(default)]
    pub allowed_tools: Vec<String>,
    /// Sub-agent roles this workflow delegates, each with its own model.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub agents: Vec<SkillAgentRole>,
}

/// One delegated role of a multi-model workflow skill.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillAgentRole {
    pub role: String,
    /// Exact provider model ID; omitted roles inherit the session model.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<String>,
    /// Hint that the role only reads and reports.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub read_only: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillRequires {
    #[serde(default)]
    pub bins: Vec<String>,
}

pub(crate) fn valid_name(name: &str) -> bool {
    let character_count = name.chars().count();
    !name.is_empty()
        && character_count <= 64
        && name.chars().all(|c| {
            c == '-'
                || c.is_ascii_lowercase()
                || c.is_ascii_digit()
                || (!c.is_ascii() && c.is_alphanumeric())
        })
        && !name.starts_with('-')
        && !name.ends_with('-')
}

/// Parse a SKILL.md into (meta, body).
pub fn parse_skill_md(content: &str) -> Result<(SkillMeta, String), ParseError> {
    let content = content.trim_start_matches('\u{feff}');
    let rest = content
        .strip_prefix("---")
        .ok_or(ParseError::MissingFrontmatter)?;
    let end = rest
        .find("\n---")
        .ok_or(ParseError::UnterminatedFrontmatter)?;
    let frontmatter = &rest[..end];
    let body_start = rest[end + 4..].find('\n').map(|i| end + 4 + i + 1);
    let body = match body_start {
        Some(idx) => rest[idx..].trim_start_matches('\n').to_string(),
        None => String::new(),
    };

    let meta: SkillMeta = serde_yaml::from_str(frontmatter)?;
    if !valid_name(&meta.name) {
        return Err(ParseError::InvalidName(meta.name));
    }
    if meta.description.trim().is_empty() {
        return Err(ParseError::EmptyDescription);
    }
    Ok((meta, body))
}

/// Render meta + body back into a SKILL.md string (used when saving
/// distilled or edited skills).
pub fn render_skill_md(meta: &SkillMeta, body: &str) -> String {
    let yaml = serde_yaml::to_string(meta).expect("skill meta serializes");
    format!("---\n{}---\n\n{}", yaml, body.trim_start())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "---\nname: weekly-report\ndescription: Generate a weekly report\nversion: 2\norigin: distilled\nrequires:\n  bins: [git]\n---\n\n## Steps\n1. run git log\n";

    #[test]
    fn semver_string_version_is_accepted() {
        let (meta, _) =
            parse_skill_md("---\nname: a\ndescription: d\nversion: '4.0.506'\n---\nbody\n")
                .unwrap();
        assert_eq!(meta.version, 4);
        let (meta, _) =
            parse_skill_md("---\nname: a\ndescription: d\nversion: v0.8.1\n---\nbody\n").unwrap();
        assert_eq!(meta.version, 0);
        let (meta, _) =
            parse_skill_md("---\nname: a\ndescription: d\nversion: beta\n---\nbody\n").unwrap();
        assert_eq!(meta.version, 1);
    }

    #[test]
    fn parse_roundtrip() {
        let (meta, body) = parse_skill_md(SAMPLE).unwrap();
        assert_eq!(meta.name, "weekly-report");
        assert_eq!(meta.version, 2);
        assert_eq!(meta.origin, SkillOrigin::Distilled);
        assert_eq!(meta.requires.bins, vec!["git"]);
        assert!(body.starts_with("## Steps"));

        let rendered = render_skill_md(&meta, &body);
        let (meta2, body2) = parse_skill_md(&rendered).unwrap();
        assert_eq!(meta2.name, meta.name);
        assert_eq!(body2, body);
    }

    #[test]
    fn display_name_parses_and_roundtrips() {
        let source = "---\nname: weekly-report\ndisplayName: 每周报告\ndescription: Generate a weekly report\n---\nbody\n";
        let (meta, body) = parse_skill_md(source).unwrap();
        assert_eq!(meta.display_name.as_deref(), Some("每周报告"));

        let rendered = render_skill_md(&meta, &body);
        assert!(rendered.contains("displayName: 每周报告"));
        let (roundtripped, roundtripped_body) = parse_skill_md(&rendered).unwrap();
        assert_eq!(roundtripped.name, "weekly-report");
        assert_eq!(roundtripped.display_name, meta.display_name);
        assert_eq!(roundtripped_body, body);
    }

    #[test]
    fn defaults_applied() {
        let (meta, _) =
            parse_skill_md("---\nname: simple\ndescription: a simple skill\n---\nbody").unwrap();
        assert_eq!(meta.version, 1);
        assert_eq!(meta.origin, SkillOrigin::User);
        assert_eq!(meta.display_name, None);
        assert!(meta.requires.bins.is_empty());
    }

    #[test]
    fn display_name_is_omitted_when_absent() {
        let (meta, _) =
            parse_skill_md("---\nname: simple\ndescription: a simple skill\n---\nbody").unwrap();
        let yaml = serde_yaml::to_string(&meta).unwrap();
        assert!(!yaml.contains("displayName"));
    }

    #[test]
    fn chinese_stable_names_parse_and_roundtrip() {
        let source =
            "---\nname: 中文文档整理-v2\ndescription: 汇总中文文档并生成整理结果\n---\n正文\n";
        let (meta, body) = parse_skill_md(source).unwrap();
        assert_eq!(meta.name, "中文文档整理-v2");
        assert_eq!(body, "正文\n");

        let rendered = render_skill_md(&meta, &body);
        let (roundtripped, roundtripped_body) = parse_skill_md(&rendered).unwrap();
        assert_eq!(roundtripped.name, meta.name);
        assert_eq!(roundtripped_body, body);
    }

    #[test]
    fn rejects_bad_input() {
        assert!(matches!(
            parse_skill_md("no frontmatter"),
            Err(ParseError::MissingFrontmatter)
        ));
        assert!(matches!(
            parse_skill_md("---\nname: x\n"),
            Err(ParseError::UnterminatedFrontmatter)
        ));
        assert!(matches!(
            parse_skill_md("---\nname: Bad Name!\ndescription: d\n---\n"),
            Err(ParseError::InvalidName(_))
        ));
        assert!(matches!(
            parse_skill_md("---\nname: 中文/技能\ndescription: d\n---\n"),
            Err(ParseError::InvalidName(_))
        ));
        assert!(matches!(
            parse_skill_md("---\nname: ok-name\ndescription: \"\"\n---\n"),
            Err(ParseError::EmptyDescription)
        ));
    }
}
