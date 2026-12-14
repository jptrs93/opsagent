use std::{
    collections::{BTreeMap, HashMap},
    fmt::Debug,
    sync::{Arc, Mutex},
};

#[derive(Debug, Default)]
pub struct Check {
    pub url: String,
    pub branch: Option<String>,
    pub commit: Option<String>,
    pub flake_path: Option<String>,
    pub list_branches: bool,
    pub list_commits: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Version {
    pub id: String,
    pub label: String,
    pub author: String,
    pub time: i64,
}

#[derive(Debug)]
pub struct Commit {
    pub version: Version,
    /// Repository-relative paths to regular flake files at this commit.
    pub flakes: Vec<String>,
}

#[derive(Debug)]
pub struct Snapshot {
    pub default_branch: String,
    /// Newest first on each branch.
    pub branches: BTreeMap<String, Vec<Commit>>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Finding {
    pub field: &'static str,
    pub ok: bool,
    pub message: &'static str,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Findings {
    pub selected_branch: Option<String>,
    pub checks: Vec<Finding>,
    pub branches: Option<Vec<String>>,
    pub versions: Option<Vec<Version>>,
}

/// A synchronous, in-memory lookup. Privileged providers must apply the
/// supplied credential on each lookup and keep private metadata isolated.
pub trait Provider: Debug + Send + Sync {
    /// Opt in only for local snapshots that never perform I/O.
    fn in_memory(&self) -> bool {
        false
    }
    fn snapshot(&self, url: &str, github_token: Option<&[u8]>) -> Option<Arc<Snapshot>>;
}

/// Host-published public repositories shared by all tenants. A lookup
/// holds the lock only while acquiring a reference to the current snapshot.
#[derive(Debug, Default)]
pub struct PublicCatalog {
    repositories: Mutex<HashMap<String, Arc<Snapshot>>>,
}

impl PublicCatalog {
    pub fn publish(&self, url: String, snapshot: Snapshot) {
        let snapshot = Arc::new(snapshot);
        let previous = self.repositories.lock().unwrap().insert(url, snapshot);
        drop(previous);
    }
}

impl Provider for PublicCatalog {
    fn in_memory(&self) -> bool {
        true
    }

    fn snapshot(&self, url: &str, _: Option<&[u8]>) -> Option<Arc<Snapshot>> {
        self.repositories.lock().unwrap().get(url).cloned()
    }
}

impl Findings {
    pub(crate) fn record(&mut self, field: &'static str, ok: bool, failure: &'static str) {
        self.checks.push(Finding {
            field,
            ok,
            message: if ok { "" } else { failure },
        });
    }
}

/// Check the selected revision against one coherent snapshot. Missing
/// metadata says only that the selection could not be verified here.
pub fn inspect(request: &Check, snapshot: Option<&Snapshot>) -> Findings {
    let mut result = Findings::default();
    result.record("url", snapshot.is_some(), "Repository unavailable");
    let Some(snapshot) = snapshot else {
        return result;
    };
    if request.list_branches {
        result.branches = Some(snapshot.branches.keys().cloned().collect());
    }
    let branch = request.branch.as_ref().unwrap_or(&snapshot.default_branch);
    let commits = snapshot.branches.get(branch);
    result.selected_branch = Some(branch.clone());
    result.record("branch", commits.is_some(), "Branch unavailable");
    let Some(commits) = commits else {
        return result;
    };
    if request.list_commits {
        result.versions = Some(commits.iter().map(|c| c.version.clone()).collect());
    }
    let selected = match &request.commit {
        Some(id) => {
            let found = commits.iter().find(|c| &c.version.id == id);
            result.record(
                "commit",
                found.is_some(),
                "Commit unavailable on selected branch",
            );
            found
        }
        None => commits.first(),
    };
    if let Some(path) = &request.flake_path {
        let found = selected.is_some_and(|c| c.flakes.contains(path));
        result.record("flake_path", found, "Flake unavailable at selected commit");
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn commit(id: &str, files: &[&str]) -> Commit {
        Commit {
            version: Version {
                id: id.into(),
                label: String::new(),
                author: String::new(),
                time: 0,
            },
            flakes: files.iter().map(|s| s.to_string()).collect(),
        }
    }

    #[test]
    fn checks_files_at_the_selected_revision_and_lists_only_requested_data() {
        let snapshot = Snapshot {
            default_branch: "main".into(),
            branches: [
                (
                    "main".into(),
                    vec![commit("latest", &[]), commit("older", &["flake.nix"])],
                ),
                ("preview".into(), vec![commit("candidate", &[])]),
            ]
            .into(),
        };
        let mut check = Check {
            flake_path: Some("flake.nix".into()),
            ..Default::default()
        };
        let head = inspect(&check, Some(&snapshot));
        assert!(!head.checks.last().unwrap().ok);
        assert_eq!(head.branches, None);
        assert_eq!(head.versions, None);
        check.commit = Some("older".into());
        assert!(inspect(&check, Some(&snapshot)).checks.iter().all(|f| f.ok));
        check.branch = Some("preview".into());
        let other = inspect(&check, Some(&snapshot));
        assert!(other.checks.iter().any(|f| f.field == "commit" && !f.ok));
        check.branch = Some("missing".into());
        let missing = inspect(&check, Some(&snapshot));
        assert!(missing.checks.iter().any(|f| f.field == "branch" && !f.ok));
    }
}
