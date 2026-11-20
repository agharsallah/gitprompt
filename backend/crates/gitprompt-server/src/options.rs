//! What the server reads from the outside world, injectable so tests (and the desktop shell) control
//! it: the clock (`crate::clock`), the tool-version probe, git. Production defaults are [`AppOptions::default`].

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use gitprompt_capture::probe::{VersionCache, VersionProbe};
use gitprompt_core::JsonMap;
use gitprompt_core::git::{self, Commit, CommitsAfter, GitCache, HistoryCache};
use gitprompt_core::preferences::APPLIES_AT_START;
use gitprompt_core::spec::Spec;
use gitprompt_insights::zone::{MachineZone, Zone};

use crate::clock::{Clock, SystemClock};
use crate::dashboard::Dashboard;

/// The installed version of a tool (`version_cmd` of its spec), recorded in a prompt's context at
/// ingest and shown on the Connectors page. `None`: not installed, or no version command.
pub trait ToolVersionProbe: Send + Sync {
    fn version(&self, spec: &Spec) -> Option<String>;
}

/// Runs the spec's `version_cmd` (`gitprompt_capture::probe::VersionCache`: remembered for
/// `VERSION_MAX_AGE`, killed after `VERSION_TIMEOUT`, so a slow or missing tool never holds ingest
/// for long). Clones share one cache.
#[derive(Clone)]
pub struct ProbeVersions {
    cache: Arc<VersionCache>,
}

impl ProbeVersions {
    /// A fresh cache running the real commands.
    pub fn new() -> Self {
        ProbeVersions { cache: Arc::new(VersionCache::system()) }
    }
}

impl Default for ProbeVersions {
    fn default() -> Self {
        Self::new()
    }
}

impl std::fmt::Debug for ProbeVersions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProbeVersions").finish_non_exhaustive()
    }
}

impl ToolVersionProbe for ProbeVersions {
    fn version(&self, spec: &Spec) -> Option<String> {
        self.cache.tool_version(spec)
    }
}

/// The same version for every tool (tests). `FixedVersion(None)`: no tool installed.
#[derive(Clone, Debug)]
pub struct FixedVersion(pub Option<String>);

impl ToolVersionProbe for FixedVersion {
    fn version(&self, _spec: &Spec) -> Option<String> {
        self.0.clone()
    }
}

/// Git facts: the context recorded at ingest, the commits after a prompt (prompt detail), the
/// history of a story. Signatures mirror `gitprompt_core::git`.
pub trait GitProvider: Send + Sync {
    fn context(&self, cwd: Option<&Path>) -> JsonMap;
    fn commits(&self, root: &Path, start: Option<&str>, end: &str, since: &str) -> CommitsAfter;
    fn history(&self, root: &Path, since: &str, until: &str) -> Vec<Commit>;
    /// Whether the repository at `root` can have a commit whose hash starts with `prefix`; `true`
    /// unless it is known not to (a provider that cannot tell reads every repository).
    fn has_object(&self, _root: &Path, _prefix: &str) -> bool {
        true
    }
    /// Your git email (`git config user.email`): never a possible leak of yours.
    fn user_email(&self) -> Option<String> {
        None
    }
}

/// The user's `git` CLI, with the context memoized for `ttl` per directory (`core::git::GitCache`)
/// and each history kept until a branch moves, asked at most once per `ttl`
/// (`core::git::HistoryCache`).
#[derive(Debug)]
pub struct SystemGit {
    cache: GitCache,
    histories: HistoryCache,
    email: std::sync::OnceLock<Option<String>>,
}

impl SystemGit {
    pub fn new(ttl: Duration) -> Self {
        SystemGit { cache: GitCache::new(ttl), histories: HistoryCache::new(ttl), email: std::sync::OnceLock::new() }
    }
}

impl GitProvider for SystemGit {
    fn context(&self, cwd: Option<&Path>) -> JsonMap {
        self.cache.context(cwd)
    }
    fn commits(&self, root: &Path, start: Option<&str>, end: &str, since: &str) -> CommitsAfter {
        git::commits(root, start, end, since)
    }
    fn history(&self, root: &Path, since: &str, until: &str) -> Vec<Commit> {
        self.histories.history(root, since, until)
    }
    fn has_object(&self, root: &Path, prefix: &str) -> bool {
        git::has_object(root, prefix)
    }
    /// Read once per daemon, from the home folder (the global setting).
    fn user_email(&self) -> Option<String> {
        self.email.get_or_init(|| std::env::home_dir().and_then(|home| git::user_email(&home))).clone()
    }
}

/// No repository anywhere: empty context, no commits.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoGit;

impl GitProvider for NoGit {
    fn context(&self, _cwd: Option<&Path>) -> JsonMap {
        JsonMap::new()
    }
    fn commits(&self, _root: &Path, _start: Option<&str>, end: &str, _since: &str) -> CommitsAfter {
        CommitsAfter { until: end.to_owned(), ..CommitsAfter::default() }
    }
    fn history(&self, _root: &Path, _since: &str, _until: &str) -> Vec<Commit> {
        Vec::new()
    }
}

/// How a daemon keeps the prompt index up to date when much is left to index (a rules change, a
/// long downtime): a read indexes at most `inline` prompts itself and leaves a larger backlog to
/// the daemon's background indexer, which indexes `step` prompts per transaction (ingest and reads
/// go on between two steps, and a restart keeps the steps done).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IndexSteps {
    pub inline: usize,
    pub step: usize,
}

impl Default for IndexSteps {
    /// 100 prompts inline (what live capture leaves between two reads), 8 per step: a step holds
    /// the writer briefly, so a capture waiting for it stays within the hook forwarder's 2 s.
    fn default() -> Self {
        IndexSteps { inline: 100, step: 8 }
    }
}

#[derive(Clone)]
pub struct AppOptions {
    pub clock: Arc<dyn Clock>,
    pub tool_version: Arc<dyn ToolVersionProbe>,
    pub git: Arc<dyn GitProvider>,
    /// The built dashboard (`pnpm --dir web build`), served at `/` with its SPA fallback: a
    /// folder, or the copy compiled into the binary ([`Dashboard::Embedded`]).
    /// `None`: API only (unknown paths are 404).
    pub dashboard: Option<Dashboard>,
    /// Notices a stalled live-update subscriber may fall behind before older ones are dropped.
    pub bus_backlog: usize,
    /// Preference keys whose change needs a restart (`SettingsSaved::restart_required`).
    /// Default: `gitprompt_core::preferences::APPLIES_AT_START`.
    pub applies_at_start: Vec<String>,
    /// The `gitprompt` executable hooks should run (the desktop app's bundled sidecar). Set:
    /// connect and token rotation install the native forwarder form of each hook command
    /// (`gitprompt_capture::Connection::with_forwarder`), which spools payloads while GitPrompt is
    /// down, and the Connectors page compares installed entries against that form. `None`: the
    /// spec's curl commands.
    pub forwarder: Option<PathBuf>,
    /// The zone of local times the daemon schedules by (the weekly recap's day and hour).
    /// Default: the machine's ([`MachineZone`]); tests pin one.
    pub zone: Arc<dyn Zone>,
    /// `None` (default): every read indexes all it needs first (one-shot callers: the CLI, tests,
    /// benchmarks). `Some`: reads index a small backlog only and a background task the rest
    /// ([`crate::Service::keep_index`]); `crate::Daemon::start` sets it from its options.
    pub index_steps: Option<IndexSteps>,
}

impl std::fmt::Debug for AppOptions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AppOptions")
            .field("dashboard", &self.dashboard.is_some())
            .field("bus_backlog", &self.bus_backlog)
            .finish_non_exhaustive()
    }
}

impl Default for AppOptions {
    /// System clock, [`ProbeVersions`], [`SystemGit`] (2 s cache), no dashboard, backlog 100,
    /// `APPLIES_AT_START`, curl hooks (no forwarder), the machine's zone, indexing on read.
    fn default() -> Self {
        AppOptions {
            clock: Arc::new(SystemClock),
            tool_version: Arc::new(ProbeVersions::new()),
            git: Arc::new(SystemGit::new(Duration::from_secs(2))),
            dashboard: None,
            bus_backlog: 100,
            applies_at_start: APPLIES_AT_START.iter().map(|k| (*k).to_owned()).collect(),
            forwarder: None,
            zone: Arc::new(MachineZone),
            index_steps: None,
        }
    }
}
