//! Code link previews (GitHub and GitLab repositories, issues, pull/merge requests and commits).

use super::*;

/// The code host behind a preview.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CodePlatform {
    /// github.com.
    GitHub,
    /// gitlab.com or a self-hosted GitLab.
    GitLab,
}

/// The state of an issue or pull/merge request.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CodeState {
    /// Still open.
    Open,
    /// Closed without merging (or closed).
    Closed,
    /// Merged.
    Merged,
}

/// A repository card.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepoPreview {
    /// GitHub or GitLab.
    pub platform: CodePlatform,
    /// The repository URL.
    pub url: String,
    /// The repository name (owner/repo, or group/project on GitLab).
    pub name: String,
    /// The description, when set.
    pub description: Option<String>,
    /// The star count.
    pub stars: u64,
    /// The main language, when known.
    pub language: Option<String>,
}

/// An issue or pull/merge request card.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct IssuePreview {
    /// GitHub or GitLab.
    pub platform: CodePlatform,
    /// The issue, pull request or merge request URL.
    pub url: String,
    /// The repository name.
    pub repo: String,
    /// The issue or pull/merge request number.
    pub number: u64,
    /// The title.
    pub title: String,
    /// Open, closed or merged.
    pub state: CodeState,
    /// The author's login.
    pub author: String,
    /// The label names.
    pub labels: Vec<String>,
}

/// A commit card.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommitPreview {
    /// GitHub or GitLab.
    pub platform: CodePlatform,
    /// The commit URL.
    pub url: String,
    /// The repository name.
    pub repo: String,
    /// The short commit hash.
    pub sha: String,
    /// The commit title (first line of the message).
    pub title: String,
    /// The author's name.
    pub author: String,
}

/// The preview of a code link.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CodePreview {
    /// A repository.
    Repo(RepoPreview),
    /// An issue.
    Issue(IssuePreview),
    /// A pull request or merge request.
    PullRequest(IssuePreview),
    /// A commit.
    Commit(CommitPreview),
}

/// A code host in the code link previews settings: a built-in host, or a user-added GitLab host.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CodeHost {
    /// The hostname (`github.com`, `gitlab.com`, or a custom host).
    pub host: String,
    /// Whether the host is built in (it cannot be removed).
    pub built_in: bool,
    /// Whether a personal token is stored for the host.
    pub has_token: bool,
}
