use serde::Serialize;

use super::library;
use super::read::suggestion;

#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Error,
    Warning,
}

/// One problem of a project, as shown to the person or agent who has to fix it.
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Finding {
    pub code: &'static str,
    pub severity: Severity,
    /// Where it is, without the chosen entries that the message shows.
    #[serde(skip)]
    pub path: String,
    pub outputs: Vec<String>,
    pub scene: Option<String>,
    pub element: Option<String>,
    /// Seconds from the start of the scene.
    pub time: Option<f64>,
    pub message: String,
    pub fix: Option<String>,
}

impl Finding {
    /// An error at a path. It names no outputs yet.
    pub(super) fn error(code: &'static str, path: &str, message: String, fix: Option<String>) -> Finding {
        let after = |keys: &[&str]| path.split('/').skip_while(|step| !keys.contains(step)).nth(1).map(String::from);
        let scene = if path.starts_with("script/") { after(&["scenes"]) } else { None };
        let element = after(&["elements", "overrides"]);
        let message = library::shown(&message);
        Finding { code, severity: Severity::Error, path: path.into(), outputs: Vec::new(), scene, element, time: None, message, fix }
    }
}

/// The scene that findings are about, as one output sees it.
#[derive(Clone, Copy)]
pub(super) struct Site<'a> {
    pub output: &'a str,
    pub scene: &'a str,
}

impl Site<'_> {
    pub fn path(&self, place: &str) -> String {
        format!("script/scenes/{}/{place}", self.scene)
    }

    /// An error at a place such as `elements/<id>`, whose element may be a path into a repeat.
    pub fn error(&self, code: &'static str, place: &str, element: Option<&str>, message: String, fix: String) -> Finding {
        let path = self.path(place);
        let message = format!("{path}: {message}");
        let finding = Finding::error(code, &path, message, Some(fix));
        Finding { outputs: vec![self.output.into()], scene: Some(self.scene.into()), element: element.map(String::from), ..finding }
    }

    /// An error about a name that leads nowhere.
    pub fn unknown(&self, place: &str, element: Option<&str>, what: &str, name: &str, known: Vec<&str>) -> Finding {
        let (hint, fix) = match known.is_empty() {
            true => (String::new(), format!("add the {what} first")),
            false => suggestion(name, known.into_iter()),
        };
        self.error("unknown-reference", place, element, format!("there is no {what} \"{name}\"{hint}"), fix)
    }
}

/// Seconds as a finding shows them.
pub(super) fn rounded(seconds: f64) -> f64 {
    // Adding zero turns -0.0 into 0.0.
    (seconds * 1000.0).round() / 1000.0 + 0.0
}

/// The same problem in several outputs becomes one finding that names them all.
pub(super) fn merged(found: Vec<Finding>) -> Vec<Finding> {
    let mut merged: Vec<Finding> = Vec::new();
    for finding in found {
        let same = |f: &&mut Finding| (f.code, &f.path, &f.message) == (finding.code, &finding.path, &finding.message);
        match merged.iter_mut().find(same) {
            Some(known) => known.outputs.extend(finding.outputs.into_iter().filter(|o| !known.outputs.contains(o)).collect::<Vec<_>>()),
            None => merged.push(finding),
        }
    }
    merged
}
