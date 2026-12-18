//! GitHub sync transport for the personal fork.
//!
//! The existing sync engine (records, merge, conflicts, outbox) is transport-agnostic. This
//! transport stores each record as a JSON file under `records/` in a private GitHub repository
//! and appends one commit per upload batch. The branch `main` is the shared state; a commit SHA
//! is the checkpoint a device last fetched.

use crate::model::encoding::{base64_decode, base64_encode, hex, sha256_hex};
use crate::service::keychain::webhook_secrets::{Scope, platform};
use crate::store::SharedStore;
use crate::sync::record::{RecordName, SyncRecord};
use crate::sync::transport::{
    AccountStatus, ErrorKind, EventSink, RawRecord, SendFailure, SentDeleted, SentSaved,
    StagedChange, StagedOp, SyncTransport, TransportCommand, TransportEvent, TransportFactory,
};
use degenview_market_core::lock::lock;
use flate2::read::GzDecoder;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha1::{Digest, Sha1};
use std::collections::BTreeMap;
use std::io::Read;
use std::sync::mpsc::{self, Sender};
use std::time::Duration;

/// Local setting with the sync repository in `owner/name` form.
pub const REPO_SETTING: &str = "github_sync.repo";
/// Environment overrides, useful for tests and headless runs.
pub const REPO_ENV: &str = "DEGENVIEW_GITHUB_SYNC_REPO";
pub const TOKEN_ENV: &str = "DEGENVIEW_GITHUB_SYNC_TOKEN";
const BRANCH: &str = "main";
const API_BASE: &str = "https://api.github.com";
const RECORDS_DIR: &str = "records";
const GITHUB_SCOPE: Scope = Scope {
    service: "es.nico.degenview.gitsync",
    shared_group: false,
};
const TOKEN_ACCOUNT: &str = "token-v1";

/// Normalizes a repository input (`owner/name`, a GitHub URL, or with `.git`).
pub fn clean_repo(input: &str) -> Option<String> {
    let mut text = input.trim().trim_end_matches('/');
    if let Some(rest) = text.strip_prefix("https://github.com/") {
        text = rest;
    } else if let Some(rest) = text.strip_prefix("http://github.com/") {
        text = rest;
    }
    if let Some(rest) = text.strip_suffix(".git") {
        text = rest;
    }
    let (owner, name) = text.split_once('/')?;
    let valid = |part: &str| {
        !part.is_empty()
            && part.len() <= 100
            && part
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    };
    valid(owner).then_some(())?;
    valid(name).then_some(())?;
    Some(format!("{owner}/{name}"))
}

pub fn repo_from_store(store: &SharedStore) -> Option<String> {
    if let Some(repo) = std::env::var(REPO_ENV).ok().and_then(|v| clean_repo(&v)) {
        return Some(repo);
    }
    let raw = lock(store).setting::<String>(REPO_SETTING)?;
    clean_repo(&raw)
}

pub fn set_repo_in_store(store: &SharedStore, repo: &str) -> Result<String, String> {
    let repo = clean_repo(repo).ok_or_else(|| "Use the form owner/repo, e.g. kbhsv040/degenview-sync.".to_string())?;
    lock(store)
        .set_setting(REPO_SETTING, &repo)
        .map_err(|error| error.to_string())?;
    Ok(repo)
}

fn env_token() -> Option<String> {
    std::env::var(TOKEN_ENV)
        .ok()
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty())
}

pub fn saved_token() -> Option<String> {
    if let Some(token) = env_token() {
        return Some(token);
    }
    platform::read(GITHUB_SCOPE, TOKEN_ACCOUNT)
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty())
}

pub fn has_token() -> bool {
    env_token().is_some() || platform::exists(GITHUB_SCOPE, TOKEN_ACCOUNT)
}

pub fn save_token(token: &str) -> Result<(), String> {
    let token = token.trim();
    if token.is_empty() {
        return Err("The token is empty.".to_string());
    }
    platform::write(GITHUB_SCOPE, TOKEN_ACCOUNT, token).map_err(|error| error.0)
}

#[allow(dead_code)]
pub fn remove_token() -> Result<(), String> {
    platform::delete(GITHUB_SCOPE, TOKEN_ACCOUNT).map_err(|error| error.0)
}

// MARK: Transport

type Config = (String, String);

pub struct GithubFactory {
    store: SharedStore,
}

impl GithubFactory {
    pub fn new(store: SharedStore) -> Self {
        Self { store }
    }

    fn config(&self) -> Result<Config, String> {
        let repo = repo_from_store(&self.store)
            .ok_or_else(|| "GitHub Sync is not set up yet: enter the repository below.".to_string())?;
        let token = saved_token()
            .ok_or_else(|| "GitHub Sync is not set up yet: save a GitHub token below.".to_string())?;
        Ok((repo, token))
    }
}

impl TransportFactory for GithubFactory {
    fn environment(&self) -> Result<String, String> {
        let (repo, _) = self.config()?;
        Ok(format!("github:{repo}"))
    }

    fn create(&self, events: EventSink) -> Box<dyn SyncTransport + Send> {
        let config = self.config().ok();
        Box::new(GithubTransport::spawn(config, events))
    }
}

pub struct GithubTransport {
    tx: Sender<TransportCommand>,
}

impl GithubTransport {
    fn spawn(config: Option<Config>, events: EventSink) -> Self {
        let (tx, rx) = mpsc::channel::<TransportCommand>();
        let _ = std::thread::Builder::new()
            .name("degenview-github-sync".to_string())
            .spawn(move || worker(config, rx, events));
        Self { tx }
    }
}

impl SyncTransport for GithubTransport {
    fn send(&mut self, command: TransportCommand) {
        let _ = self.tx.send(command);
    }
}

fn worker(config: Option<Config>, rx: mpsc::Receiver<TransportCommand>, events: EventSink) {
    let mut checkpoint: Option<String> = None;
    let mut staged: Vec<StagedChange> = Vec::new();
    while let Ok(command) = rx.recv_timeout(Duration::from_secs(3600)) {
        match command {
            TransportCommand::Start { engine_state, .. } => {
                checkpoint = engine_state
                    .as_deref()
                    .and_then(parse_checkpoint);
                let _ = events(TransportEvent::Ready);
            }
            TransportCommand::Stop => {
                staged.clear();
            }
            TransportCommand::AccountCheck => {
                match &config {
                    Some((repo, token)) => match account_check(repo, token) {
                        Ok(user_hash) => {
                            let _ = events(TransportEvent::Account(AccountStatus::Available { user_hash }));
                        }
                        Err(failure) => {
                            let _ = events(TransportEvent::Error {
                                kind: failure.kind,
                                message: failure.message.clone(),
                            });
                            let _ = events(TransportEvent::Account(AccountStatus::NoAccount));
                        }
                    },
                    None => {
                        let _ = events(TransportEvent::Account(AccountStatus::NoAccount));
                    }
                }
            }
            TransportCommand::EnsureZone => {
                // The repository exists before sync is configured; nothing to create here. If the
                // branch is empty, Fetch reports no head and an upload creates the first commit.
            }
            TransportCommand::Stage { changes, .. } => {
                for change in changes {
                    if let Some(slot) = staged
                        .iter_mut()
                        .find(|old| old.outbox_seq == change.outbox_seq)
                    {
                        *slot = change;
                    } else {
                        staged.push(change);
                    }
                }
            }
            TransportCommand::Send => {
                let batch = std::mem::take(&mut staged);
                if batch.is_empty() {
                    continue;
                }
                match &config {
                    Some((repo, token)) => match send_batch(repo, token, &batch) {
                        Ok(events_out) => {
                            for event in events_out {
                                let _ = events(event);
                            }
                        }
                        Err(failure) => {
                            let _ = events(TransportEvent::SendFailed {
                                kind: failure.kind,
                                message: failure.message,
                            });
                        }
                    },
                    None => {
                        let _ = events(TransportEvent::SendFailed {
                            kind: ErrorKind::AccountUnavailable,
                            message: "GitHub Sync is not configured.".to_string(),
                        });
                    }
                }
            }
            TransportCommand::Fetch { id } => {
                match &config {
                    Some((repo, token)) => match fetch_changes(repo, token, checkpoint.clone()) {
                        Ok(outcome) => {
                            if !outcome.records.is_empty() || !outcome.deletions.is_empty() {
                                let _ = events(TransportEvent::Fetched {
                                    records: outcome.records,
                                    deletions: outcome.deletions,
                                });
                            }
                            if let Some(sha) = outcome.checkpoint {
                                checkpoint = Some(sha.clone());
                                let _ = events(TransportEvent::State(
                                    json!({"sha": sha}).to_string().into_bytes(),
                                ));
                            }
                            let _ = events(TransportEvent::FetchComplete { id });
                        }
                        Err(failure) => {
                            let _ = events(TransportEvent::FetchFailed {
                                id,
                                kind: failure.kind,
                                message: failure.message,
                            });
                        }
                    },
                    None => {
                        let _ = events(TransportEvent::FetchFailed {
                            id,
                            kind: ErrorKind::AccountUnavailable,
                            message: "GitHub Sync is not configured.".to_string(),
                        });
                    }
                }
            }
            TransportCommand::DeleteZone => {
                match &config {
                    Some((repo, token)) => match delete_all_records(repo, token) {
                        Ok(()) => {
                            checkpoint = None;
                            let _ = events(TransportEvent::ZoneDeleted);
                        }
                        Err(failure) => {
                            let _ = events(TransportEvent::Error {
                                kind: failure.kind,
                                message: failure.message,
                            });
                        }
                    },
                    None => {
                        let _ = events(TransportEvent::ZoneDeleted);
                    }
                }
            }
        }
    }
}

fn parse_checkpoint(bytes: &[u8]) -> Option<String> {
    let value: Value = serde_json::from_slice(bytes).ok()?;
    value.get("sha")?.as_str().map(str::to_string)
}

// MARK: Stored records

#[derive(Serialize, Deserialize)]
struct StoredRecord {
    name: String,
    schema_version: u32,
    revision: u64,
    origin_device: String,
    modified_ms: i64,
    payload: String,
}

impl StoredRecord {
    fn from_sync(record: &SyncRecord) -> Self {
        Self {
            name: record.name.render(),
            schema_version: record.schema_version,
            revision: record.revision,
            origin_device: record.origin_device.clone(),
            modified_ms: record.modified_ms,
            payload: base64_encode(&record.payload),
        }
    }

    fn into_raw(self, sha: &str) -> Option<RawRecord> {
        let payload = base64_decode(&self.payload)?;
        Some(RawRecord {
            name: self.name,
            schema_version: self.schema_version,
            revision: self.revision,
            origin_device: self.origin_device,
            modified_ms: self.modified_ms,
            payload,
            system_fields: sha.as_bytes().to_vec(),
        })
    }
}

// MARK: HTTP and GitHub API

#[derive(Debug)]
struct ApiError {
    kind: ErrorKind,
    message: String,
    status: Option<u16>,
}

impl ApiError {
    fn new(status: Option<u16>, message: impl Into<String>) -> Self {
        let status = status;
        let kind = match status {
            Some(401 | 403) => ErrorKind::Permission,
            Some(404) => ErrorKind::UnknownItem,
            Some(409 | 422) => ErrorKind::ServerRecordChanged,
            Some(429) => ErrorKind::RateLimited,
            Some(408 | 500..=599) => ErrorKind::Network,
            _ => ErrorKind::Unknown,
        };
        Self {
            kind,
            message: message.into(),
            status,
        }
    }

    fn network(message: impl Into<String>) -> Self {
        Self {
            kind: ErrorKind::Network,
            message: message.into(),
            status: None,
        }
    }

    fn stale_checkpoint() -> Self {
        Self {
            kind: ErrorKind::ChangeTokenExpired,
            message: "The sync checkpoint is no longer in the repository.".to_string(),
            status: Some(404),
        }
    }
}

struct ApiResponse {
    status: u16,
    body: String,
}

fn finish(result: Result<ureq::http::Response<ureq::Body>, ureq::Error>) -> Result<ApiResponse, ApiError> {
    let mut response = result.map_err(|error| ApiError::network(error.to_string()))?;
    let status = response.status().as_u16();
    let body = response
        .body_mut()
        .with_config()
        .limit(32 * 1024 * 1024)
        .read_to_string()
        .unwrap_or_default();
    Ok(ApiResponse { status, body })
}

fn new_agent() -> ureq::Agent {
    let config = crate::service::net::config_builder_for(API_BASE)
        .timeout_global(Some(Duration::from_secs(45)))
        .http_status_as_error(false)
        .max_redirects(0)
        .max_redirects_will_error(false)
        .build();
    ureq::Agent::new_with_config(config)
}

fn http(
    agent: &ureq::Agent,
    method: &str,
    url: &str,
    token: &str,
    body: Option<&str>,
) -> Result<ApiResponse, ApiError> {
    let auth = format!("Bearer {token}");
    let accept = "application/vnd.github+json";
    let version = "2022-11-28";
    let agent_version = concat!("DegenView-Fork/", env!("CARGO_PKG_VERSION"));
    let body = body.unwrap_or("");
    match method {
        "GET" => finish(
            agent
                .get(url)
                .header("Accept", accept)
                .header("Authorization", &auth)
                .header("X-GitHub-Api-Version", version)
                .header("User-Agent", agent_version)
                .call(),
        ),
        "POST" => finish(
            agent
                .post(url)
                .header("Accept", accept)
                .header("Authorization", &auth)
                .header("X-GitHub-Api-Version", version)
                .header("User-Agent", agent_version)
                .header("Content-Type", "application/json")
                .send(body),
        ),
        "PATCH" => finish(
            agent
                .patch(url)
                .header("Accept", accept)
                .header("Authorization", &auth)
                .header("X-GitHub-Api-Version", version)
                .header("User-Agent", agent_version)
                .header("Content-Type", "application/json")
                .send(body),
        ),
        "PUT" => finish(
            agent
                .put(url)
                .header("Accept", accept)
                .header("Authorization", &auth)
                .header("X-GitHub-Api-Version", version)
                .header("User-Agent", agent_version)
                .header("Content-Type", "application/json")
                .send(body),
        ),
        "DELETE" => finish(
            agent
                .delete(url)
                .header("Accept", accept)
                .header("Authorization", &auth)
                .header("X-GitHub-Api-Version", version)
                .header("User-Agent", agent_version)
                .call(),
        ),
        _ => Err(ApiError::network(format!("Unsupported HTTP method {method}"))),
    }
}

fn http_raw(
    agent: &ureq::Agent,
    url: &str,
    token: &str,
) -> Result<(u16, Vec<u8>, Option<String>), ApiError> {
    let auth = format!("Bearer {token}");
    let result = agent
        .get(url)
        .header("Accept", "application/vnd.github+json")
        .header("Authorization", &auth)
        .header("X-GitHub-Api-Version", "2022-11-28")
        .header("User-Agent", concat!("DegenView-Fork/", env!("CARGO_PKG_VERSION")))
        .call();
    let mut response = result.map_err(|error| ApiError::network(error.to_string()))?;
    let status = response.status().as_u16();
    let location = response
        .headers()
        .get("location")
        .and_then(|value| value.to_str().ok())
        .map(str::to_string);
    let bytes = response
        .body_mut()
        .with_config()
        .limit(64 * 1024 * 1024)
        .read_to_vec()
        .map_err(|error| ApiError::network(error.to_string()))?;
    Ok((status, bytes, location))
}

fn parse_json<T: for<'de> Deserialize<'de>>(response: &ApiResponse) -> Result<T, ApiError> {
    serde_json::from_str(&response.body)
        .map_err(|error| ApiError::new(Some(response.status), format!("GitHub sent an unreadable reply: {error}")))
}

fn check_status(response: ApiResponse, what: &str) -> Result<ApiResponse, ApiError> {
    match response.status {
        200..=299 => Ok(response),
        status => {
            let detail = serde_json::from_str::<Value>(&response.body)
                .ok()
                .and_then(|v| v.get("message").and_then(Value::as_str).map(str::to_string))
                .unwrap_or_else(|| response.body.chars().take(200).collect());
            let mut error = ApiError::new(Some(status), format!("GitHub {what} failed (HTTP {status}): {detail}"));
            if status == 403 && detail.to_ascii_lowercase().contains("rate limit") {
                error.kind = ErrorKind::RateLimited;
            }
            Err(error)
        }
    }
}

#[derive(Deserialize)]
struct RepoDto {
    full_name: String,
}

struct GitHub {
    repo: String,
    token: String,
    agent: ureq::Agent,
}

impl GitHub {
    fn new(repo: &str, token: &str) -> Self {
        Self {
            repo: repo.to_string(),
            token: token.to_string(),
            agent: new_agent(),
        }
    }

    fn url(&self, path: &str) -> String {
        format!("{API_BASE}/repos/{}{path}", self.repo)
    }

    fn get(&self, path: &str) -> Result<ApiResponse, ApiError> {
        let response = http(&self.agent, "GET", &self.url(path), &self.token, None)?;
        check_status(response, "request")
    }

    fn post(&self, path: &str, body: &Value) -> Result<ApiResponse, ApiError> {
        let text = body.to_string();
        let response = http(&self.agent, "POST", &self.url(path), &self.token, Some(&text))?;
        check_status(response, "request")
    }

    fn check_repo(&self) -> Result<(), ApiError> {
        let response = self.get("")?;
        let repo: RepoDto = parse_json(&response)?;
        if repo.full_name.eq_ignore_ascii_case(&self.repo) {
            Ok(())
        } else {
            Err(ApiError::new(Some(403), "The token belongs to a different repository."))
        }
    }

    fn head(&self) -> Result<Option<String>, ApiError> {
        let response = http(
            &self.agent,
            "GET",
            &self.url(&format!("/git/ref/heads/{BRANCH}")),
            &self.token,
            None,
        )?;
        if response.status == 404 || response.status == 409 {
            return Ok(None);
        }
        let response = check_status(response, "read branch")?;
        let value: Value = parse_json(&response)?;
        Ok(value
            .pointer("/object/sha")
            .and_then(Value::as_str)
            .map(str::to_string))
    }

    fn commit_tree(&self, commit: &str) -> Result<String, ApiError> {
        let response = http(
            &self.agent,
            "GET",
            &self.url(&format!("/git/commits/{commit}")),
            &self.token,
            None,
        )?;
        if response.status == 404 || response.status == 422 {
            return Err(ApiError::stale_checkpoint());
        }
        let response = check_status(response, "read commit")?;
        let value: Value = parse_json(&response)?;
        value
            .pointer("/tree/sha")
            .and_then(Value::as_str)
            .map(str::to_string)
            .ok_or_else(|| ApiError::network("GitHub commit has no tree."))
    }

    fn record_files(&self, tree: &str) -> Result<BTreeMap<String, String>, ApiError> {
        let response = http(
            &self.agent,
            "GET",
            &self.url(&format!("/git/trees/{tree}?recursive=1")),
            &self.token,
            None,
        )?;
        let response = check_status(response, "read tree")?;
        let value: Value = parse_json(&response)?;
        if value.get("truncated").and_then(Value::as_bool).unwrap_or(false) {
            return Err(ApiError::network("GitHub tree is too large to read."));
        }
        let mut files = BTreeMap::new();
        if let Some(entries) = value.get("tree").and_then(Value::as_array) {
            for entry in entries {
                let kind = entry.get("type").and_then(Value::as_str).unwrap_or("");
                let path = entry.get("path").and_then(Value::as_str).unwrap_or("");
                let sha = entry.get("sha").and_then(Value::as_str).unwrap_or("");
                if kind != "blob" || sha.is_empty() {
                    continue;
                }
                if let Some(name) = path
                    .strip_prefix(&format!("{RECORDS_DIR}/"))
                    .and_then(|p| p.strip_suffix(".json"))
                {
                    if RecordName::parse(name).is_some() {
                        files.insert(name.to_string(), sha.to_string());
                    }
                }
            }
        }
        Ok(files)
    }

    fn blob(&self, sha: &str) -> Result<Vec<u8>, ApiError> {
        let response = http(
            &self.agent,
            "GET",
            &self.url(&format!("/git/blobs/{sha}")),
            &self.token,
            None,
        )?;
        let response = check_status(response, "read a record")?;
        let value: Value = parse_json(&response)?;
        let encoding = value.get("encoding").and_then(Value::as_str).unwrap_or("");
        let content = value.get("content").and_then(Value::as_str).unwrap_or("");
        if encoding != "base64" {
            return Err(ApiError::network("GitHub returned a record in an unknown encoding."));
        }
        let compact: String = content.chars().filter(|c| !c.is_whitespace()).collect();
        base64_decode(&compact)
            .ok_or_else(|| ApiError::network("GitHub returned damaged record data."))
    }

    fn download_tarball(&self, commit: &str) -> Result<Vec<u8>, ApiError> {
        let api = self.url(&format!("/tarball/{commit}"));
        let (status, _, location) = http_raw(&self.agent, &api, &self.token)?;
        if !(300..400).contains(&status) {
            return Err(ApiError::new(
                Some(status),
                format!("GitHub did not redirect to a repository archive (HTTP {status})."),
            ));
        }
        let location = location.ok_or_else(|| ApiError::network("GitHub sent no archive link."))?;
        if !(location.starts_with("https://codeload.github.com/")
            || location.starts_with("https://github.com/")
            || location.starts_with("https://api.github.com/"))
        {
            return Err(ApiError::network("GitHub sent an unexpected archive link."));
        }
        let (status, bytes, _) = http_raw(&self.agent, &location, &self.token)?;
        if status != 200 {
            return Err(ApiError::new(
                Some(status),
                format!("GitHub archive download failed (HTTP {status})."),
            ));
        }
        Ok(bytes)
    }

    fn load_record(&self, sha: &str) -> Result<RawRecord, ApiError> {
        let bytes = self.blob(sha)?;
        let stored: StoredRecord = serde_json::from_slice(&bytes)
            .map_err(|error| ApiError::network(format!("Damaged sync record: {error}")))?;
        stored
            .into_raw(sha)
            .ok_or_else(|| ApiError::network("Damaged sync record payload."))
    }

    fn create_tree(
        &self,
        base_tree: Option<&str>,
        entries: &[TreeEdit],
    ) -> Result<String, ApiError> {
        let mut tree = Vec::new();
        for entry in entries {
            let path = format!("{RECORDS_DIR}/{}.json", entry.name);
            match &entry.content {
                Some(content) => tree.push(json!({
                    "path": path,
                    "mode": "100644",
                    "type": "blob",
                    "content": content,
                })),
                None => tree.push(json!({
                    "path": path,
                    "mode": "100644",
                    "type": "blob",
                    "sha": Value::Null,
                })),
            }
        }
        let mut body = json!({ "tree": tree });
        if let Some(base) = base_tree {
            body["base_tree"] = Value::String(base.to_string());
        }
        let response = self.post("/git/trees", &body)?;
        let value: Value = parse_json(&response)?;
        value
            .get("sha")
            .and_then(Value::as_str)
            .map(str::to_string)
            .ok_or_else(|| ApiError::network("GitHub created no tree id."))
    }

    fn create_commit(
        &self,
        tree: &str,
        parent: Option<&str>,
        message: &str,
    ) -> Result<String, ApiError> {
        let parents: Vec<&str> = parent.into_iter().collect();
        let body = json!({
            "message": message,
            "tree": tree,
            "parents": parents,
        });
        let response = self.post("/git/commits", &body)?;
        let value: Value = parse_json(&response)?;
        value
            .get("sha")
            .and_then(Value::as_str)
            .map(str::to_string)
            .ok_or_else(|| ApiError::network("GitHub created no commit id."))
    }

    fn update_ref(&self, head: Option<&str>, commit: &str) -> Result<(), ApiError> {
        if head.is_some() {
            let body = json!({ "sha": commit, "force": false });
            let text = body.to_string();
            let response = http(
                &self.agent,
                "PATCH",
                &self.url(&format!("/git/refs/heads/{BRANCH}")),
                &self.token,
                Some(&text),
            )?;
            if response.status == 422 || response.status == 409 {
                return Err(ApiError::new(
                    Some(422),
                    "The sync branch changed while uploading.",
                ));
            }
            check_status(response, "update branch")?;
            Ok(())
        } else {
            let body = json!({ "ref": format!("refs/heads/{BRANCH}"), "sha": commit });
            let response = self.post("/git/refs", &body)?;
            check_status(response, "create branch")?;
            Ok(())
        }
    }
}

fn account_check(repo: &str, token: &str) -> Result<String, ApiError> {
    let client = GitHub::new(repo, token);
    client.check_repo()?;
    Ok(sha256_hex(format!("github|{repo}").as_bytes()))
}

// MARK: Fetch

struct FetchOutcome {
    records: Vec<RawRecord>,
    deletions: Vec<String>,
    checkpoint: Option<String>,
}

fn records_from_tarball(archive: &[u8]) -> Result<Vec<RawRecord>, ApiError> {
    let decoder = GzDecoder::new(archive);
    let mut archive = tar::Archive::new(decoder);
    let entries = archive
        .entries()
        .map_err(|error| ApiError::network(format!("Damaged repository archive: {error}")))?;
    let mut records = Vec::new();
    for entry in entries {
        let mut entry = entry
            .map_err(|error| ApiError::network(format!("Damaged repository archive: {error}")))?;
        if !entry.header().entry_type().is_file() {
            continue;
        }
        let path = match entry.path() {
            Ok(path) => path.to_string_lossy().into_owned(),
            Err(_) => continue,
        };
        let Some((_, rest)) = path.rsplit_once("/records/") else {
            continue;
        };
        let Some(name) = rest.strip_suffix(".json") else {
            continue;
        };
        if RecordName::parse(name).is_none() {
            continue;
        }
        let mut bytes = Vec::new();
        entry
            .read_to_end(&mut bytes)
            .map_err(|error| ApiError::network(format!("Damaged repository archive: {error}")))?;
        let stored: StoredRecord = serde_json::from_slice(&bytes)
            .map_err(|error| ApiError::network(format!("Damaged sync record: {error}")))?;
        let blob = git_blob_sha1(&bytes);
        records.push(
            stored
                .into_raw(&blob)
                .ok_or_else(|| ApiError::network("Damaged sync record payload."))?,
        );
    }
    Ok(records)
}

fn fetch_changes(repo: &str, token: &str, checkpoint: Option<String>) -> Result<FetchOutcome, ApiError> {
    let client = GitHub::new(repo, token);
    let Some(head) = client.head()? else {
        return Ok(FetchOutcome {
            records: Vec::new(),
            deletions: Vec::new(),
            checkpoint: None,
        });
    };
    if checkpoint.as_deref() == Some(head.as_str()) {
        return Ok(FetchOutcome {
            records: Vec::new(),
            deletions: Vec::new(),
            checkpoint: Some(head),
        });
    }
    // First sync on a device: one archive request instead of one request per record.
    if checkpoint.is_none() {
        let archive = client.download_tarball(&head)?;
        let records = records_from_tarball(&archive)?;
        return Ok(FetchOutcome {
            records,
            deletions: Vec::new(),
            checkpoint: Some(head),
        });
    }
    let head_tree = client.commit_tree(&head)?;
    let new_files = client.record_files(&head_tree)?;
    let old_files = match checkpoint.as_deref() {
        Some(base) if base != head => {
            let base_tree = client.commit_tree(base)?;
            Some(client.record_files(&base_tree)?)
        }
        _ => None,
    };
    let mut changed: Vec<(String, String)> = Vec::new();
    let mut deletions: Vec<String> = Vec::new();
    match old_files {
        None => {
            changed.extend(new_files.iter().map(|(name, sha)| (name.clone(), sha.clone())));
        }
        Some(old) => {
            for (name, sha) in &new_files {
                if old.get(name) != Some(sha) {
                    changed.push((name.clone(), sha.clone()));
                }
            }
            for name in old.keys() {
                if !new_files.contains_key(name) {
                    deletions.push(name.clone());
                }
            }
        }
    }
    let mut records = Vec::with_capacity(changed.len());
    if changed.len() > 30 {
        // A long absence changed many files: one archive request is faster than one request per
        // record, and the archive's own bytes decide each record's version tag.
        let archive = client.download_tarball(&head)?;
        let by_name: BTreeMap<String, RawRecord> = records_from_tarball(&archive)?
            .into_iter()
            .map(|record| (record.name.clone(), record))
            .collect();
        for (name, _) in changed {
            if let Some(record) = by_name.get(&name) {
                records.push(record.clone());
            }
        }
    } else {
        for (_, sha) in changed {
            records.push(client.load_record(&sha)?);
        }
    }
    Ok(FetchOutcome {
        records,
        deletions,
        checkpoint: Some(head),
    })
}

// MARK: Upload

fn git_blob_sha1(bytes: &[u8]) -> String {
    let mut hasher = Sha1::new();
    hasher.update(format!("blob {}\0", bytes.len()).as_bytes());
    hasher.update(bytes);
    hex(hasher.finalize().as_slice())
}

struct TreeEdit {
    name: String,
    /// `Some(utf8 content)` creates or replaces the record's file; `None` deletes it.
    content: Option<String>,
}

fn system_field_text(fields: Option<&Vec<u8>>) -> Option<String> {    fields
        .map(|bytes| String::from_utf8_lossy(bytes).trim().to_string())
        .filter(|text| !text.is_empty())
}

fn send_batch(
    repo: &str,
    token: &str,
    batch: &[StagedChange],
) -> Result<Vec<TransportEvent>, ApiError> {
    let client = GitHub::new(repo, token);
    for attempt in 0..3 {
        let head = client.head()?;
        let (base_tree, files): (Option<String>, BTreeMap<String, String>) = match &head {
            Some(commit) => {
                let tree = client.commit_tree(commit)?;
                let files = client.record_files(&tree)?;
                (Some(tree), files)
            }
            None => (None, BTreeMap::new()),
        };
        let mut tree_entries: Vec<TreeEdit> = Vec::new();
        let mut saved: Vec<(i64, String, String)> = Vec::new();
        let mut deleted: Vec<(i64, String)> = Vec::new();
        let mut failed: Vec<SendFailure> = Vec::new();
        for change in batch {
            let name = change.name.render();
            match &change.op {
                StagedOp::Save {
                    record,
                    system_fields,
                } => {
                    let current = files.get(&name).cloned();
                    let expected = system_field_text(system_fields.as_ref());
                    if expected != current {
                        if let Some(sha) = current {
                            let server = client.load_record(&sha).ok();
                            failed.push(SendFailure {
                                outbox_seq: change.outbox_seq,
                                name,
                                kind: ErrorKind::ServerRecordChanged,
                                retry_after_s: None,
                                message: "This record changed on GitHub.".to_string(),
                                server_record: server,
                            });
                        } else {
                            failed.push(SendFailure {
                                outbox_seq: change.outbox_seq,
                                name,
                                kind: ErrorKind::UnknownItem,
                                retry_after_s: None,
                                message: "This record no longer exists on GitHub.".to_string(),
                                server_record: None,
                            });
                        }
                        continue;
                    }
                    let stored = StoredRecord::from_sync(record);
                    let bytes = serde_json::to_vec(&stored)
                        .map_err(|error| ApiError::network(error.to_string()))?;
                    let blob = git_blob_sha1(&bytes);
                    let content = String::from_utf8(bytes)
                        .map_err(|error| ApiError::network(error.to_string()))?;
                    tree_entries.push(TreeEdit {
                        name: name.clone(),
                        content: Some(content),
                    });
                    saved.push((change.outbox_seq, name, blob));
                }
                StagedOp::Delete => {
                    if files.contains_key(&name) {
                        tree_entries.push(TreeEdit {
                            name: name.clone(),
                            content: None,
                        });
                    }
                    deleted.push((change.outbox_seq, name));
                }
            }
        }
        if tree_entries.is_empty() {
            let events = vec![TransportEvent::Sent {
                saved: saved
                    .into_iter()
                    .map(|(seq, name, blob)| SentSaved {
                        outbox_seq: seq,
                        name,
                        system_fields: blob.into_bytes(),
                    })
                    .collect(),
                deleted: deleted
                    .into_iter()
                    .map(|(seq, name)| SentDeleted {
                        outbox_seq: seq,
                        name,
                    })
                    .collect(),
                failed,
            }];
            return Ok(events);
        }
        let tree = client.create_tree(base_tree.as_deref(), &tree_entries)?;
        let message = format!("sync: {} change(s)", tree_entries.len());
        let commit = client.create_commit(&tree, head.as_deref(), &message)?;
        match client.update_ref(head.as_deref(), &commit) {
            Ok(()) => {
                let events = vec![TransportEvent::Sent {
                    saved: saved
                        .into_iter()
                        .map(|(seq, name, blob)| SentSaved {
                            outbox_seq: seq,
                            name,
                            system_fields: blob.into_bytes(),
                        })
                        .collect(),
                    deleted: deleted
                        .into_iter()
                        .map(|(seq, name)| SentDeleted {
                            outbox_seq: seq,
                            name,
                        })
                        .collect(),
                    failed,
                }];
                return Ok(events);
            }
            Err(error) if error.status == Some(422) && attempt < 2 => {
                // Another device (or a parallel upload) moved the branch. Fetch its head and
                // re-check every record against it; this is what turns a race into a conflict
                // the engine can merge instead of dropping either side.
                continue;
            }
            Err(error) => return Err(error),
        }
    }
    Err(ApiError::network("Could not update the sync branch."))
}

fn delete_all_records(repo: &str, token: &str) -> Result<(), ApiError> {
    let client = GitHub::new(repo, token);
    let Some(head) = client.head()? else {
        return Ok(());
    };
    let base_tree = client.commit_tree(&head)?;
    let files = client.record_files(&base_tree)?;
    if files.is_empty() {
        return Ok(());
    }
    let entries: Vec<TreeEdit> = files
        .keys()
        .map(|name| TreeEdit {
            name: name.clone(),
            content: None,
        })
        .collect();
    let tree = client.create_tree(Some(&base_tree), &entries)?;
    let commit = client.create_commit(&tree, Some(&head), "sync: remove all records")?;
    let body = json!({ "sha": commit, "force": false });
    let text = body.to_string();
    let response = http(
        &client.agent,
        "PATCH",
        &client.url(&format!("/git/refs/heads/{BRANCH}")),
        &client.token,
        Some(&text),
    )?;
    match check_status(response, "clear records") {
        Ok(_) => Ok(()),
        Err(error) if error.status == Some(422) => Err(ApiError::new(
            Some(422),
            "The sync branch changed while clearing records.",
        )),
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repository_names_are_normalized() {
        assert_eq!(clean_repo("kbhsv040/degenview-sync").as_deref(), Some("kbhsv040/degenview-sync"));
        assert_eq!(
            clean_repo("https://github.com/kbhsv040/degenview-sync.git").as_deref(),
            Some("kbhsv040/degenview-sync")
        );
        assert_eq!(clean_repo("owner/name/"), Some("owner/name".to_string()));
        assert_eq!(clean_repo("bad"), None);
        assert_eq!(clean_repo("owner/name with space"), None);
        assert_eq!(clean_repo(""), None);
    }

    #[test]
    fn stored_records_round_trip_with_the_blob_sha_as_system_fields() {
        let record = SyncRecord {
            name: RecordName::new(crate::sync::record::policy::EntityKind::Setting, "a.key").unwrap(),
            schema_version: 1,
            revision: 4,
            origin_device: "dev".into(),
            modified_ms: 42,
            payload: b"{\"hello\":\"world\"}".to_vec(),
        };
        let stored = StoredRecord::from_sync(&record);
        let json = serde_json::to_vec(&stored).unwrap();
        let stored: StoredRecord = serde_json::from_slice(&json).unwrap();
        let raw = stored.into_raw("abc123").unwrap();
        assert_eq!(raw.name, "setting.a.key");
        assert_eq!(raw.revision, 4);
        assert_eq!(raw.payload, b"{\"hello\":\"world\"}".to_vec());
        assert_eq!(raw.system_fields, b"abc123".to_vec());
    }

    #[test]
    #[ignore = "uses the real OS keyring"]
    fn live_keychain_token_is_readable() {
        println!(
            "has_token={} saved_token_len={:?}",
            has_token(),
            saved_token().map(|t| t.len())
        );
        assert!(has_token());
    }

    #[test]
    #[ignore = "uses a real private GitHub repository and token from DEGENVIEW_GITHUB_SYNC_*"]
    fn live_round_trip_save_update_conflict_delete() {
        let repo = std::env::var(REPO_ENV).expect("sync repo");
        let token = std::env::var(TOKEN_ENV).expect("sync token");
        let client = GitHub::new(&repo, &token);
        let before = client.head().expect("head").expect("branch");
        let name = RecordName::new(crate::sync::record::policy::EntityKind::Setting, "sync.livetest").unwrap();
        let record = |payload: &[u8]| SyncRecord {
            name: name.clone(),
            schema_version: crate::sync::record::SCHEMA_VERSION,
            revision: 1,
            origin_device: "live-test".into(),
            modified_ms: 1000,
            payload: payload.to_vec(),
        };
        let save = |seq: i64, record: SyncRecord, expected: Option<Vec<u8>>| StagedChange {
            outbox_seq: seq,
            name: name.clone(),
            op: StagedOp::Save {
                record,
                system_fields: expected,
            },
        };

        let events = send_batch(&repo, &token, &[save(1, record(b"{\"v\":1}"), None)]).expect("save");
        let SentSaved { system_fields, .. } = match events.into_iter().next().unwrap() {
            TransportEvent::Sent { mut saved, failed, .. } => {
                assert!(failed.is_empty(), "unexpected failures: {failed:?}");
                saved.remove(0)
            }
            other => panic!("unexpected event {other:?}"),
        };
        let fetched = fetch_changes(&repo, &token, Some(before)).expect("fetch save");
        assert_eq!(fetched.records.len(), 1);
        assert_eq!(fetched.records[0].payload, b"{\"v\":1}");
        assert_eq!(fetched.deletions.len(), 0);
        let checkpoint = fetched.checkpoint.unwrap();

        let events = send_batch(
            &repo,
            &token,
            &[save(2, record(b"{\"v\":2}"), Some(system_fields.clone()))],
        )
        .expect("update");
        let SentSaved { system_fields: second_sha, .. } = match events.into_iter().next().unwrap() {
            TransportEvent::Sent { mut saved, failed, .. } => {
                assert!(failed.is_empty(), "unexpected failures: {failed:?}");
                saved.remove(0)
            }
            other => panic!("unexpected event {other:?}"),
        };
        let fetched = fetch_changes(&repo, &token, Some(checkpoint)).expect("fetch update");
        assert_eq!(fetched.records.len(), 1);
        assert_eq!(fetched.records[0].payload, b"{\"v\":2}");
        let checkpoint = fetched.checkpoint.unwrap();

        let events = send_batch(
            &repo,
            &token,
            &[save(3, record(b"{\"v\":3}"), Some(b"wrong-sha".to_vec()))],
        )
        .expect("conflict");
        match events.into_iter().next().unwrap() {
            TransportEvent::Sent { saved, failed, .. } => {
                assert!(saved.is_empty());
                assert_eq!(failed.len(), 1);
                assert_eq!(failed[0].kind, ErrorKind::ServerRecordChanged);
                let server = failed[0].server_record.as_ref().expect("server record");
                assert_eq!(server.payload, b"{\"v\":2}");
            }
            other => panic!("unexpected event {other:?}"),
        }
        let _ = second_sha;

        let events = send_batch(
            &repo,
            &token,
            &[StagedChange {
                outbox_seq: 4,
                name: name.clone(),
                op: StagedOp::Delete,
            }],
        )
        .expect("delete");
        match events.into_iter().next().unwrap() {
            TransportEvent::Sent { deleted, failed, .. } => {
                assert_eq!(deleted.len(), 1);
                assert!(failed.is_empty());
            }
            other => panic!("unexpected event {other:?}"),
        }
        let fetched = fetch_changes(&repo, &token, Some(checkpoint)).expect("fetch delete");
        assert_eq!(fetched.records.len(), 0);
        assert_eq!(fetched.deletions, vec!["setting.sync.livetest".to_string()]);
    }
}
